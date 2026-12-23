use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
#[cfg(unix)]
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;

use crate::core::protocol::IsolationLevel;

#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::sync::OnceLock;

pub struct RawRunOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub truncated: bool,
    pub isolation: IsolationLevel,
}

#[cfg(target_os = "linux")]
pub fn detect_bwrap() -> Option<&'static Path> {
    static BWRAP: OnceLock<Option<PathBuf>> = OnceLock::new();
    BWRAP
        .get_or_init(|| {
            let path = crate::paths::KiruPaths::find_in_path("bwrap")?;
            let mut probe = std::process::Command::new(&path);
            probe.args(["--ro-bind", "/usr", "/usr"]);
            for sys_entry in ["/bin", "/sbin", "/lib", "/lib64"] {
                let p = Path::new(sys_entry);
                match std::fs::symlink_metadata(p) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        if let Ok(target) = std::fs::read_link(p) {
                            probe.arg("--symlink").arg(target).arg(sys_entry);
                        }
                    }
                    Ok(meta) if meta.is_dir() => {
                        probe.arg("--ro-bind").arg(sys_entry).arg(sys_entry);
                    }
                    _ => {}
                }
            }
            let ok = probe
                .args([
                    "--unshare-pid",
                    "--unshare-ipc",
                    "--unshare-uts",
                    "--",
                    "/usr/bin/true",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                Some(path)
            } else {
                None
            }
        })
        .as_deref()
}

pub fn default_isolation_level() -> IsolationLevel {
    #[cfg(target_os = "linux")]
    {
        if detect_bwrap().is_some() {
            return IsolationLevel::Bwrap;
        }
    }
    IsolationLevel::Basic
}

/// Lee un stream async acotándolo a `max_bytes`, drenando el exceso para evitar deadlocks.
async fn read_bounded<R: AsyncRead + Unpin>(
    reader: Option<R>,
    max_bytes: usize,
) -> (String, bool) {
    let Some(mut r) = reader else {
        return (String::new(), false);
    };
    let mut collected = Vec::with_capacity(max_bytes.min(8192));
    let mut truncated = false;
    let mut chunk = [0u8; 8192];

    loop {
        match r.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if collected.len() < max_bytes {
                    let remaining = max_bytes - collected.len();
                    if n <= remaining {
                        collected.extend_from_slice(&chunk[..n]);
                    } else {
                        collected.extend_from_slice(&chunk[..remaining]);
                        truncated = true;
                    }
                } else {
                    truncated = true;
                    // Dejar de leer en bucles infinitos rápidos; el caller matará por timeout si sigue vivo.
                    break;
                }
            }
        }
    }

    let mut text = String::from_utf8_lossy(&collected).to_string();
    if truncated {
        text.push_str("\n...[salida truncada]");
    }
    (text, truncated)
}

#[cfg(unix)]
fn apply_unix_rlimits() -> std::io::Result<()> {
    unsafe {
        // Nuevo grupo de procesos para poder matar todo el árbol al expirar el timeout.
        libc::setsid();

        let apply = |resource: libc::__rlimit_resource_t, desired: u64| {
            let mut cur = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::getrlimit(resource, &mut cur) == 0 {
                let target = if cur.rlim_max == libc::RLIM_INFINITY {
                    desired
                } else {
                    desired.min(cur.rlim_max)
                };
                let next = libc::rlimit {
                    rlim_cur: target,
                    rlim_max: target,
                };
                let _ = libc::setrlimit(resource, &next);
            }
        };

        apply(libc::RLIMIT_CPU, 60);
        apply(libc::RLIMIT_FSIZE, 512 * 1024 * 1024);
        // Nota: no fijamos RLIMIT_NPROC bajo porque Linux lo contabiliza por UID
        // (incluyendo todos los hilos de la sesión gráfica del usuario) y hace fallar
        // `bwrap` con EAGAIN al crear namespaces.
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn build_bwrap_command(
    bwrap: &Path,
    command: &str,
    working_dir: &Path,
    allow_network: bool,
) -> Command {
    use std::fs;

    let mut cmd = Command::new(bwrap);
    cmd.arg("--ro-bind").arg("/usr").arg("/usr");

    if Path::new("/etc").exists() {
        cmd.arg("--ro-bind").arg("/etc").arg("/etc");
    }

    // Respetar symlinks de distros merged-usr (Ubuntu/Debian: /bin -> usr/bin, etc.).
    for sys_entry in ["/bin", "/sbin", "/lib", "/lib64"] {
        let p = Path::new(sys_entry);
        match fs::symlink_metadata(p) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if let Ok(target) = fs::read_link(p) {
                    cmd.arg("--symlink").arg(target).arg(sys_entry);
                }
            }
            Ok(meta) if meta.is_dir() => {
                cmd.arg("--ro-bind").arg(sys_entry).arg(sys_entry);
            }
            _ => {}
        }
    }

    cmd.arg("--bind")
        .arg(working_dir)
        .arg("/work")
        .arg("--chdir")
        .arg("/work")
        .arg("--tmpfs")
        .arg("/tmp")
        .arg("--proc")
        .arg("/proc")
        .arg("--dev")
        .arg("/dev")
        .arg("--unshare-pid")
        .arg("--unshare-ipc")
        .arg("--unshare-uts")
        .arg("--die-with-parent")
        .arg("--new-session")
        .arg("--clearenv")
        .arg("--setenv")
        .arg("PATH")
        .arg("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin")
        .arg("--setenv")
        .arg("HOME")
        .arg("/work")
        .arg("--setenv")
        .arg("TERM")
        .arg("xterm-256color")
        .arg("--setenv")
        .arg("KIRU_SANDBOX")
        .arg("1");

    if !allow_network {
        cmd.arg("--unshare-net");
    }

    cmd.arg("--").arg("bash").arg("-c").arg(command);
    cmd
}

