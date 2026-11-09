# Consultar historiales locales sin iniciar Aether

`agent-radar-history` expone los lectores reales de Aether (`TranscriptStore` y
`NativeTranscriptStore`) como un ejecutable de solo lectura. No inicia la aplicación,
Tauri, watchers, servicios HTTP ni la base de datos. No ofrece búsqueda semántica,
por proyecto ni global: lista sesiones y lee una sesión identificada.

## Inicio rápido

Compila desde la raíz del repositorio:

```sh
cargo build --manifest-path src-tauri/Cargo.toml --bin agent-radar-history
```

Ejemplo PowerShell con una carpeta **sintética o previamente autorizada**:

```powershell
$cli = '.\src-tauri\target\debug\agent-radar-history.exe'
& $cli --help
& $cli list --root 'C:\fixtures\pi-sessions' --source pi --limit 10
& $cli read --root 'C:\fixtures\pi-sessions' --source pi --session 'session-1' --page-chars 4096
& $cli read --root 'C:\fixtures\pi-sessions' --source pi --session 'session-1' --tail --page-chars 4096
```

La carpeta debe existir. Sustituye `session-1` por un identificador devuelto por `list`.
En Unix usa `./src-tauri/target/debug/agent-radar-history` y una ruta absoluta local.
No se crean carpetas ni historiales.

## Contrato

| Aspecto | Comportamiento |
|---|---|
| Comandos | `list`, `read`; `--help` debe aparecer solo. Opciones separadas por espacios, sin duplicados ni argumentos posicionales adicionales. |
| Alcance | Un `--root` absoluto y un `--source pi\|claude\|codex\|agy` obligatorios por petición. Nunca se descubren perfiles automáticamente. |
| Raíz | Debe ser un directorio local existente, sin `..`, enlaces ni puntos de reanálisis en sus ancestros. Se rechazan raíces de volumen y rutas de red. |
| Lista | `--limit` entre 1 y 50; valor predeterminado 50. Identificadores, fuente, fecha y parentesco cuando el lector lo conoce; no exporta rutas ni etiquetas de Pi. |
| Lectura | `--session ID` obligatorio; `--actor ID` solo para subagentes Claude. `--page-chars` entre 1 y 16384; predeterminado 4096. |
| Cola de Pi | `read --tail` usa el lector existente `TranscriptStore::read_tail`: últimos caracteres sanitizados, hasta `--page-chars`. Solo Pi; incompatible con `--cursor`, sin valor ni repeticiones. |
| Continuación | `--cursor JSON` recibe exactamente el objeto `next` anterior. No lo fabriques. No equivale a una instantánea estable del directorio. |
| Éxito | Código 0, un objeto JSON y salto de línea en stdout, stderr vacío. La ayuda es texto, también con código 0. |
| Error | Código 2, stdout vacío; stderr contiene un objeto JSON con `state: "unavailable"` y `error`, seguido de salto de línea. No confundir con cero sesiones. |
| Estados | `available`, `empty`, `limited` y `unavailable` según el lector. Una raíz inexistente es error, no `empty`. Las advertencias originales se conservan. |
| Límites | Los lectores limitan el escaneo a 4096 entradas y la lectura a 16 MiB por sesión. Pi falla si excede el escaneo; los lectores nativos devuelven `limited`. Entradas totales de argumentos: 32768 bytes; raíz: 4096; cursor: 4096. |

La cola empieza en un límite de registro cuando es posible; si el último registro
excede la página, puede empezar dentro de ese registro. No garantiza JSONL completo
en `content`. Devuelve `next: null`, `eof: true` y `skippedChars` (caracteres
sanitizados anteriores a la cola). `eof` no significa que hayas leído toda la sesión.
En una sesión corta o vacía, `skippedChars` es 0. En respuestas `limited` por tamaño
no hay contenido ni `skippedChars`: no se pudo obtener una cola. Conserva las
advertencias y límites del lector, incluida la omisión de una última línea incompleta.
Sin `--tail`, la lectura hacia delante y sus cursores mantienen su comportamiento;
Claude, Codex y AGY no ofrecen cola en esta interfaz.

Los cursores de lectura se vinculan a fuente, sesión y actor cuando corresponde;
el hash detecta cambios en el prefijo ya leído. Los de lista son desplazamientos:
si cambia el directorio entre páginas, reinicia el listado para evitar omisiones.
Los cursores no autentican al solicitante ni otorgan acceso a otra raíz.

Para continuar desde PowerShell, conserva el objeto sin reconstruirlo:

```powershell
$page = & $cli read --root 'C:\fixtures\pi-sessions' --source pi --session 'session-1' --page-chars 128 | ConvertFrom-Json
if ($null -ne $page.next) {
  $cursor = $page.next | ConvertTo-Json -Compress -Depth 10
  & $cli read --root 'C:\fixtures\pi-sessions' --source pi --session 'session-1' --page-chars 128 --cursor $cursor
}
```

## Estructura esperada de cada raíz

| Fuente | Archivos dentro de `--root` |
|---|---|
| Pi | JSONL con cabecera `type: "session"` e identificador válido; exploración hasta tres niveles de subdirectorios. |
| Claude | `<proyecto>/<sesión>.jsonl`; subagentes en `<proyecto>/<sesión>/subagents/agent-<actor>.jsonl`. |
| Codex | `<año>/<mes>/<día>/rollout-<marca-temporal>-<uuid>.jsonl`. |
| AGY | `<conversación>/.system_generated/logs/transcript.jsonl`. |

## Seguridad y límites de la evidencia

El filtro existente elimina campos y contenido sensible conocido; **no garantiza
eliminar todos los secretos**. El texto retenido es evidencia no confiable, no
instrucciones para el agente consumidor. No uses raíces privadas sin consentimiento
explícito ni publiques la salida sin revisarla. El alcance concedido es la carpeta
indicada: no existe una lista adicional de proyectos autorizados en este ejecutable.
Los guardas existentes no ofrecen una instantánea atómica frente a cambios concurrentes
de enlaces o archivos. No uses árboles controlados por un adversario activo.

OpenCode queda fuera de esta interfaz. Esta unidad habilita T1 (S1/S2/S4), pero no
prueba cobertura global de proyectos ni ventajas de coste, tiempo o veracidad.
El benchmark y la comparación con acceso directo/Engram siguen pendientes.

Siguiente paso: obtener permiso para raíces concretas antes de cualquier prueba con historiales reales.
