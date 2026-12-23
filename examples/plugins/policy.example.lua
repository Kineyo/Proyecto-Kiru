-- Ejemplo de política personalizada para el Sandbox de Kiru v3.
-- Copia este archivo a ~/kiru/policy.lua para activarlo.
-- Entorno seguro: no están disponibles `os`, `io`, `package` ni `debug`.

function check_command(cmd, ctx)
    -- Ejemplo 1: bloquear lectura de llaves SSH
    if string.find(cmd, "%.ssh") then
        return false, "Bloqueado por policy.lua: acceso a ~/.ssh no permitido"
    end

    -- Ejemplo 2: exigir no usar sudo en comandos de red
    if ctx.allow_sudo and string.find(cmd, "iptables") then
        return false, "Bloqueado por policy.lua: modificación de iptables prohibida"
    end

    return true
end
