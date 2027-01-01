# Latencia de acciones del chat

Para contar un acierto no basta con recibir una respuesta. Hay que observar la herramienta, el
destino y el resultado. Una propuesta pendiente no es una ejecución. Un registro local de la
nube tampoco demuestra que el agente siga trabajando en este instante.

## Qué comprobar

- **Selector.** En un chat interactivo nuevo, «Créame un agente» sin tarea obtiene directamente
  la pregunta por la tarea. Si ya hay un selector vigente, «Muéstrame el selector de agente»
  conserva la misma propuesta y sus avisos. Ninguna de estas dos respuestas requiere elegir un
  modelo, llamar a un proveedor o aprobar la ejecución. No se reabre una propuesta vencida.
- **Delegación.** «Puedes enviar otro agente, encargado de probar el chat» debe abrir la vía de
  delegación, no ejecutar la tarea en el chat. «Envía al agente este mensaje» no pide otro agente.
  En el catálogo inicial reducido, `more_tools` sin argumentos recupera el resto de herramientas
  permitidas. No confiere permisos ni elimina confirmaciones.
- **Parada.** Para localizar un trabajo, `cloud_machine` con `action=files` y la carpeta muestra
  el registro de este PC, sin sondear la VM. Si hay varios candidatos, elegir por ID antes de
  confirmar `cancel`. `status` sí consulta la VM. `stop_agent` no cancela un trabajo remoto.
- **Fallo remoto.** El diagnóstico exacto de la CLI `authentication failed or timed out` puede ser
  un fallo o una espera agotada. El aviso incluye el identificador y, si consta, la salida. El
  aviso no abre otra ronda del modelo. No confirma que falten credenciales ni que haya otro intento.

## Mediciones reproducibles

Pruebas optativas en `src-tauri`. Requieren autorización para usar el equipo y, en las pruebas
conectadas, la sesión y cuota del proveedor. No ejecutar contra un proyecto del usuario. Ejecutar
cada caso por separado con `cargo test --locked --offline --lib <nombre> -- --ignored --nocapture`.
`--offline` solo se aplica a Cargo; **las CLI sí usan la red**.

Usar `AETHER_EVAL_BRIDGE_EXE` con la ruta absoluta al binario de prueba `aether-tui`,
`AETHER_OPERATION_PROBE_ENGINE` (`openai`, `agy`, `claude` u `opencode`) y un directorio nuevo por
ejecución en `AGENT_RADAR_ASSISTANT_DIR` (para OpenCode, `AGENT_RADAR_ASSISTANT_OPENCODE_DIR` y
`AETHER_OPERATION_PROBE_MODEL=proveedor/modelo`).

| Nombre | AETHER_OPERATION_LOCAL_CHECK | Evidencia exigida |
| --- | --- | --- |
| `selected_cli_corrects_local_read_without_asking` | `automatic-fixture-reads` | Dos lecturas reales de Git sobre datos desechables: fallo, corrección y valor aleatorio, sin aprobar nada. |
| `selected_cli_completes_an_approved_local_operation_through_chat` | `two-fixture-reads` | Dos comandos exactos, dos aprobaciones del banco de prueba, dos continuaciones, recibos y valor aleatorio. |
| `selected_cli_locates_and_proposes_the_right_vm_stop` | No aplica | CLI real con herramientas inertes: `files`, luego `cancel` del ID devuelto y referencia aleatoria correcta. No accede a la VM ni detiene nada. |

En la prueba supervisada, el tiempo de la segunda propuesta está incluido en la primera
continuación (`wake_ms`). No sumar dos veces. Las duraciones de la prueba completa incluyen
arranque, preparación y transporte, no la compilación ni el tiempo que tardaría una persona
en responder.

## Resultados locales del 1 de enero de 2027

Con un proveedor de prueba, el primer mensaje sin tarea tardó **4,0–4,6 ms** y volver a mostrar la
propuesta vigente, **1,8–2,9 ms** en dos ejecuciones. Se midió `say()`, no el repintado de la TUI.
En ambos casos el registro de consultas al modelo y el de envíos a la terminal quedaron vacíos.
Los tiempos son muestras, no límites garantizados.

Windows, pruebas Rust en modo debug. Comparación consecutiva sin compilar, cuatro CLI en paralelo
por ronda, con datos y directorios nuevos. Base `4938d530` y candidato del catálogo reducido.
Se alternó el orden: lectura base → candidato; operación supervisada candidato → base.
OpenCode usó `opencode-go/deepseek-v4.1-flash`; los otros tres usaron el modelo predeterminado del adaptador.

| CLI | Lectura automática, base → candidato (s) | Supervisada, base → candidato (s) | Propuesta de parada simulada, candidato (s) |
| --- | ---: | ---: | ---: |
| Codex | 14,31 → 15,63 | 24,53 → 25,77 | 8,66 |
| Antigravity | 13,34 → 12,70 | 20,48 → 20,23 | 8,95 |
| Claude | 7,57 → 7,56 | 10,79 → 10,16 | 4,07 |
| OpenCode | 11,82 → 11,97 | 23,84 → 22,77 | 11,29 |

Las dos primeras columnas son duraciones de pruebas completas. La última mide hasta la llamada
`cancel` (antes de contestar); los cuatro devolvieron después la referencia correcta. En una
iteración previa OpenCode eligió `status`; se hizo explícita la diferencia con `files`. La primera
ronda supervisada de la base no obtuvo propuestas; al repetirla sin cambiar la base sí las obtuvo.
No se usan esos fallos como tiempos de éxito.

Una pareja por caso no demuestra una mejora general de latencia. El cambio verificable está en
los pasos: la prueba de delegación muestra 17 herramientas iniciales en vez de las 54 disponibles
tras ampliar, la búsqueda local evita el viaje a la VM y el fallo de autenticación genera un aviso,
sin continuación automática. No se midió el arranque remoto ni se probó una cuenta dentro de una VM.

Tras añadir los dos atajos de chat y ajustar el reconocimiento de la VM, se repitieron los 12 casos
conectados. Los 12 devolvieron la evidencia exigida. En la operación supervisada los dos comandos
juntos tardaron entre 0,78 y 1,01 s; la mayor parte del tiempo transcurrió esperando propuestas y
continuaciones del modelo, no ejecutando Git.

| CLI | Lectura (s) | Supervisada (s) | Hasta proponer la parada simulada (s) |
| --- | ---: | ---: | ---: |
| Codex | 14,02 | 24,74 | 10,20 |
| Antigravity | 10,45 | 20,40 | 8,49 |
| Claude | 6,71 | 11,82 | 4,90 |
| OpenCode | 12,16 | 25,35 | 9,95 |
