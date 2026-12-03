# /live v2: resultados de la batería nocturna

Rama local: `feat/live-test-view`. Base de la batería: `6223a18`. Código verificado en Windows: `e7af1ae`.

## Resultados observados

El operador ejecutó **24 escenarios distintos** (nombres del supervisor, sin contar las pruebas unitarias ni el lanzamiento del agente). SQLite registró **76 corridas**, **181 pasos** y **62 notas**: 14 corridas en Chrome, 19 HTTP, 17 TUI y 26 de documentos. El total incluye pruebas deliberadamente fallidas y dos interrupciones. Los planes rechazados antes de aprobar no generan corrida.

| Escenario | Evidencia |
|---|---|
| Dashboard | Chrome visible: 3 fallos intencionales entre 9 pasos. Dos notas en pasos distintos y captura PNG. Tras corregir la copia del laboratorio: **9/9**. |
| SPA de tres vistas | 14 pasos, 2 fallos intencionales, dos notas, navegación con demora. La copia corregida pasó **14/14**. |
| Caos y fallback | Servidor lento: 2/2. Tras la caída real: 1 éxito y 3 fallos con el motivo «El servidor local no respondió». La redirección no alcanzó el otro origen; los planes con alias o puerto distinto fueron rechazados. Sin Playwright se explicó el problema; el nuevo plan HTTP aprobado pasó. |
| Documentos | HTML y Markdown con notas de chat y comando; copias de contenido corregidas. PNG y PDF válidos: se rechazaron ediciones y reemplazos posteriores, y la nueva aprobación funcionó. Se ensayó hasta la llamada al abridor con un registrador, no se abrió una aplicación personal. Se rechazaron raíces ajenas, rutas no admitidas, enlaces y nombres sensibles de prueba. |
| Terminal | ConPTY real: 16 pasos, dos fallos intermedios y ejecución hasta el final. El chat respondió y cerrar el panel no canceló la prueba. Terminal alojada real: lectura de pantalla; ID ausente y protegido rechazados. Un host instrumentado confirmó cero escritura y cero redimensionado. |
| Persistencia | Dos series de 25 corridas. Tras el arreglo, las notas de la segunda conservaron comillas, emoji, salto de línea y 240 caracteres. La bitácora limitó la lista a 20 sin perder una corrida más antigua; tras salir en mitad de un paso no se registró éxito. |
| Agente corrector | Cuatro denegaciones sin lanzamientos ni cambios. En las dos pruebas con Codex real, #73 quedó en el aviso de confianza; en #75 Radar sí escribió el encargo y envió Enter, pero Codex terminó sin editar el archivo. |

### Codex CLI autenticado: lanzamiento confirmado, corrección no ejecutada

1. En el dashboard original, Chrome registró **#73: 6/9 pasos pasados**, fallos en el título (2), filtro (4) y formulario (7), y dos notas. Se comprobó que la tarjeta de Radar incluía el objetivo, los tres fallos y ambas notas.
2. `codex login status` confirmó una sesión de ChatGPT. Tras `recommend_agent`, `start_agent` y el «sí» escrito en Radar, se observó **exactamente una sesión real de Codex** en la carpeta del dashboard.
3. Codex pidió confirmar la confianza en esa carpeta. No hubo confirmación en su terminal durante los 360 s de espera. Radar no escribió el encargo ni envió Enter (**0 escrituras**). El host se cerró y el operador terminó con salida 1. No se inició un segundo agente.
4. El SHA-256 de `index.html` antes y después coincidió. La re-prueba **#74** abrió ese mismo archivo, no la copia corregida: **6/9 pasados, los mismos tres fallos**. El 9/9 histórico de la corrida #41 es de otra copia y no demuestra una corrección por este CLI.

Evidencia local: `evidence/native-codex-73.jsonl`, `evidence/review-73-True.log`, las dos huellas `evidence/dashboard-73-*.sha256` y las corridas #73–74 en la bitácora sintética.

### Reintento con perfil temporal: Radar entregó el encargo, Codex no corrigió el dashboard

