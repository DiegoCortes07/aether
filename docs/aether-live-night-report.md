# /live v2: resultados de la batería nocturna

Rama local: `feat/live-test-view`. Base de la batería: `6223a18`. Código verificado en Windows: `e7af1ae`.

## Resultados observados

El operador ejecutó **22 escenarios distintos** (nombres del supervisor, sin contar las pruebas unitarias ni el agente doble). SQLite registró **72 corridas**, **145 pasos** y **58 notas**. Son 10 corridas en Chrome, 19 HTTP, 17 TUI y 26 de documentos. El total incluye pruebas deliberadamente fallidas y dos procesos interrumpidos: no equivale a 72 éxitos. Los planes rechazados antes de aprobar no generan corrida.

| Escenario | Evidencia |
|---|---|
| Dashboard | Chrome visible: 3 fallos intencionales entre 9 pasos. Dos notas en pasos distintos y captura PNG. Tras corregir la copia del laboratorio: **9/9**. |
| SPA de tres vistas | 14 pasos, 2 fallos intencionales, dos notas, navegación con demora. La copia corregida pasó **14/14**. |
| Caos y fallback | Servidor lento: 2/2. Tras la caída real: 1 éxito y 3 fallos con el motivo «El servidor local no respondió». La redirección no alcanzó el otro origen; los planes con alias o puerto distinto fueron rechazados. Sin Playwright se explicó el problema; el nuevo plan HTTP aprobado pasó. |
| Documentos | HTML y Markdown con notas de chat y comando; copias de contenido corregidas. PNG y PDF válidos: se rechazaron ediciones y reemplazos posteriores, y la nueva aprobación funcionó. Se ensayó hasta la llamada al abridor con un registrador, no se abrió una aplicación personal. Se rechazaron raíces ajenas, rutas no admitidas, enlaces y nombres sensibles de prueba. |
| Terminal | ConPTY real: 16 pasos, dos fallos intermedios y ejecución hasta el final. El chat respondió y cerrar el panel no canceló la prueba. Terminal alojada real: lectura de pantalla; ID ausente y protegido rechazados. Un host instrumentado confirmó cero escritura y cero redimensionado. |
| Persistencia | Dos series de 25 corridas. Tras el arreglo, las notas de la segunda conservaron comillas, emoji, salto de línea y 240 caracteres. La bitácora limitó la lista a 20 sin perder una corrida más antigua; tras salir en mitad de un paso no se registró éxito. |
| Agente corrector | Radar preparó encargos en español con objetivo, fallos y notas. Cuatro denegaciones con host real: ningún agente, escritura ni cambio en los archivos. La aprobación entregó una sola instrucción congelada al **doble de Codex**. Las copias corregidas para las pruebas las editó la **sesión actual de Codex** usando esos encargos, no un segundo CLI autenticado lanzado por Radar. El proveedor de chat del laboratorio fue determinista. |

## Cuatro fallos de producto corregidos

| Síntoma | Causa y commit |
|---|---|
| Un Chrome instalado figuraba como no disponible | El cargador CommonJS no resolvía la ruta canónica que Rust provee en Windows. `41aa1f6`. |
| Tras caer el servidor, el historial culpaba al origen o al navegador | Se perdía la causa de la desconexión de la página principal. `531736a`. |
| Se podía reabrir la versión editada de un documento con la aprobación anterior | La identidad del archivo no cambia al editarlo. La primera corrección por metadatos (`24864da`) **no bastó**: una comprobación independiente encontró una colisión. La solución final coteja también SHA-256 de los bytes del archivo validado (`e7af1ae`). |
| Las notas cambiaban comillas dobles por simples y perdían saltos de línea | Se reutilizaba el formato compacto de las etiquetas. `3458e0d` preserva el texto en SQLite, mantiene la ocultación de secretos y envía al terminal una sola instrucción. |

## Verificación y límites

- **Windows, código `e7af1ae`:** `node scripts/verify.mjs quick` salió con 0: dos crates comprobados y **86/86** pruebas JavaScript. `cargo test --offline --jobs 2 --lib --no-run -- --test-threads=2` compiló; se ejecutaron en serie **183/183** casos Rust afectados, sin fallos ni timeouts. No es la suite completa del repositorio.
- **Ubuntu 26.04.1 LTS (WSL2), revisión `20e3e40`:** en la segunda pasada autorizada, el diff aplicó limpio y las **14 huellas** coincidieron con Git. Node nativo de Linux v24.23.0 ejecutó `node --test --test-concurrency=1 scripts/live-browser.test.cjs`: **12/12**, salida 0. Son pruebas del adaptador, no otra sesión de Chrome visible. Las suites Rust de `live_test`, `live_journal` y documentos **no se ejecutaron**: no se encontró un toolchain Rust nativo utilizable. El verificador terminó con código **21** y eliminó la copia temporal. No se instalaron herramientas. La primera pasada había terminado antes, con código 19, por los finales CRLF de la copia inicial.
- **Qué falta para Rust en Linux:** las 211 dependencias públicas de `Cargo.lock` están disponibles en el laboratorio y se verificaron por SHA-256. Desde Windows, Cargo resolvió el grafo de Linux sin red; eso no compila ni ejecuta pruebas. Además, `cargo test --lib <filtro>` compila la biblioteca antes de filtrar casos. En esta rama, [la biblioteca](../src-tauri/src/lib.rs) incluye [el módulo de terminal](../src-tauri/src/terminal.rs), que carga [imports exclusivos de Windows](../src-tauri/src/terminal/win.rs) sin una condición de plataforma. Esos tres archivos no cambiaron desde `e88d0ee`. Es una limitación identificada por lectura del código, no un error observado de `rustc` en Ubuntu. Instalar el compilador por sí solo no garantiza que las suites arranquen.
- **Aislamiento:** solo fixtures sintéticos y base SQLite explícita de laboratorio. Sin push, PR, merge ni cambios en el worktree hermano. Para reproducir los tres modos desde la TUI, véase [Pruebas en vivo](aether-live-test.md).
- **Limpieza al cierre:** la copia de Ubuntu se borró. En Windows, el inventario encontró **cero procesos del laboratorio**; no se cerraron procesos personales. La eliminación de la carpeta dedicada `~/.tmp/aether-live-lab` fue rechazada antes de ejecutarse. La carpeta y su base sintética siguen allí; la limpieza de archivos de Windows queda pendiente.
