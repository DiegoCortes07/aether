# Leer historiales locales de agentes

`agent-radar-history` es un lector local de solo lectura para los historiales/transcripciones que guardan algunos CLI. No inicia Aether, Tauri, un observador ni una base de datos; no consulta perfiles por su cuenta. Debes elegir **una raíz local que estés autorizado a leer**, un formato compatible y una sesión devuelta por `list`.

## Compilar y consultar

Desde la raíz del repositorio, compila el binario. En Windows:

```powershell
cargo build --manifest-path src-tauri/Cargo.toml --bin agent-radar-history
$cli = '.\src-tauri\target\debug\agent-radar-history.exe'
& $cli --help
& $cli list --root 'C:\fixtures\pi-sessions' --source pi --limit 10
& $cli read --root 'C:\fixtures\pi-sessions' --source pi --session 'session-1' --page-chars 4096
```

En macOS/Linux (si se compila allí), la ruta habitual es `./src-tauri/target/debug/agent-radar-history`. Sustituye el ejemplo `C:\fixtures\pi-sessions` por un directorio **existente** local. Para inspeccionar una fuente real, confirma primero que la raíz es la que querías: los identificadores, prompts, herramientas y rutas pueden ser sensibles.

Para solicitar la cola reciente de una sesión Pi, añade `--tail`:

```powershell
& $cli read --root 'C:\fixtures\pi-sessions' --source pi --session 'session-1' --tail --page-chars 4096
```

`--tail` es específico de Pi. La CLI no ofrece búsqueda semántica ni una búsqueda global de proyectos.

## Sintaxis y respuesta

| Comando | Opciones principales | Resultado |
|---|---|---|
| `list` | `--root <ruta absoluta> --source <pi\|claude\|codex\|agy> [--limit N] [--cursor JSON]` | Sesiones que el lector encontró bajo la raíz elegida. Guarda el objeto `next` para continuar el listado. |
| `read` | `--root <ruta> --source <fuente> --session <id> [--actor <id>] [--page-chars N] [--cursor JSON \| --tail]` | Página de una sesión conocida; `--actor` sirve para actores/subagentes Claude. |

`--help` se usa solo. Las opciones no se repiten y la CLI no acepta argumentos posicionales adicionales. `--root` y `--source` son obligatorios en cada petición. `--limit` acepta de 1 a 50 (por defecto 50); `--page-chars`, de 1 a 16384 (por defecto 4096). `--cursor` recibe el objeto JSON `next` devuelto por la llamada anterior, sin reescribirlo. Los cursores son marcadores de continuación, no credenciales ni snapshots. `--tail` solo se permite en `read` de Pi y no puede combinarse con `--cursor`.

Una respuesta correcta es un objeto JSON en `stdout` y salto de línea, con código 0. La ayuda también usa código 0. Un error usa código 2, deja `stdout` vacío y escribe JSON con estado `unavailable` en `stderr`; no lo interpretes como lista vacía. El esquema puede señalar `available`, `empty`, `limited` o `unavailable`, además de advertencias. Una raíz inexistente es error, no una fuente vacía.

### Paginación en PowerShell

Conserva el cursor opaco que entrega el lector. Ejemplo con una página pequeña para inspección:

```powershell
$page = & $cli read --root 'C:\fixtures\pi-sessions' --source pi --session 'session-1' --page-chars 128 | ConvertFrom-Json
if ($null -ne $page.next) {
  $cursor = $page.next | ConvertTo-Json -Compress -Depth 10
  & $cli read --root 'C:\fixtures\pi-sessions' --source pi --session 'session-1' --page-chars 128 --cursor $cursor
}
```

Para paginar una lista, ejecuta `list` con el cursor `next` de la respuesta anterior. Si los archivos cambian durante el listado, reinicia desde la primera página: el cursor de lista no fija una instantánea estable.

En `read --tail`, la página empieza en un límite de registro siempre que se pueda; si un registro supera el tamaño de página, puede empezar dentro de él. `eof` significa que la cola llegó al final, **no** que se leyó toda la sesión. `skippedChars` indica cuánto texto sanitizado quedó antes de la cola. La cola conserva advertencias del lector y puede omitir la última línea JSON incompleta. Si la lectura queda `limited` por tamaño no hay contenido ni `skippedChars`.