pub async fn run_command(
    effective_cmd: &str,
    working_dir: &Path,
    requires_sudo: bool,
    sudo_password: Option<String>,
    allow_network: bool,
    timeout_dur: Duration,
    max_output_bytes: usize,
) -> RawRunOutput {
    #[cfg(unix)]
    {
        let (mut cmd, isolation) = {
            #[cfg(target_os = "linux")]
            {
                if !requires_sudo {
                    if let Some(bwrap) = detect_bwrap() {
                        (
                            build_bwrap_command(bwrap, effective_cmd, working_dir, allow_network),
                            IsolationLevel::Bwrap,
                        )
                    } else {
                        let mut c = Command::new("bash");
                        c.arg("-c")
                            .arg(effective_cmd)
                            .current_dir(working_dir)
                            .env("KIRU_SANDBOX", "1")
                            .env("HISTFILE", "/dev/null");
                        (c, IsolationLevel::Basic)
                    }
                } else {
                    let mut c = Command::new("bash");
                    c.arg("-c")
                        .arg(effective_cmd)
                        .current_dir(working_dir)
                        .env("KIRU_SANDBOX", "1")
                        .env("HISTFILE", "/dev/null");
                    (c, IsolationLevel::HostSudo)
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = allow_network;
                let mut c = Command::new("bash");
                c.arg("-c")
                    .arg(effective_cmd)
                    .current_dir(working_dir)
                    .env("KIRU_SANDBOX", "1")
                    .env("HISTFILE", "/dev/null");
                let iso = if requires_sudo {
                    IsolationLevel::HostSudo
                } else {
                    IsolationLevel::Basic
                };
                (c, iso)
            }
        };

        cmd.stdin(if sudo_password.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

        // SAFETY: apply_unix_rlimits solo invoca syscalls async-signal-safe (setsid/getrlimit/setrlimit).
        unsafe {
            cmd.pre_exec(apply_unix_rlimits);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return RawRunOutput {
                    exit_code: None,
                    stdout: String::new(),
                    stderr: format!("Error iniciando proceso en Sandbox: {}", e),
                    timed_out: false,
                    truncated: false,
                    isolation,
                };
            }
        };

        let child_pid = child.id();

        if let Some(pass) = sudo_password {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(format!("{}\n", pass).as_bytes()).await;
                let _ = stdin.flush().await;
            }
        }

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let stdout_task = tokio::spawn(read_bounded(stdout_pipe, max_output_bytes));
        let stderr_task = tokio::spawn(read_bounded(stderr_pipe, max_output_bytes));

        let (exit_code, timed_out) = match timeout(timeout_dur, child.wait()).await {
            Ok(Ok(status)) => (status.code(), false),
            Ok(Err(_)) => (None, false),
            Err(_) => {
                if let Some(pid) = child_pid {
                    // Matar todo el grupo de procesos creado con setsid().
                    unsafe {
                        libc::kill(-(pid as i32), libc::SIGKILL);
                    }
                }
                let _ = child.kill().await;
                let _ = child.wait().await;
                (Some(124), true)
            }
        };

        // Dar una ventana breve para que los lectores terminen; si quedaron saturados, abortar.
        let (stdout, out_trunc) = match timeout(Duration::from_secs(2), stdout_task).await {
            Ok(Ok(pair)) => pair,
            _ => (String::new(), false),
        };
        let (mut stderr, err_trunc) = match timeout(Duration::from_secs(2), stderr_task).await {
            Ok(Ok(pair)) => pair,
            _ => (String::new(), false),
        };

        if timed_out {
            if !stderr.is_empty() {
                stderr.push('\n');
            }
            stderr.push_str(&format!(
                "⏱️ Tiempo de ejecución excedido (Timeout de {}s en Sandbox)",
                timeout_dur.as_secs()
            ));
        }

        RawRunOutput {
            exit_code,
            stdout,
            stderr,
            timed_out,
            truncated: out_trunc || err_trunc,
            isolation,
        }
    }

    #[cfg(windows)]
    {
        let _ = allow_network;
        let isolation = if requires_sudo {
            IsolationLevel::HostSudo
        } else {
            IsolationLevel::Basic
        };

        let mut cmd = Command::new("powershell");
        cmd.arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg(effective_cmd)
            .current_dir(working_dir)
            .env("KIRU_SANDBOX", "1")
            .stdin(if sudo_password.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return RawRunOutput {
                    exit_code: None,
                    stdout: String::new(),
                    stderr: format!("Error iniciando PowerShell en Sandbox: {}", e),
                    timed_out: false,
                    truncated: false,
                    isolation,
                };
            }
        };

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let stdout_task = tokio::spawn(read_bounded(stdout_pipe, max_output_bytes));
        let stderr_task = tokio::spawn(read_bounded(stderr_pipe, max_output_bytes));

        let (exit_code, timed_out) = match timeout(timeout_dur, child.wait()).await {
            Ok(Ok(status)) => (status.code(), false),
            Ok(Err(_)) => (None, false),
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                (Some(124), true)
            }
        };

        let (stdout, out_trunc) = match timeout(Duration::from_secs(2), stdout_task).await {
            Ok(Ok(pair)) => pair,
            _ => (String::new(), false),
        };
        let (mut stderr, err_trunc) = match timeout(Duration::from_secs(2), stderr_task).await {
            Ok(Ok(pair)) => pair,
            _ => (String::new(), false),
        };

        if timed_out {
            stderr.push_str(&format!(
                "\n⏱️ Tiempo de ejecución excedido (Timeout de {}s en Sandbox)",
                timeout_dur.as_secs()
            ));
        }

        RawRunOutput {
            exit_code,
            stdout,
            stderr,
            timed_out,
            truncated: out_trunc || err_trunc,
            isolation,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn bwrap_isolation_truncation_and_timeout() {
        if detect_bwrap().is_none() {
            eprintln!("bwrap no disponible; omitiendo test de aislamiento");
            return;
        }
        let sandbox = std::env::temp_dir().join(format!("kiru_sb_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&sandbox);
        fs::create_dir_all(&sandbox).unwrap();

        // 1. /work escribible y /usr solo lectura
        let res = run_command(
            "touch /work/ok.txt && ls /work/ok.txt",
            &sandbox,
            false,
            None,
            true,
            Duration::from_secs(5),
            65536,
        )
        .await;
        assert_eq!(res.isolation, IsolationLevel::Bwrap);
        assert_eq!(res.exit_code, Some(0), "stderr: {}", res.stderr);
        assert!(sandbox.join("ok.txt").is_file());

        let ro = run_command(
            "touch /usr/kiru_should_fail",
            &sandbox,
            false,
            None,
            true,
            Duration::from_secs(5),
            65536,
        )
        .await;
        assert_ne!(ro.exit_code, Some(0));

        // 2. El home real del usuario no debe ser visible dentro del sandbox
        if let Ok(real_home) = std::env::var("HOME") {
            let check = format!("test ! -e '{}'", real_home);
            let h = run_command(&check, &sandbox, false, None, true, Duration::from_secs(5), 65536).await;
            assert_eq!(h.exit_code, Some(0), "El home real ({}) no debería ser visible", real_home);
        }

        // 3. Salida infinita (`yes`) se trunca y termina (por SIGPIPE o timeout)
        let flood = run_command(
            "yes kiru",
            &sandbox,
            false,
            None,
            true,
            Duration::from_secs(1),
            4096,
        )
        .await;
        assert!(flood.truncated);
        assert!(flood.stdout.len() <= 4096 + 64);

        // 4. Timeout mata proceso largo
        let slow = run_command(
            "sleep 30",
            &sandbox,
            false,
            None,
            true,
            Duration::from_secs(1),
            4096,
        )
        .await;
        assert!(slow.timed_out);
        assert_eq!(slow.exit_code, Some(124));

        let _ = fs::remove_dir_all(&sandbox);
    }
}
