use mlua::{
    Function, HookTriggers, Lua, LuaOptions, LuaSerdeExt, MultiValue, RegistryKey, StdLib, Table,
    Value,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const MAX_LUA_MEMORY_BYTES: usize = 16 * 1024 * 1024;
const MAX_LUA_STEPS: usize = 50; // 50 * 10_000 = 500_000 instrucciones por invocación

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginInfo {
    pub name: String,
    pub version: String,
    pub description: String,
    pub file: String,
    pub has_run: bool,
    pub hooks: Vec<String>,
}

struct LoadedPlugin {
    info: PluginInfo,
    table_key: RegistryKey,
}

pub struct PluginManager {
    lua: Lua,
    steps: Arc<AtomicUsize>,
    plugins_dir: PathBuf,
    policy_path: PathBuf,
    plugins: Vec<LoadedPlugin>,
    policy_fn_key: Option<RegistryKey>,
    pub load_errors: Vec<String>,
}

fn build_sandboxed_lua(steps: Arc<AtomicUsize>) -> Result<Lua, String> {
    // Entorno seguro: solo TABLE, STRING, MATH y UTF8 (sin os, io, package ni debug).
    let libs = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8;
    let lua = Lua::new_with(libs, LuaOptions::default())
        .map_err(|e| format!("Error iniciando Lua 5.4: {}", e))?;

    let _ = lua.set_memory_limit(MAX_LUA_MEMORY_BYTES);

    let steps_hook = Arc::clone(&steps);
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(10_000),
        move |_lua, _debug| {
            let count = steps_hook.fetch_add(1, Ordering::Relaxed) + 1;
            if count > MAX_LUA_STEPS {
                Err(mlua::Error::RuntimeError(
                    "Límite de instrucciones Lua excedido (posible bucle infinito)".to_string(),
                ))
            } else {
                Ok(mlua::VmState::Continue)
            }
        },
    );

    // Exponer tabla global `kiru`
    let kiru_tbl = lua
        .create_table()
        .map_err(|e| format!("Error creando tabla global kiru: {}", e))?;
    kiru_tbl
        .set("version", env!("CARGO_PKG_VERSION"))
        .map_err(|e| e.to_string())?;
    kiru_tbl
        .set("os", std::env::consts::OS)
        .map_err(|e| e.to_string())?;

    let log_fn = lua
        .create_function(|_, msg: String| {
            println!("[lua] {}", msg);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    kiru_tbl.set("log", log_fn).map_err(|e| e.to_string())?;

    let json_encode = lua
        .create_function(|lua, val: Value| {
            let json: serde_json::Value = lua.from_value(val)?;
            serde_json::to_string(&json)
                .map_err(|e| mlua::Error::RuntimeError(format!("json_encode: {}", e)))
        })
        .map_err(|e| e.to_string())?;
    kiru_tbl
        .set("json_encode", json_encode)
        .map_err(|e| e.to_string())?;

    let json_decode = lua
        .create_function(|lua, raw: String| {
            let json: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| mlua::Error::RuntimeError(format!("json_decode: {}", e)))?;
            lua.to_value(&json)
        })
        .map_err(|e| e.to_string())?;
    kiru_tbl
        .set("json_decode", json_decode)
        .map_err(|e| e.to_string())?;

    lua.globals()
        .set("kiru", kiru_tbl)
        .map_err(|e| e.to_string())?;

    Ok(lua)
}

impl PluginManager {
    pub fn new(plugins_dir: impl AsRef<Path>, policy_path: impl AsRef<Path>) -> Self {
        let steps = Arc::new(AtomicUsize::new(0));
        let lua = build_sandboxed_lua(Arc::clone(&steps))
            .expect("No se pudo inicializar el motor Lua 5.4 embebido");

        let mut mgr = Self {
            lua,
            steps,
            plugins_dir: plugins_dir.as_ref().to_path_buf(),
            policy_path: policy_path.as_ref().to_path_buf(),
            plugins: Vec::new(),
            policy_fn_key: None,
            load_errors: Vec::new(),
        };
        mgr.reload();
        mgr
    }

    pub fn shared(plugins_dir: impl AsRef<Path>, policy_path: impl AsRef<Path>) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self::new(plugins_dir, policy_path)))
    }

    /// Crea una VM Lua vacía sin cargar `policy.lua` ni `plugins/*.lua` (`--no-plugins`).
    pub fn disabled(plugins_dir: impl AsRef<Path>, policy_path: impl AsRef<Path>) -> Arc<Mutex<Self>> {
        let steps = Arc::new(AtomicUsize::new(0));
        let lua = build_sandboxed_lua(Arc::clone(&steps))
            .expect("No se pudo inicializar el motor Lua 5.4 embebido");
        Arc::new(Mutex::new(Self {
            lua,
            steps,
            plugins_dir: plugins_dir.as_ref().to_path_buf(),
            policy_path: policy_path.as_ref().to_path_buf(),
            plugins: Vec::new(),
            policy_fn_key: None,
            load_errors: Vec::new(),
        }))
    }

    fn reset_steps(&self) {
        self.steps.store(0, Ordering::Relaxed);
    }

    pub fn reload(&mut self) {
        self.load_errors.clear();
        self.plugins.clear();
        self.policy_fn_key = None;

        // Recrear la VM para evitar fugas de estado entre recargas.
        let new_steps = Arc::new(AtomicUsize::new(0));
        match build_sandboxed_lua(Arc::clone(&new_steps)) {
            Ok(vm) => {
                self.lua = vm;
                self.steps = new_steps;
            }
            Err(e) => {
                self.load_errors.push(e);
                return;
            }
        }

        // 1. Cargar policy.lua si existe
        if self.policy_path.is_file() {
            if let Err(e) = self.load_policy_file(&self.policy_path.clone()) {
                self.load_errors
                    .push(format!("policy.lua: {}", e));
            }
        }

        // 2. Cargar plugins/*.lua
        if !self.plugins_dir.is_dir() {
            return;
        }
        let mut files: Vec<PathBuf> = fs::read_dir(&self.plugins_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("lua"))
                        .unwrap_or(false)
            })
            .collect();
        files.sort();

        for path in files {
            if let Err(e) = self.load_plugin_file(&path) {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("plugin.lua");
                self.load_errors.push(format!("{}: {}", name, e));
            }
        }
    }

    fn load_policy_file(&mut self, path: &Path) -> Result<(), String> {
        let code = fs::read_to_string(path).map_err(|e| e.to_string())?;
        self.reset_steps();
        let ret: Value = self
            .lua
            .load(&code)
            .set_name(path.to_string_lossy().as_ref())
            .eval()
            .map_err(|e| e.to_string())?;

        // Acepta `return { check_command = fn }` o global `check_command`.
        let func: Option<Function> = match ret {
            Value::Table(tbl) => tbl.get("check_command").ok(),
            Value::Function(f) => Some(f),
            _ => self.lua.globals().get("check_command").ok(),
        };

        if let Some(f) = func {
            let key = self.lua.create_registry_value(f).map_err(|e| e.to_string())?;
            self.policy_fn_key = Some(key);
        }
        Ok(())
    }

    fn load_plugin_file(&mut self, path: &Path) -> Result<(), String> {
        let code = fs::read_to_string(path).map_err(|e| e.to_string())?;
        self.reset_steps();
        let tbl: Table = self
            .lua
            .load(&code)
            .set_name(path.to_string_lossy().as_ref())
            .eval()
            .map_err(|e| format!("El plugin debe retornar una tabla Lua válida: {}", e))?;

        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("plugin.lua")
            .to_string();
        let default_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("plugin")
            .to_string();

        let name: String = tbl.get("name").unwrap_or(default_name);
        let version: String = tbl.get("version").unwrap_or_else(|_| "1.0.0".to_string());
        let description: String = tbl.get("description").unwrap_or_default();

        let has_run = tbl.get::<Function>("run").is_ok();
        let mut hooks = Vec::new();
        if tbl.get::<Function>("on_user_message").is_ok() {
            hooks.push("on_user_message".to_string());
        }
        if tbl.get::<Function>("on_assistant_response").is_ok() {
            hooks.push("on_assistant_response".to_string());
        }

        let table_key = self
            .lua
            .create_registry_value(tbl)
            .map_err(|e| e.to_string())?;

        self.plugins.push(LoadedPlugin {
            info: PluginInfo {
                name,
                version,
                description,
                file: file_name,
                has_run,
                hooks,
            },
            table_key,
        });
        Ok(())
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        self.plugins.iter().map(|p| p.info.clone()).collect()
    }

    /// Evalúa `policy.lua` si está cargada. Devuelve:
    /// - `Ok(None)` si no hay política o si no objeta
    /// - `Ok(Some((false, reason)))` si bloquea el comando
    pub fn check_policy(&self, command: &str, allow_sudo: bool) -> Result<Option<(bool, String)>, String> {
        let Some(key) = &self.policy_fn_key else {
            return Ok(None);
        };
        let func: Function = self
            .lua
            .registry_value(key)
            .map_err(|e| format!("Error leyendo check_command de policy.lua: {}", e))?;

        let ctx = self.lua.create_table().map_err(|e| e.to_string())?;
        ctx.set("allow_sudo", allow_sudo).map_err(|e| e.to_string())?;
        ctx.set("os", std::env::consts::OS).map_err(|e| e.to_string())?;

        self.reset_steps();
        let res: MultiValue = func
            .call((command, ctx))
            .map_err(|e| format!("Error ejecutando policy.lua: {}", e))?;

        let mut iter = res.into_iter();
        match iter.next() {
            Some(Value::Boolean(false)) => {
                let reason = match iter.next() {
                    Some(Value::String(s)) => s
                        .to_str()
                        .map(|r| r.to_string())
                        .unwrap_or_else(|_| "Bloqueado por policy.lua".to_string()),
                    _ => "Bloqueado por política personalizada (policy.lua)".to_string(),
                };
                Ok(Some((false, reason)))
            }
            Some(Value::Table(tbl)) => {
                let allowed: bool = tbl.get("allowed").unwrap_or(true);
                if !allowed {
                    let reason: String = tbl
                        .get("reason")
                        .unwrap_or_else(|_| "Bloqueado por policy.lua".to_string());
                    Ok(Some((false, reason)))
                } else {
                    Ok(None)
                }
            }
            _ => Ok(None),
        }
    }

    pub fn run_user_hooks(&self, message: &str) -> String {
        self.run_string_hook("on_user_message", message)
    }

    pub fn run_assistant_hooks(&self, message: &str) -> String {
        self.run_string_hook("on_assistant_response", message)
    }

    fn run_string_hook(&self, hook_name: &str, input: &str) -> String {
        let mut current = input.to_string();
        for plugin in &self.plugins {
            let Ok(tbl) = self.lua.registry_value::<Table>(&plugin.table_key) else {
                continue;
            };
            let Ok(func) = tbl.get::<Function>(hook_name) else {
                continue;
            };
            self.reset_steps();
            if let Ok(Value::String(s)) = func.call::<Value>(current.as_str()) {
                if let Ok(next) = s.to_str() {
                    current = next.to_string();
                }
            }
        }
        current
    }

    pub fn run_plugin(&self, name: &str, args: &str) -> Result<String, String> {
        let target = name.trim().to_lowercase();
        let plugin = self
            .plugins
            .iter()
            .find(|p| p.info.name.to_lowercase() == target)
            .ok_or_else(|| format!("Plugin '{}' no encontrado", name))?;

        let tbl: Table = self
            .lua
            .registry_value(&plugin.table_key)
            .map_err(|e| e.to_string())?;
        let func: Function = tbl
            .get("run")
            .map_err(|_| format!("El plugin '{}' no define una función run(args)", name))?;

        self.reset_steps();
        let out: Value = func
            .call(args)
            .map_err(|e| format!("Error ejecutando plugin '{}': {}", name, e))?;

        match out {
            Value::Nil => Ok(String::new()),
            Value::String(s) => Ok(s.to_str().map(|v| v.to_string()).unwrap_or_default()),
            Value::Integer(n) => Ok(n.to_string()),
            Value::Number(n) => Ok(n.to_string()),
            Value::Boolean(b) => Ok(b.to_string()),
            other => {
                let json: serde_json::Value = self
                    .lua
                    .from_value(other)
                    .map_err(|e| format!("Salida no serializable del plugin: {}", e))?;
                serde_json::to_string_pretty(&json).map_err(|e| e.to_string())
            }
        }
    }

    pub fn has_policy(&self) -> bool {
        self.policy_fn_key.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("kiru_lua_{}_{}", label, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn policy_lua_blocks_matching_command() {
        let dir = temp_dir("policy");
        let policy = dir.join("policy.lua");
        fs::write(
            &policy,
            r#"
function check_command(cmd, ctx)
    if string.find(cmd, "secret_token") then
        return false, "Acceso a secret_token bloqueado por policy.lua"
    end
    return true
end
"#,
        )
        .unwrap();

        let mgr = PluginManager::new(dir.join("plugins"), &policy);
        assert!(mgr.load_errors.is_empty(), "{:?}", mgr.load_errors);
        assert!(mgr.has_policy());

        let blocked = mgr.check_policy("cat secret_token", false).unwrap();
        assert_eq!(
            blocked,
            Some((false, "Acceso a secret_token bloqueado por policy.lua".to_string()))
        );
        assert_eq!(mgr.check_policy("ls -la", false).unwrap(), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plugin_run_hooks_and_sandbox_isolation() {
        let dir = temp_dir("plugin");
        let pdir = dir.join("plugins");
        fs::create_dir_all(&pdir).unwrap();
        fs::write(
            pdir.join("hello.lua"),
            r#"
return {
    name = "hello",
    version = "1.0.0",
    description = "Plugin de prueba",
    on_user_message = function(msg)
        return msg .. " [hook]"
    end,
    run = function(args)
        local has_os = (os ~= nil)
        local has_io = (io ~= nil)
        return kiru.json_encode({ echo = args, has_os = has_os, has_io = has_io })
    end
}
"#,
        )
        .unwrap();

        let mgr = PluginManager::new(&pdir, dir.join("policy.lua"));
        assert!(mgr.load_errors.is_empty(), "{:?}", mgr.load_errors);
        assert_eq!(mgr.list().len(), 1);
        assert_eq!(mgr.run_user_hooks("hola"), "hola [hook]");

        let out = mgr.run_plugin("hello", "kiru").unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["echo"], "kiru");
        assert_eq!(v["has_os"], false);
        assert_eq!(v["has_io"], false);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn infinite_loop_is_stopped_by_instruction_limit() {
        let dir = temp_dir("loop");
        let pdir = dir.join("plugins");
        fs::create_dir_all(&pdir).unwrap();
        fs::write(
            pdir.join("spin.lua"),
            r#"
return {
    name = "spin",
    run = function()
        while true do end
    end
}
"#,
        )
        .unwrap();

        let mgr = PluginManager::new(&pdir, dir.join("policy.lua"));
        let err = mgr.run_plugin("spin", "").unwrap_err();
        assert!(err.contains("instrucciones"), "error inesperado: {}", err);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabled_skips_loading_files() {
        let dir = temp_dir("disabled");
        let pdir = dir.join("plugins");
        fs::create_dir_all(&pdir).unwrap();
        let policy = dir.join("policy.lua");
        fs::write(&policy, "function check_command() return false, 'no' end").unwrap();
        fs::write(pdir.join("a.lua"), "return { name = 'a' }").unwrap();

        let mgr_arc = PluginManager::disabled(&pdir, &policy);
        let mgr = mgr_arc.lock().unwrap();
        assert!(mgr.list().is_empty());
        assert!(!mgr.has_policy());
        assert!(mgr.load_errors.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
