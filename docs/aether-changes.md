# «Cambios»: archivos modificados por agente y por proyecto, con edición de líneas

Diseño de la vista que muestra qué archivos modificó cada agente, agrupados también por proyecto, y que deja corregir
líneas sin salir de Aether. Se abre con `c` en el radar o con `/changes`.

## Qué había antes de esta vista

- **Interfaz.** La aplicación de escritorio ya no existe ([ARCHITECTURE.md](ARCHITECTURE.md)); la única interfaz es la TUI
  (`aether-tui`, ratatui). La vista va ahí.
- **Archivos por sesión.** La ventana `3 Archivos` del detalle lista nombres cortos de una sola sesión, sacados de los
  eventos (`tui/last.rs`). No abre nada, no mira git y no agrupa.
- **Diff de misión.** `/diff <misión>` imprime el diff en el chat, recortado.
- **Diff por archivo.** `file_diff.rs` calcula el de un archivo contra `HEAD` sin ejecutar filtros del repositorio. Lo
  usaba la aplicación de escritorio; hoy no lo usa nadie.
- **Escritura.** `aether/edit` tiene los guardias de ruta (`paths.rs`) y el reemplazo atómico (`patch.rs`) de las
  microediciones de AETHER.

## Opciones evaluadas

| Opción | A favor | En contra | Decisión |
|---|---|---|---|
| Ampliar la ventana `3 Archivos` | Ya existe | Es de una sesión y muy estrecha para un diff | No |
| Imprimir diffs en el chat | Nada nuevo que dibujar | No se puede navegar ni editar | No |
| Abrir `$EDITOR` o VS Code | Editor completo | Sale de Aether y no avisa de un agente vivo ni de un conflicto | No |
| Añadir un widget de editor (`tui-textarea`) | Menos código propio | Dependencia nueva; no conserva finales de línea mixtos ni marca líneas | No |
| **Vista a pantalla completa propia** | Mismo lenguaje visual que la Bandeja y las pruebas en vivo; sin dependencias | Hay que escribir un editor pequeño | **Sí** |

## Quién cambió cada archivo

Git dice **qué** cambió, pero no **quién**. Los eventos dicen qué herramienta de qué agente nombró un archivo, pero no
ven lo que un agente escribe desde la shell. La vista cruza las dos fuentes y siempre dice de dónde sale la atribución:

| Evidencia | Cuándo | Cómo se ve |
|---|---|---|
| **Observado** | Una herramienta de edición de la sesión (o de su subagente) nombró el archivo y terminó bien, o está abierta ahora | Icono del agente en su color |
| **Por su worktree** | Git lo da por cambiado, nadie lo nombró, y en ese worktree enlazado trabajó una sola sesión raíz | Icono apagado y «por su worktree» |
| **Sin agente** | Git lo da por cambiado y no se cumple ninguna de las anteriores | Grupo «sin agente atribuible» |

Reglas:

- Si varios agentes nombraron el mismo archivo, sale en el grupo de cada uno y el diff los nombra a todos. El diff es del
  archivo, no de un agente: no se inventa un reparto de líneas.
- Una edición que falló, que el usuario rechazó o que quedó sin final no cuenta. Codex no informa del estado de sus
  herramientas: solo cuenta un parche cuya respuesta dice que se aplicó.
- En una carpeta compartida (el checkout principal) nunca se infiere nada: ahí también escribe el usuario.
- Un subagente que vive dentro de la sesión de su padre (Claude Code) cuenta en el grupo de la sesión raíz.
- Los eventos están en memoria (5 000 como máximo). Lo que salió de esa ventana pasa a «por su worktree» o «sin agente».
- Lo que un adaptador no cuenta no se puede atribuir: de un parche de Codex con varios archivos solo llega el primero, y los
  eventos de OpenCode no traen la ruta.
- Se listan 400 archivos por carpeta, más todos los que se vio editar a un agente. Los demás se cuentan al final de la lista.

### Contra qué se compara

- Checkout principal: contra `HEAD` (lo que falta confirmar).
- Worktree enlazado: contra el ancestro común con el `HEAD` de su repositorio de origen. Así se ve todo el trabajo de una
  misión, también lo que el agente ya confirmó en su rama.

Un proyecto agrupa su checkout y sus worktrees, con la misma asociación que ya usa el radar.

## Modelo de edición

Se edita **el archivo entero**, situado en la línea del diff en la que estabas. Un editor de fragmentos obligaría a
recolocarlos si el archivo se mueve, que es justo el error que se quiere evitar.

1. **Abrir.** Lee los bytes y guarda esa copia como base. Cada línea conserva su propio final (`\n`, `\r\n` o ninguno) y se
   respeta el BOM: una línea que no tocas vuelve al disco byte a byte.
2. **Guardar** (`Ctrl+S`). Comprueba otra vez la ruta, escribe un temporal en la misma carpeta y, justo antes de
   reemplazar, vuelve a leer el archivo y lo compara con la base. Se puede seguir escribiendo mientras tanto.