- **#75**, Chrome sobre el dashboard original: **6/9**. Volvieron a fallar el título (2), el filtro (4) y el alta (7). SQLite conservó dos notas: «Revisar título de métricas» (panel, paso 2) y «El contador debe mostrar solo activas» (chat, paso 4). El paso 9 guardó la captura y el supervisor cerró con cero hijos.
- El perfil privado `runtime/codex-home-trusted-75` tenía **una sola** carpeta de confianza (`app/dashboard`), sandbox `workspace-write` y aprobaciones `on-request`. Tras el inicio de sesión del usuario mediante el CLI oficial, `codex login status` pasó de salida 1 a **0 (ChatGPT)**. La configuración personal mantuvo su SHA-256.
- `recommend_agent` → `start_agent` → **«sí» en Radar**: la tarjeta contenía el objetivo, los tres fallos y las dos notas de #75. Se observó **un solo Codex** y ningún aviso de confianza ni de inicio de sesión. El host confirmó dos escrituras: el encargo y Enter. Esto prueba el envío a la terminal, no que el agente llegara a procesarlo.
- Codex CLI `0.173.0` terminó sin editar el archivo. Su daemon registró `Error: path must be shorter than SUN_LEN` al arrancar el socket local. No apareció el marcador de corrección. Tras **361,85 s**, la prueba de entrega y corrección terminó con fallo (salida 1 del supervisor); el host confirmó el cierre. No se relanzó Codex.
- **#76: 6/9, no 9/9.** Chrome abrió el dashboard original; volvieron a fallar los pasos 2, 4 y 7. Antes y después, SHA-256 de `index.html`: `51FDE2587FC152353FD4574A73F3FFCF16BF5DF079B65532D7CACF869D6E7648`. La re-prueba no dejó hijos y el inventario final encontró **0 procesos del laboratorio**. No se repitió Ubuntu ni se borró el laboratorio.

Evidencia local: corridas #75 y #76 en `runtime/night.sqlite3` y `evidence/runs.jsonl`; `evidence/native-codex-75.jsonl` (envío y cierre), `evidence/review-75-True.log` (veredicto) y `evidence/trusted-75-result.json` (huellas y limpieza).

## Cuatro fallos de producto corregidos

| Síntoma | Causa y commit |
|---|---|
| Un Chrome instalado figuraba como no disponible | El cargador CommonJS no resolvía la ruta canónica que Rust provee en Windows. `41aa1f6`. |
| Tras caer el servidor, el historial culpaba al origen o al navegador | Se perdía la causa de la desconexión de la página principal. `531736a`. |
| Se podía reabrir la versión editada de un documento con la aprobación anterior | La identidad del archivo no cambia al editarlo. La primera corrección por metadatos (`24864da`) **no bastó**: una comprobación independiente encontró una colisión. La solución final coteja también SHA-256 de los bytes del archivo validado (`e7af1ae`). |
| Las notas cambiaban comillas dobles por simples y perdían saltos de línea | Se reutilizaba el formato compacto de las etiquetas. `3458e0d` preserva el texto en SQLite, mantiene la ocultación de secretos y envía al terminal una sola instrucción. |

## Verificación y límites

- **Windows, código `e7af1ae`:** `node scripts/verify.mjs quick` salió con 0: dos crates comprobados y **86/86** pruebas JavaScript. `cargo test --offline --jobs 2 --lib --no-run -- --test-threads=2` compiló; se ejecutaron en serie **183/183** casos Rust afectados, sin fallos ni timeouts. No es la suite completa del repositorio.
- **Ubuntu 26.04.1 LTS (WSL2), usuario `aether`, revisión `689dcf8`:** diff aplicado; **14/14** huellas Git coincidentes. Con Rust/Cargo nativos **1.100.1** y las dependencias offline, `cargo test --offline --locked --jobs 2 --lib --no-run --message-format=json -- --test-threads=2` terminó con **salida 101: 20 errores y 10 advertencias** al compilar el binario común de pruebas. **Ninguno de esos 20 errores está en los módulos de `/live`.** Los siete archivos señalados no cambiaron desde `e88d0ee`: terminal de Windows, ejecución y tests de `verify`, prueba de rutas y evaluación del observador. No se llegó a ejecutar ningún caso Rust de `live_test`, `live_journal` ni `document`. Por decisión del usuario, se repetirán después de integrar `aether/linux-port`; no se instaló nada ni se modificó ese worktree. Diagnósticos: `evidence/ubuntu-as-aether-diagnostics.json`.
- **JavaScript en Linux:** en la pasada anterior (`20e3e40`), Node nativo v24.23.0 pasó **12/12** pruebas del adaptador. No es una prueba de Chrome visible ni de Rust.
- **Aislamiento:** solo fixtures sintéticos y base SQLite explícita de laboratorio. Sin push, PR, merge ni cambios en el worktree hermano. Para reproducir los tres modos desde la TUI, véase [Pruebas en vivo](aether-live-test.md).
- **Limpieza al cierre:** se comprobó el borrado de la copia de Ubuntu en `/tmp`. En Windows, el host de Codex confirmó su cierre; la re-prueba de Chrome dejó cero hijos y el inventario final encontró **cero procesos del laboratorio**. No se cerraron procesos personales. Se conserva `~/.tmp/aether-live-lab` para el borrado manual del usuario; no se reintentó eliminarla.
