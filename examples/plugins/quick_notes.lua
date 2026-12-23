-- Ejemplo de plugin rápido para Kiru v3.
-- Copia este archivo a ~/kiru/plugins/quick_notes.lua para cargarlo.
-- Ejecútalo en CLI con `:plugin quick_notes texto` o desde la API `/api/plugins`.

local notes = {}

return {
    name = "quick_notes",
    version = "1.0.0",
    description = "Bloc de notas rápido en memoria para la sesión",

    -- Se ejecuta opcionalmente antes de enviar cada mensaje al modelo.
    on_user_message = function(msg)
        return msg
    end,

    -- Comando invocable con :plugin quick_notes <args>
    run = function(args)
        local trimmed = (args or ""):match("^%s*(.-)%s*$")
        if trimmed == "" or trimmed == "list" then
            if #notes == 0 then
                return "Sin notas guardadas."
            end
            return table.concat(notes, "\n")
        end
        if trimmed == "clear" then
            notes = {}
            return "Notas limpiadas."
        end
        table.insert(notes, string.format("%d. %s", #notes + 1, trimmed))
        return "Nota guardada (#" .. tostring(#notes) .. ")."
    end
}