3. **Conflicto.** Si cambió, no se escribe nada y se ofrece: `Ctrl+R` cargar la versión del disco (`Ctrl+Z` trae la mía),
   `Ctrl+O` guardar la mía encima, o `Esc` seguir editando. `Ctrl+O` toma como base nueva la versión que se acaba de
   encontrar, así que un tercer cambio vuelve a dar conflicto: nunca hay una escritura a ciegas. La pregunta aparece sola,
   quizá a media palabra; por eso ninguna respuesta es una letra suelta ni otro `Ctrl+S`, y lo que se teclea sigue yendo al
   texto.
4. **Mientras está abierto** se compara con el disco cada 2 segundos. Sin nada por guardar, la versión nueva ocupa su lugar;
   con algo escrito, el marco dice «cambió en disco».
5. **Nunca** hay commit, `git add` ni formateo automático.

### Agente vivo

| Situación | Aviso | Al guardar |
|---|---|---|
| Tiene abierta una herramienta de edición sobre ese archivo | `● <agente> lo está editando` (ámbar) | Pide un segundo `Ctrl+S` |
| Está trabajando y ya editó ese archivo | `● <agente> sigue activo` | Pide un segundo `Ctrl+S` |
| Trabaja en esa carpeta pero no se le vio tocar el archivo | Ninguno en el archivo | La detección de conflicto lo cubre |

## Seguridad

- **Ver** exige la misma puerta que `git_status`: la carpeta está en una raíz de trabajo o es un proyecto observado.
- **Editar** es más estricto: la carpeta está dentro de una raíz de trabajo, o es un worktree que **el propio repositorio**
  (que sí está en una raíz) lista en `git worktree list`. Lo que diga el worktree de sí mismo no autoriza nada.
- El archivo pasa por `edit::paths`: existe, no sale de la carpeta ni por enlaces, no está en `.git`, no parece un secreto y
  no es de los datos de Aether. Con una ruta protegida tampoco se muestra el diff.
- Solo texto UTF-8 sin NUL y de hasta 1 MiB. No se crean, borran ni renombran archivos.
- Git corre con `SystemRunner`: sin hooks, sin fsmonitor, sin `textconv` ni diff externo. Los filtros de contenido del
  repositorio (`filter.<nombre>.clean`) se anulan en cada lectura: son órdenes que un agente podría elegir. Un archivo con
  filtro sale en la lista sin recuento y se ve sin marcar los cambios.
- Leer no escribe el índice ni toma su bloqueo. Por eso se usa `git diff-index` y no `git diff`, que lo reescribe aunque se
  le pida lo contrario.
- La vista es del usuario. No añade herramientas al modelo y no cambia `/edits` ni `/autonomy`.

**Límite conocido.** Entre la última lectura y el reemplazo queda un instante en el que otro proceso podría escribir. Ni
Windows ni Linux ofrecen «reemplaza solo si no cambió» para procesos que no cooperan; la comprobación se hace lo más tarde
posible, con el temporal ya escrito en disco.

## La pantalla

Ocupa toda la pantalla, con la misma franja superior que las pruebas en vivo. A la izquierda, la lista; a la derecha, el
archivo seleccionado. Cada parte tiene su marco y el encendido es el que recibe las teclas. Enter entra en él a todo el ancho y Esc vuelve a la lista. Siempre se ve el archivo completo, con las
líneas añadidas y quitadas marcadas en su sitio, y se abre en el primer cambio. Si no hay con qué comparar (sin
diferencias, con filtro o sin git), se ve igual, sin marcas. Con menos de 90 columnas la lista ocupa toda la pantalla. Las teclas están en
[aether-tui.md](aether-tui.md#cambios).

```
  ± cambios    por agente   por proyecto                                          Esc cierra   ✦ AETHER

 ╭ 4 archivos ─────────────────── +253 −44 ╮ ╭ src/tui/theme.rs ─────────────────── ━━━━━  +12 −3 ╮
 │ ✻ claude  Aether         ● trabajando 3 │ │ ✻ claude   desde main   ● claude lo está editando  │
 │❯ ~ theme.rs    src/tui   ━━━━━  +12  −3 │ ├────────────────────────────────────────────────────┤
 │  + changes.rs  src/tui   ━━━━━ +240     │ │  41   let a = 1;                                   ┃
 │  − viejo.rs    src       ━━━━━      −40 │ │  42 − let b = 2;                                   ┃
 │                                         │ │  42 + let b = 3;                                   │
 │ sin agente atribuible                 1 │ │                                                    │
 │  ~ README.md             ━━━━━   +1  −1 │ │                                                    │
 ╰─────────────────────────────────────────╯ ╰────────────────────────────────────────────────────╯
   j k  moverte    Enter  abrir    e  editar    Tab  por proyecto    r  releer
```

## Dónde está el código

| Parte | Archivo |
|---|---|
| Atribución, agrupación y estado de git | `src-tauri/src/aether/changes.rs` |
| Permiso de carpeta, abrir y guardar con conflicto | `src-tauri/src/aether/changes/file.rs` |
| Archivo completo con sus cambios contra una base | `src-tauri/src/file_diff.rs` (`diff_whole`) |
| Vista, teclas y trabajo fuera del hilo de la interfaz | `src-tauri/src/tui/changes.rs` |
| Editor de líneas | `src-tauri/src/tui/changes/editor.rs` |
| Dibujo | `src-tauri/src/tui/changes/draw.rs` |
