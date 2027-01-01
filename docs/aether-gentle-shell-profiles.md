# Perfiles de Gentle Shell que usa AETHER

AETHER lee perfiles guardados en la configuración de Gentle Shell y puede ofrecer uno durante la selección de lanzamiento. El contenido de esta página describe cómo encontrarlos, revisarlos y resolver fallos; no define una lista fija de perfiles ni garantiza nombres, modelos o cuotas particulares.

## Ubicación y forma

En Windows, el archivo esperado es `%LOCALAPPDATA%\gentle-shell\config\gentle-ai\profiles.json`. En Unix se consulta `$XDG_CONFIG_HOME/gentle-shell/gentle-ai/profiles.json` o, si no se define `XDG_CONFIG_HOME`, `~/.config/gentle-shell/gentle-ai/profiles.json`. La implementación no define un fallback de Windows cuando falta `LOCALAPPDATA`.

El archivo es JSON. Tiene un objeto `profiles` indexado por el nombre de cada perfil y un campo `active` opcional. Cada entrada puede incluir `orchestrator.model`, `orchestrator.thinking` y una configuración de worker. AETHER muestra el perfil activo y la información de modelo/esfuerzo que logra leer; puede listar un perfil incompleto aunque no tenga modelo de orquestador, pero no puede seleccionarlo como perfil de lanzamiento válido.

Ejemplo esquemático de campos (no es un perfil listo para usar; los modelos deben ser válidos en tu instalación):

```json
{
  "active": "perfil-de-ejemplo",
  "profiles": {
    "perfil-de-ejemplo": {
      "orchestrator": { "model": "proveedor/modelo", "thinking": "medium" },
      "worker": { "model": "proveedor/modelo" }
    }
  }
}
```

## Elegir y comprobar un perfil

1. En el chat, escribe `/profile` para ver perfiles disponibles; `/profile <nombre>` selecciona uno y muestra el cambio que AETHER puede observar. El perfil seleccionado afecta las futuras sesiones de Gentle Shell, no cambia las sesiones ya iniciadas.
2. En **Este PC**, revisa el perfil y el modelo marcados en la [pantalla de inicio](launch-picker.md). El pie indica si **Enter** avanza o lanza. Una sugerencia no cambia el perfil activo. Si eliges [**Máquina virtual**](compute/launch-location.md), los perfiles del PC no se envían.
3. Después del inicio, compara el modelo/esfuerzo reportado por la sesión con lo que esperabas. La tarjeta confirma la configuración solicitada; el evento observado confirma lo que reportó el agente.
4. Si el perfil desaparece o falla su lectura, comprueba ruta, sintaxis JSON, clave `profiles`, nombre exacto y que el perfil tenga `orchestrator.model`. AETHER presenta el motivo de rechazo; vuelve al selector tras corregir el archivo.

El router recomienda perfiles únicamente entre los perfiles guardados que logra cargar. Las lecturas de cuota pueden estar ausentes o quedar desactualizadas; no equivalen a garantía de saldo ni a estimación de coste. Decide con el estado que ofrece el proveedor y las condiciones de tu cuenta.

## Variantes y límites

- Los modelos de proveedor puente se normalizan para compararlos con el nombre canónico cuando corresponde; no edites un modelo a partir de un ejemplo sin comprobar que ese modelo exista en Gentle Shell.
- El launcher acepta las opciones conocidas del perfil, no parámetros arbitrarios añadidos por la solicitud. La configuración efectiva depende del adaptador de Gentle Shell y del estado disponible al iniciar.
- No pegues claves de proveedor en `profiles.json` ni en una tarea. Configura credenciales mediante el mecanismo propio del proveedor/Gentle Shell.
- Si no hay perfiles legibles, `/profile` no puede elegir uno. No hay nombres de reserva incorporados por esta guía.

## Referencias

- [Carga y validación de perfiles](../src-tauri/src/terminal/gentle_profiles.rs), [aplicación de opciones al lanzamiento](../src-tauri/src/aether/dispatch/effective.rs)
- [Decisión de enrutamiento](aether-agent-routing-decisions.md) · [lanzar una misión](aether-dispatch.md) · [proveedores](aether-providers.md)

[Índice de documentación](README.md)