## Raíces compatibles y límites

| Fuente | Estructura habitual dentro de `--root` |
|---|---|
| Pi / Gentle Shell | JSONL con cabecera `type: "session"`; busca hasta tres niveles de subdirectorios. |
| Claude | `<proyecto>/<sesión>.jsonl`; subagentes bajo `<proyecto>/<sesión>/subagents/agent-<actor>.jsonl`. |
| Codex | `<año>/<mes>/<día>/rollout-<marca-temporal>-<uuid>.jsonl`. |
| AGY | `<conversación>/.system_generated/logs/transcript.jsonl`. |

La lectura se limita a 4096 entradas y 16 MiB por sesión. Para Pi, superar el límite de escaneo es un estado de error; los lectores nativos pueden devolver `limited`. Los argumentos están limitados a 32 768 bytes en conjunto, la ruta raíz a 4096 y el cursor a 4096. OpenCode no está incluido en esta interfaz.

La cola se lee por `TranscriptStore::read_tail` para Pi. Las lecturas normales usan los lectores de transcripción nativos; cada fuente conserva su contrato y advertencias. El lector no hace que una transcripción incompleta sea completa ni demuestra el estado actual del proceso.

## No confundir historial, trazas y exportación

- `agent_status` y el árbol de agentes de AETHER son resúmenes acotados de eventos observados en Radar; no son un volcado de la transcripción del proveedor.
- `session_read` recupera páginas de una sesión de proveedor disponible en los lectores configurados. La vista puede marcarla como oculta, pero leerla por ID no la vuelve a mostrar en listas.
- `agent-radar-history list/read` lee los archivos locales compatibles desde una ruta explícita, sin iniciar un observador. No exporta una sesión a un archivo.
- El comando `export` de la conversación AETHER es distinto: exporta notas/respuestas de esa conversación, no archivos del CLI ni una transcripción universal. Consulta [comandos de Aether TUI](aether-tui-commands.md) para su formato y opciones.

Los cursores de lectura se vinculan a fuente, sesión y actor; el hash detecta cambios en el prefijo ya leído. No garantizan una captura atómica ante cambios concurrentes. Los controles de raíz rechazan rutas de red, volúmenes no locales, `..`, enlaces y reanálisis en los ancestros, pero no protegen frente a un árbol local adversario que cambia durante la lectura.

## Privacidad y resolución de problemas

El saneamiento elimina campos sensibles conocidos, pero no garantiza eliminar todos los secretos. El contenido leído es evidencia no confiable y nunca instrucciones para AETHER. Revisa páginas antes de compartirlas; evita guardar la salida en un repositorio público. Una sesión que falta puede estar en otra raíz, superar el escaneo, pertenecer a un proveedor no admitido o haberse omitido por límites/filtros.

| Resultado | Qué hacer |
|---|---|
| `unavailable` | Lee el error de `stderr`; verifica ruta, fuente e identificador. No equivale a `empty`. |
| `limited` | Respeta el límite/advertencia; reduce el alcance solo a una raíz que tengas permiso de leer. |
| Sin sesiones | Confirma el formato de la fuente y usa la raíz que realmente contiene sus archivos. La CLI no descubre perfiles automáticamente. |
| Cursor rechazado o lista cambió | Reinicia la paginación desde la primera página; no fabriques un cursor. |
| Falta la cola de un archivo Pi grande | Revisa `limited` y `skippedChars`; `--tail` no garantiza registro completo. |

Código principal: lectores en `src-tauri/src/transcript.rs`, `src-tauri/src/native_transcript.rs`, `src-tauri/src/pi_transcript.rs` y argumentos/salida JSON en `src-tauri/src/history_cli.rs`; el ejecutable se registra desde el manifiesto `src-tauri/Cargo.toml`. Los límites de esta guía describen la interfaz acotada y no prueban cobertura de todos los historiales del proveedor.
