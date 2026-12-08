# Cobertura de observación de agentes — evidencia y límites

**Estado: Fases 0–3 entregadas localmente; verificación con fuentes reales, fixtures sintéticos, prueba de mutación y Chrome headless.** Este documento separa evidencia real, contratos de código y pruebas con fixtures; no acredita cobertura universal, aceptación en vivo del observador ni acceso a buffers de terminales externas. «Completo» significaría cobertura verificada de la capacidad, no mera presencia de una fuente. **Parcial** incluye observación limitada o no verificada de extremo a extremo; **no disponible** significa que el adaptador no expone la capacidad indicada, no que el agente no la produzca. Nunca interpretar ausencia de datos como cero.

## Matriz por capacidad

| Capacidad | Claude Code | Codex | Gentle Shell / Pi | OpenCode | Antigravity |
|---|---|---|---|---|---|
| Detección / consumo | Parcial: hooks y transcripciones; el parser de transcripción solo extrae texto de asistente. | Parcial: sondeo de rollouts; inventario inicial desde EOF. | Parcial: JSONL, metadatos de tareas y observador en vivo; activación real en hijos no probada. | Parcial: GET de lista/contexto con cursor seguro, 128 sesiones y ocho contextos por ciclo; toma línea base sin reproducir historia. | Parcial: sondea transcripts bajo `brain`; existentes desde EOF. |
| Fuente omitida / acciones | Parcial: hooks instalados emiten ahora resumen de argumentos/respuesta/fallo; JSONL del Hilo sigue solo texto de asistente para no duplicar herramientas. Backend JSONL completo filtrado verificado en padres e hijo; puente AETHER entregado (0b8e1c6). | Parcial: llamadas/resultados ahora emiten eventos correlacionados; texto de herramienta resumido a 4000 caracteres, no es todo el historial. Backend JSONL filtrado disponible; puente AETHER entregado (0b8e1c6). | Parcial: Hilo resume herramientas; Historial pagina registros filtrados. Error JSON reparado con prueba real; límite 16 MiB. | Parcial: herramientas y resultados/estado ya emitidos como resumen; sistema y razonamiento no emitidos por Hilo; backend de mensajes retenidos GET verificado, puente AETHER entregado (0b8e1c6). | Parcial: solicita herramientas y ahora emite GENERIC DONE como observación y ERROR con cuerpo; no inventa correlación ni éxito de una herramienta. RUNNING no es streaming. |
| Hijos, jerarquía y acciones | Parcial: 35 transcripciones bajo `subagents`, cinco contienen llamadas/resultados; tailer asigna actor; lector retenido conserva bloques filtrados y separa sessionId/actorId; un hijo real leído a EOF. | No disponible en la muestra: ninguno de siete rollouts presenta origen estructurado de subagente; no equivale a ausencia en Codex. | Parcial: 200 enlaces de tareas reales; ninguno tiene padre que sea otro hijo retenido. Anidación real no probada. | Parcial: parentID válido adjuntado a eventos hijos; ocho padres presentes en la fuente real. Entrega jerárquica probada con fixtures, no con un turno nuevo real. | Parcial: fuente contiene 12 resultados de creación y 66 mensajes `sender=`; parser enlaza y sigue transcripciones hijas, pero no todos sus resultados. |
| Rutas de archivos tocados | Parcial: `Edit`/`Write` traen `file_path` en muestras reales; `MultiEdit` y `NotebookEdit` no probados en estas muestras. | Parcial: llamadas y primera ruta solicitada ya emitidas; lector retenido conserva argumentos/resultados filtrados. Una orden no demuestra una escritura exitosa. | Parcial: argumentos y resultados retenidos contienen rutas; filtros y límites aplican. | Parcial: input.path presente en el resumen de solicitud; API ofrece diff pero no se ingiere aún. No prueba escritura; integración común de archivos pendiente. | Parcial: `Path`/`AbsolutePath` y estadísticas de cambios ya se extraen de solicitudes; no demuestran éxito. |
| Razonamiento | Parcial: no se ha verificado su cobertura. | No disponible en Hilo: descartado explícitamente. | Parcial: bloques retenidos recuperables por Historial; no inferir razonamiento oculto. | No disponible en Hilo: descartado. | No disponible en Hilo: descartado. |
| Resultados de herramienta | Parcial: tool_response/error de hooks ya capturados hasta 4000 caracteres; validado con fixtures y seguridad independiente, no con entrega nueva real. Backend JSONL histórico probado; conexión AETHER entregada (0b8e1c6). | Parcial: resultados string/text/input_text emitidos con call_id; imágenes omitidas y estado de salida desconocido. Emisión probada con fixtures, no con un turno real nuevo. | Parcial: Historial los pagina, con redacción y límites; Hilo solo resume estado/duración. | Parcial: partes tool correlacionadas por ID, completed/error distintos de pending. Parser real: 81/81 herramientas/resultados retenidos, cero duplicados; resumen de 4000 caracteres. | Parcial: parser real recuperó 563 DONE/18 ERROR en tres fuentes retenidas, sin cambiar bytes; no se vinculan a herramientas ni se infieren escrituras. UI probada con fixtures y Chrome, no turno nuevo. |
| Fin de turno / proceso | Parcial: hooks instalados; entrega en vivo y salida real del proceso no comprobadas aquí. | Parcial: `task_complete` ya termina turno; también existe `turn_aborted`, pero ninguno demuestra salida del proceso. | Parcial: no equiparar fin de turno con salida de proceso. | Parcial: `idle` produce fin de turno; salida del proceso no inferida. | Parcial: respuesta sin herramientas ya emite `TurnEnd`; no demuestra salida del proceso. |
| Terminal y control | Parcial: logs de agente no equivalen a captura de terminal externa; CLI ofrece `--print`. | Parcial: logs no equivalen a terminal externa; CLI ofrece `exec`. | Parcial: observador y JSONL no equivalen a terminal externa; control de worker externo no verificado. | Parcial: contexto no es terminal; CLI ofrece `run`. | Parcial: transcript no es terminal externa; CLI ofrece `--print`. |

## Cobertura en vivo por arnés (fuente de verdad en el código)

La tabla de código `CAPABILITIES` en `src-tauri/src/adapters/capabilities.rs` es la fuente de verdad: AETHER (sección «Cobertura» del World), el monitor (aviso de sesión detenida) y el detalle de sesión de la TUI se generan de ella, y una prueba falla si esta tabla y el código discrepan en cualquier columna. Describe lo que el código observa hoy, no lo que el agente pueda hacer.

| Arnés | Permiso en vivo | Fin de turno | Cuota | Linaje de subagentes |
|---|---|---|---|---|
| claude | hook | sí | oauth | sí |
| codex | sin señal | sí | app_server | sí |
| opencode | sin señal | sí | sin datos | sí |
| agy | sin señal | sí | sin datos | sí |
| gentle-shell | hook | sí | cuota del proveedor subyacente | sí |

«Sin señal» significa que una aprobación pendiente no llega a Aether en vivo; una sesión detenida de esos arnés no descarta una aprobación pendiente. OpenCode no tiene cuota de proveedor (solo gasto local). El sondeo de la cuota de Antigravity (`agy usage`) sigue apagado mientras `agy_usage::ENABLED` sea falso, porque agy puede abrir una ventana de terminal propia. La tabla dice «sin datos» para agy porque su lectura es opcional: solo existe si el usuario instala el hook de la línea de estado (`aether agy-quota install`, `docs/agy-quota-recommendation.md`) y hay una sesión de agy abierta; entonces el panel la muestra con su antigüedad. Una sesión de Gentle Shell usa la cuota del proveedor al que `agent_for_provider` la asigna; sin proveedor atribuible dice «sin datos». La señal de permiso de Gentle Shell cubre los avisos que Pi lanza por la interfaz de extensiones (`ui_prompt_start`/`ui_prompt_end`, enviados por `scripts/aether-observer.ts`); no cubre aprobaciones que un arnés pida por otras vías.


**Detector de espera por PTY (`src-tauri/src/pty_wait.rs`, sin cablear).** Para codex, opencode y agy alojados en el host de terminal de Aether existe un detector acotado: solo mira las últimas 8 líneas no vacías de la pantalla, exige una frase de aprobación (`(y/n)`, `Allow once/always`, `Permission required`, `Do you want…?`, `Would you like…?`, o un menú numérico con marcador `›`/`❯` y opciones sí/no), ninguna entrada propia del agente debajo (una pregunta del chat sobre su caja de texto no cuenta), pantalla sin cambios y ningún evento del agente durante al menos el umbral (20 s por defecto; variable de entorno `AETHER_PTY_WAIT_IDLE_SECS`, limitada a 5–300 s). Sus eventos llevan `confidence: "inferred_pty"` (los de hook nativo de Claude y de Gentle Shell, `"native"`) y la alerta de bloqueo lo dice: «inferido por la terminal». Mientras ningún proceso lo evalúe, la columna «Permiso en vivo» de arriba sigue siendo «sin señal» para esos tres arnés; solo se aplicaría a sesiones alojadas por el host de terminal, nunca a terminales externas.
El host de terminal de Aether controla únicamente sus terminales alojadas y aplica guardia de dueño; el mapa aportado indica scrollback de 1 MiB, terminales vivas sin tope de cantidad y 16 salidas, cola limitada a 400 líneas (100 para asistente). Una terminal externa no entrega automáticamente su buffer ni un canal de entrada a Aether: logs propios del agente, una integración explícita del dueño o ejecutar bajo el host son alternativas, no captura universal ni autorización para controlar procesos ajenos. Su comportamiento real de extremo a extremo no se probó en esta unidad.

## Cuota y confianza (T8)

AETHER recibe en su contexto una sección `Quota` acotada a 1.200 caracteres y ocho ventanas por agente. Solo describe lo que cada proveedor informó: fuente (`Claude Code status line`, `Codex app-server`, `Antigravity status line`), etiqueta y duración de la ventana, porcentaje usado, reinicio, antigüedad de la lectura y confianza («informe del proveedor»). Si un agente o una ventana esperada no aparece, dice «sin datos», nunca 0 %. OpenCode no expone cuota de proveedor: sus cifras locales son gasto/uso, no cuota. El panel muestra la misma fuente y confianza, y el estado de Claude explica si espera la línea de estado o si está conectado sin límites informados. No se consultan credenciales ni se llama a un modelo para obtener estos datos.

## Fase 3: escena, memoria y cancelación (T7–T10)

Estas unidades cambian la interfaz de AETHER, no la observación de los agentes. Se verificaron con pruebas deterministas y Chrome headless sobre datos sintéticos; no constituyen una aceptación visual del binario empaquetado ni prueban la interrupción de un proceso AGY real.

- **Escena y copy (T7, b6a2ef5).** Dos agentes del mismo proyecto recibían la misma etiqueta; ahora cada cuerpo muestra agente, referencia corta de sesión y proyecto (prefijo «Pi» cuando la fuente es Gentle Shell). Los sprites y las palabras de estado ya distinguían; no se cambió el arte. «Parar todo» quedó visible en los dos anchos probados (1262 y 782 px) sin tocar su CSS. El aviso de parada y el tooltip de navegación dejaron de prometer más de lo que Aether sabe.
- **Cuota (T8, 2a3a1e4).** AETHER recibe solo informes de los proveedores con fuente, ventana, antigüedad y confianza; una ventana o agente ausente es «sin datos», nunca 0 %. OpenCode no aporta cuota de proveedor. Detalle en la sección anterior.
- **Memoria (T9, d3658f9).** El cajón de ajustes muestra hasta cinco proyectos recordados con su resumen rodante y permite olvidar uno solo; otra acción olvida la conversación de AETHER. El borrado es una sentencia parametrizada sobre `project_memory`; no toca `session_records`, `aether_turns` ni el registro de auditoría, y no añade retención. Un verificador independiente comprobó la tabla única, la ausencia de cascada y que claves hostiles no eliminan nada. El cajón no se pulsó en la app desplegada.
- **Cancelación y confirmaciones (T10, 8de96d6).** La pregunta pendiente vive en una barra fija sobre el compositor durante todo el turno (incluido `hablando` y la respuesta final); «Cancelar» pide `aether_cancel`, que consume el pendiente una sola vez por la vía de rechazo existente y devuelve «Cancelé lo pendiente.», «Cancelé el turno.» o «No había nada en curso.». No apaga la autonomía ni escribe auditoría de aprobación; no hay botón de aprobar y la frase escrita por el usuario sigue siendo obligatoria. Un verificador independiente reprodujo primero un fallo real (la tarjeta se ocultaba en `hablando`) y confirmó después la corrección. La intermediación real de un proceso AGY durante la cancelación no se probó.

## Archivo de evidencia de línea base (Fase 0, anterior a las correcciones)

Este apartado conserva el diagnóstico inicial; no describe el estado actual del código. Las comprobaciones y correcciones posteriores están registradas por unidad más abajo. En particular, el JSON Pi ya se reparó y los lectores retenidos ya se contrastaron con fuentes reales.

- **Propia, ayuda CLI:** `opencode --help; opencode api --help`: `api` acepta operación OpenAPI o método y ruta, con `--param`; la ayuda no enumera todas las rutas. `claude --help; codex --help; agy --help`: existen respectivamente `--print`, `exec` y `--print`. No se invocó ningún modelo. La ayuda de Gentle Shell no se comprobó.
- **Código/documentación:** `src-tauri/src/opencode_watcher.rs` solo permite GET `/api/session` y `/api/session/{id}/context`; no es una lista exhaustiva de rutas del servidor. `docs/opencode-activity.md` documenta respuesta de lista con cursor, pero el sondeador no pagina: 32 sesiones, 8 contextos/ciclo, 128 identidades y 2 MiB por respuesta. SSE, rutas adicionales, almacenamiento y semántica de paginación del servidor: **no comprobados**.
- **Evidencia real aportada por el padre, no reproducida en esta unidad:** Claude: 11 eventos HTTP configurados; dos muestras principales de 501 registros/56 tool_use/41 tool_result y 2245/409/295. Codex: 7 rollouts; uno con 115 registros, de los cuales 11 `custom_tool_call`, 11 `custom_tool_call_output`, 7 `reasoning`, 3 `task_started` y 3 `task_complete` como tipos de payload; no sumar estos tipos a los tipos de registro. Antigravity: 56 transcripts; muestra de 34 registros: 11 USER_INPUT, 17 PLANNER_RESPONSE, 6 GENERIC; seis GENERIC con marcas Created At/Completed At y seis peticiones `search_web`. Estas marcas no bastan por sí solas para afirmar resultado de herramienta.
- **Pi aportado:** 176 archivos hijos; mayor principal 26.669.802 bytes, 1508 registros, 510 llamadas, 510 resultados, 350 bloques de pensamiento, 55 textos largos; 1 de 36 principales excede 16 MiB. El contrato de `docs/gentle-transcripts.md` rechaza fuentes >16 MiB, pero aquí no se ejecutó el API para observar ese rechazo. No se compararon las páginas de 3–5 hijos, anidados ni la principal. El caso `01a1a442-5795-7711-9732-cb2337e30e60` / `07b81a47` conserva solo la observación anterior aportada: 181 registros, 77 llamadas, 77 resultados, 47 bloques y 24 textos largos; una línea JSON inválida, columna 34330. No es RED reproducido por esta unidad y la causa sigue sin confirmar.
- **Pi contrato:** páginas de hasta 16.384 caracteres, rechazo documentado de fuente >16 MiB, líneas incompletas omitidas con aviso y filtro de secretos de mejor esfuerzo; imágenes y firmas opacas se excluyen. El Hilo recorta texto a 4000 caracteres y detalles de herramienta a 160 según mapa aportado.
- **Pi workers, inspección estática del paquete instalado 4.5.1:** la lista explícita de extensiones no desactiva por sí sola el descubrimiento normal. El runner crea un proceso Pi en modo RPC (`gentle-pi/lib/agents-runner.ts:319-329,609-615`); `gentle-pi/extensions/gentle-agents.ts:170-190,1924` transmite la inyección del launcher o rutas curadas y `gentle-pi/lib/child-package-injection.ts:56-61` solo añade `--no-extensions` cuando el indicador es verdadero. En el camino ordinario sin ese indicador, Pi descubre las extensiones habilitadas de `<agentDir>/extensions` además de las explícitas: `pi-coding-agent/dist/core/package-manager.js:1997-2018,2055-2070` y `pi-coding-agent/dist/core/resource-loader.js:369-370,388-410`. El launcher fija `PI_CODING_AGENT_DIR` al directorio seleccionado (`gentle-pi/lib/gentle-shell-launcher.ts:1083-1089`), pero no se inspeccionó qué configuración o entorno efectivo tenía una sesión real.
- **Excepción takeover:** `gentle-pi/lib/gentle-shell-launcher.ts:1015-1035,1046-1078` establece `noExtensions: true` y propaga una lista explícita que incluye entradas sueltas que el launcher encontró; en ese caso solo se cargan las extensiones explícitas. Por tanto, el observador puede cargarse si su archivo está incluido y habilitado, pero no se garantiza por la mera ubicación. Pi pasa estas opciones al cargador al crear servicios y sesión (`pi-coding-agent/dist/main.js:602-636,678-689`). Esto demuestra caminos de código, no activación real del observador, transmisión al colector ni cobertura de todos los modos; sigue pendiente la prueba humana de `/reload` y subagente.
- **Antigravity límites documentados:** hasta 150 archivos seguidos, 4096 entradas por raíz, línea de 1 MiB y 100 solicitudes por registro. `GENERIC` no se emite como resultado. `docs/agy-activity.md` contiene una afirmación histórica más fuerte de que agy nunca registra resultados: no extrapolarla a todos los transcripts sin investigación.
- **Codex límites documentados:** ignora `.jsonl.zst`, no reproduce historia inicial, aplica límites de exploración y tamaño y no detecta todas las sustituciones de archivo. `task_complete` ya se emite: la hipótesis previa de ausencia de fin de turno era incorrecta.

## Pendiente y pasos manuales

La comparación real de Pi por páginas ya terminó (tabla al final). La activación efectiva del observador en hijos y el anidamiento no encontrado siguen sin prueba real; no se lanzaron modelos para completar la investigación. Para comprobar activación en una sesión existente, el usuario puede ejecutar `/reload`, lanzar un subagente normal y observar si Aether recibe sus actualizaciones en vivo con el ID de hijo; registrar solo resultado agregado, sin texto de conversación. Esto no lo verifica esta unidad ni demuestra cobertura universal. Para archivos, observar estado/diff de git podría aportar evidencia común sin instalar hooks, pero con agentes concurrentes la atribución temporal es ambigua.

Referencias: `docs/codex-activity.md`, `docs/opencode-activity.md`, `docs/agy-activity.md`, `docs/gentle-shell-lineage.md`, `docs/gentle-transcripts.md`. Las pruebas citadas en esos documentos usan fixtures sintéticos salvo que indiquen expresamente lo contrario.

## Evidencia real adicional (2026-11-04)

No se guardaron conversaciones, cuerpos de herramientas ni credenciales. Se inspeccionaron fuentes completas en memoria y se imprimieron agregados.

| Fuente | Resultado real observado | Consecuencia |
|---|---|---|
| Claude, `projects/**/subagents/*.jsonl` | 35 archivos hijos; cinco muestras: llamadas/resultados 56/53, 178/172, 17/17, 59/42, 137/125 | Los hijos sí tienen herramientas/resultados persistidos; el parser histórico de Aether los omite. Las diferencias no prueban pérdida: pueden ser llamadas pendientes. |
| Codex, siete rollouts completos | 39 `custom_tool_call` y 39 `custom_tool_call_output`; `input` es string; `output` es array de bloques `type,text,image_url,detail`; ningún origen estructurado de hijo en la muestra | Se puede emitir actividad/resultados sin emitir los registros `reasoning`. No se debe asumir que el input libre es JSON ni que ejecutar una orden equivale a modificar un archivo. |
| Antigravity, 56 transcripts | `USER_INPUT:DONE`127; `PLANNER_RESPONSE:DONE`1093; `GENERIC:DONE`1043; `GENERIC:ERROR`29; `GENERIC:RUNNING`40; `SYSTEM_MESSAGE:DONE`66; `ERROR_MESSAGE:DONE`4; `CHECKPOINT:DONE`4 | La afirmación «no registra resultados» era demasiado fuerte. Hay 1112 registros con inicio y 1072 con finalización; 823 GENERIC siguen a una respuesta con una sola herramienta. La adyacencia sola no garantiza correlación cuando hay concurrencia. |
| Antigravity, linaje | 12 resultados «Created the following subagent», 66 mensajes de sistema `sender=` | Son dos fuentes de enlace ya contempladas por el parser. No todo mensaje de sistema es un hijo nuevo. |
| Pi, metadatos de tareas | 200 enlaces con `sessionPath` y `parentSessionId` resolubles; cero cuyo padre sea otro hijo retenido | No se encontró una muestra real anidada. Cero en esta búsqueda no significa que la función no exista. |
| OpenCode GET `/api/session` | 47 sesiones, ocho con padre; respuesta `{data,cursor}` | El límite local de 32 excluye sesiones reales. El cursor puede ser un objeto; no es `next`. |
| OpenCode, ocho contextos | 230 partes `tool`: 228 `completed`, dos `error`; 123 partes `reasoning`, 14 `text` | Las herramientas sí tienen estado, input y resultados en la fuente. Se puede conservar el estado sin publicar razonamiento. |
| OpenCode, SQLite solo lectura | `session_v2`:47; `session_message`:2776; `session_part`:0. Tablas antiguas: `session`:19, `message`:1491, `part`:6677, incluidas 1668 partes herramienta y 229 patch | Leer solo el esquema antiguo perdería sesiones actuales. Preferir API negociada a acoplar el adaptador al formato de base de datos. No se leyeron filas de credenciales ni cuentas. |

### OpenCode: rutas y alternativa en tiempo real

`opencode api GET /openapi.json` devolvió OpenAPI válido (350882 bytes). `/api/openapi.json` falló (exit1); `/doc` fue HTML, no el esquema. No se llamaron rutas de credenciales ni operaciones de escritura.

La lista de sesiones declara `limit` (por defecto 50), `order`, `search`, `parentID`, `archived`, `directory`, `project`, `subpath`, `cursor`. Superar 32 exige quitar el truncado local y rotar/paginar el inventario, conservando límites y exponiendo saturación. Paginar listas no resuelve por sí solo el límite de contextos ni garantiza una instantánea coherente durante cambios.

`GET /api/event` declara `text/event-stream` (SSE: conexión por la que el servidor envía eventos) y filtro `types`. Incluye `session.tool.called/progress/success/failed`, `session.execution.*`, texto incremental, creación de sesiones, filesystem y shell. **Verificado en el esquema real; conexión y reconexión SSE no probadas.** Sería más inmediato que sondear, pero requiere reconciliación por GET tras una desconexión; no se debe prometer ausencia de pérdidas.

Inventario GET anunciado por este servidor (listar no autoriza invocar; algunas rutas de conexión pueden tener efectos, y las de credenciales quedan excluidas):

```text
/api/info
/auth/connect/{code}
/api/location
/api/agent
/api/agent/{agentID}
/api/plugin
/api/plugin/gui
/api/session
/api/experimental/session/stats
/api/experimental/session/{sessionID}/export
/api/session/active
/api/session/{sessionID}
/api/session/{sessionID}/context
/api/session/{sessionID}/diff
/api/session/{sessionID}/inbox
/api/experimental/session/{sessionID}/instructions/entries
/api/experimental/session/{sessionID}/log
/api/session/{sessionID}/message/{messageID}
/api/session/{sessionID}/form
/api/session/{sessionID}/form/{formID}
/api/session/{sessionID}/message
/api/model
/api/model/default
/api/experimental/voice/models
/api/provider
/api/provider/{providerID}
/api/integration
/api/integration/{integrationID}
/api/integration/{integrationID}/connect/oauth/{attemptID}
/api/integration/{integrationID}/connect/command/{attemptID}
/api/mcp
/api/mcp/resource
/api/experimental/client-mcp
/api/credential
/api/project
/api/form
/api/permission/request
/api/permission/saved
/api/session/{sessionID}/permission
/api/session/{sessionID}/permission/{requestID}
/api/fs/read/*
/api/fs/list
/api/fs/find
/api/command
/api/skill
/api/event
/api/pty
/api/pty/{ptyID}
/api/pty/{ptyID}/connect
/api/experimental/session/{sessionID}/terminal/read
/api/experimental/session/{sessionID}/terminal
/api/experimental/persistent-pty/{ptyID}
/api/experimental/persistent-pty/{ptyID}/snapshot
/api/experimental/persistent-pty/{ptyID}/connect
/api/experimental/media/{hash}
/api/experimental/schedule
/api/experimental/schedule/{scheduleID}
/api/experimental/artifacts/providers
/api/experimental/artifacts
/api/experimental/artifacts/{artifactID}
/api/experimental/artifacts/{artifactID}/view/*
/api/shell
/api/shell/{id}
/api/shell/{id}/output
/api/reference
/api/worktree
/api/vcs
/api/vcs/base
/api/vcs/status
/api/vcs/branch
/api/vcs/diff
/api/debug/location
/api/experimental/migration/v1
/api/websearch/provider
/api/experimental/usage/limits
/api/config
/api/config/shell
```

**Terminal externa no significa necesariamente «sin fuente».** Aether no posee su ConPTY ni puede inyectarle entrada bajo I1, pero OpenCode anuncia GET `shell/{id}/output` (output, cursor, size, truncated) y lectura/snapshot de terminal persistente. Es una alternativa legítima de lectura del buffer que OpenCode retenga, no control de la terminal y no prueba de que haya un buffer disponible para cualquier sesión. Esas rutas se comprobaron en el esquema, no con una terminal activa.

### Control sin interfaz: solo ayuda, no implementado

| CLI | Opciones comprobadas con `--help` | Limitación |
|---|---|---|
| Claude | `-p`, `--input-format stream-json`, `--output-format stream-json`, `--include-partial-messages`, `--forward-subagent-text`, `--resume`, `--max-budget-usd` | Requiere una ejecución autorizada e integración explícita; no significa controlar una sesión interactiva ajena. |
| Codex | `exec`, `exec --json`, `exec resume`, entrada por stdin, `--sandbox read-only`; existen `app-server` y `queue` | No se probaron protocolos ni se dirigió una sesión; nunca usar bypass de permisos como integración. |
| OpenCode | `run --format json`, `--session`, `--continue`, `--agent`; `api` y `serve` | `run` lanza trabajo/modelo: solo documentado; la observación permanece GET/pasiva. |
| Antigravity | `--print`, `--input-format stream-json`, `--output-format stream-json`, `--conversation`, `--print-timeout`, `--sandbox` | No se ejecutaron prompts ni se cambió modo/configuración. |
| Gentle Shell / Pi | Launcher `--help`: reenvía argumentos a Pi; ayuda del Pi instalado: modos de impresión/RPC según listado | Carga de extensiones condicionada por el launcher; modo RPC no es autorización para despachar agentes. |

Las ayudas devolvieron exit0. La de Gentle Shell se invocó con Node y su `bin/gentle-shell.mjs` instalado porque el ejecutable no está en PATH de Bash. No se ejecutaron install/setup/update ni comandos de modelos.

### Reproducir inventario sin revelar contenido

Desde la raíz del repositorio, Node 24; el comando solo imprime cantidades y tipos, no cuerpos, rutas personales ni IDs:

```bash
node <<'JS'
const fs = require('fs'), p = require('path'), H = require('os').homedir();
for (const [name, relative, suffix] of [
  ['Claude', '.claude/projects', '.jsonl'],
  ['Codex', '.codex/sessions', '.jsonl'],
  ['Pi main', '.gentle-shell/agent/sessions', '.jsonl'],
  ['Pi children', '.gentle-shell/agent/gentle-agents/sessions', '.jsonl'],
  ['Antigravity', '.gemini/antigravity-cli/brain', 'transcript.jsonl']
]) {
  const root = p.join(H, relative);
  if (!fs.existsSync(root)) { console.log(name, 'no disponible'); continue; }
  const files = fs.readdirSync(root, { recursive: true, withFileTypes: true })
    .filter(e => e.isFile() && e.name.endsWith(suffix))
    .map(e => p.join(e.parentPath, e.name));
  const records = {}, payloads = {}, blocks = {};
  let bytes = 0, invalid = 0;
  const add = (out, key) => { if (typeof key === 'string') out[key] = (out[key] || 0) + 1; };
  for (const file of files) {
    const text = fs.readFileSync(file, 'utf8'); bytes += Buffer.byteLength(text);
    for (const line of text.split('\n')) {
      if (!line.trim()) continue;
      let r; try { r = JSON.parse(line); } catch { invalid++; continue; }
      add(records, r.type); add(payloads, r.payload?.type);
      const c = r.message?.content || r.payload?.content;
      if (Array.isArray(c)) for (const b of c) add(blocks, b.type);
    }
  }
  console.log(JSON.stringify({ name, files: files.length, bytes, invalid, records, payloads, blocks }));
}
JS
```

Los conteos cambian si las sesiones continúan escribiendo. Para reproducir el esquema de OpenCode sin imprimir sesiones:

```bash
MSYS_NO_PATHCONV=1 opencode api GET /openapi.json | node -e '
let s="";process.stdin.on("data",x=>s+=x);process.stdin.on("end",()=>{
const j=JSON.parse(s);for(const [path,verbs] of Object.entries(j.paths))
if(verbs.get) console.log(path,verbs.get.operationId);
});'
```

Esto enumera el contrato, no lo ejecuta. Para SQLite, abrir `~/.local/share/opencode/opencode.db` con `new DatabaseSync(path,{readOnly:true})`; consultar únicamente `count(*)`, `PRAGMA table_info` y tipos de registros de tablas de sesión/mensajes, nunca tablas de cuentas o credenciales.

### Pi: comparación real mediante `TranscriptStore::read`

Se compiló una sonda temporal contra la biblioteca de la aplicación previa al arreglo (`rustc`, `-L dependency=src-tauri/target/debug/deps`, `--extern agent_radar_lib=.../libagent_radar_lib.rlib`); leyó todas las páginas de 16384 caracteres, las unió y parseó cada línea. No copió ninguna conversación a disco ni imprimió cuerpos. Duración 8m49s en debug: la implementación reconstruye todo el transcript en cada página. El exit0 del inventario no significa JSON correcto; las líneas inválidas son RED observado.

| Muestra | Bytes fuente | Páginas | Llamadas/resultados/pensamiento/textos largos en fuente | Líneas JSON inválidas en Historial |
|---|---:|---:|---|---:|
| Sesión reportada, 181 registros | 2306484 | 132 | 77/77/47/24 | 1 (línea72, columna34330) |
| Hija adicional 1, 108 registros | 624000 | 26 | 48/48/40/12 | 2 |
| Hija adicional 2, 86 registros | 453767 | 21 | 45/45/27/12 | 2 |
| Hija adicional 3, 125 registros | 798585 | 41 | 50/50/27/12 | 3 |
| Hija adicional 4, 97 registros | 391772 | 15 | 47/47/34/12 | 0 |
| Hija adicional 5, 112 registros | 649292 | 32 | 41/41/31/11 | 3 |
| Principal grande, 1508 registros | 26669802 | 0 | 510/510/350/55 | No disponible: `session exceeds read limit` |

Las fuentes no tenían JSON inválido. En la sesión reportada, el registro señalado por el usuario cae en la línea inválida. En las hijas, un resultado sensible puede sustituirse por un marcador y por tanto no conservar `role:toolResult`; esa reducción del conteo no prueba pérdida accidental. Las líneas que no parsean sí son un fallo independiente y demostrado. No se encontró anidamiento real entre los 200 enlaces de tareas retenidos; no se afirma cobertura de sub-subagentes ni de sesiones >16 MiB.

### Fase 1: candidato de arreglo, todavía no entregado

Un fixture sintético con resultado de `edit`, `details.diff/patch` grandes y fragmentos JSON con credenciales entre comillas reprodujo el fallo (exit101, columna38547). El candidato filtra valores antes de serializar y conserva enmascarado por claves sensibles: test nuevo GREEN1 y tests de Historial7pasados por el writer. La causa sintética queda confirmada: volver a filtrar JSON serializado altera escapes.

La primera verificación independiente no pudo compilar su entorno aislado (metadatos checksum ausentes; cero tests). Tras autorización humana explícita, reconstruyó metadatos verificables desde su caché y ejecutó la mutación: volver a redactar JSON serializado dio **dos tests RED**, restaurar el candidato dio **dos GREEN**. Detectó una regresión en `password: [texto]`; el candidato se corrigió para enmascarar hojas de texto en contenedores conservando forma y escalares. Revisión independiente acotada final: **siete tests y typecheck pasaron**; suite focal del writer: **ocho tests pasaron**. La suite completa inicial tuvo 441 pasados, dos ignorados y un fallo de entorno (un test exige temporales bajo AppData; el runner los había movido al repositorio). No se cambió ese test ni la seguridad; se ajustó el runner a un home sintético con AppData. La suite completa final pasó con home sintético: **442 unitarios Rust +15 de integración**, dos ignorados; UI **301 pasados/12 omitidos**. Release compilado. Comparación real posterior con la biblioteca optimizada: **267 páginas de las mismas seis sesiones, cero líneas inválidas**, 308/308 llamadas y resultados (incluidos marcadores explícitos de ocultación), 206/206 bloques de razonamiento y 83/83 textos largos contabilizados; bytes fuente sin cambios. Los seis registros de cabecera no se publican, por diseño. La principal de 26,7 MB sigue rechazada con `session exceeds read limit`: no se amplió ese contrato. Commit, revisión nativa y despliegue se registran en el tracker; los conteos de la tabla anterior son la línea base previa al arreglo.

### Fase 2 — unidad Codex

El adaptador ya acepta llamadas y resultados, incluidos los bloques `input_text` reales (95 en 39 salidas), y `turn_aborted`. La primera versión del fixture usaba solo `text`: pasó con el candidato, pero no cubría el tipo real. Un nuevo test `input_text` produjo RED antes de corregir el filtro. Los límites de 4000 caracteres, captura por evento, fuente intacta y no ejecutar rutas se fijan con fixtures y verificación independiente. El registro de despliegue/commit y el resultado final de pruebas está en el tracker. Razonamiento, costos no reportados, jerarquía no presente y fin de proceso no se inventan; la cobertura sigue siendo parcial.

### Fase 2 — unidad OpenCode

La lista ya no descarta las sesiones posteriores a 32: sigue `cursor.next` por URI GET con validación estricta y mantiene los topes de 128 sesiones/ocho contextos. Fuente real: dos páginas de 2 y 45 sin solapamiento; `--param` sobre la ruta GET no aplicaba el cursor en esta instalación. No se usa ese mecanismo fallido.

El parser enlaza padres explícitos y emite herramientas pendientes/terminadas con entrada resumida y resultado textual, sin razonamiento ni imágenes. Biblioteca de producción contrastada con tres contextos retenidos: 81 inicios y 81 resultados (80 completed, uno error), cero duplicados al releer. Verificación independiente: 22 tests y typecheck; suite completa Rust471pasados/dosignorados; UI301pasados/12omitidos tras fijar el reloj del test de duplicados, sin cambiar producción.

**Límites reales:** no se probó un turno nuevo en vivo ni WebView2 para esta unidad. El input resumido recoge path/command/content/oldString/newString; otros parámetros y la historia fuera del contexto no están entregados por este Hilo. Captura paginada acotada no equivale a SSE ni a lectura histórica completa; la integración común de fuentes completas/cobertura sigue pendiente en T6. La consulta de diff disponible tampoco se incorpora ni se atribuyen archivos por tiempo.

### Fase 2 — unidad Claude

Los hooks existentes aportan ahora argumentos, respuesta y cuerpo de error, acotados a 4000 caracteres Unicode, además de notebook_path/file_path cuando están presentes. No se instaló ni modificó configuración, ni se duplicaron herramientas desde el tailer JSONL. Los campos benignos `data/model/provider/headers` no se confunden con bloques opacos conocidos.

Pruebas sintéticas del adaptador: 23 pasadas; seguridad independiente: 25 y typecheck. Suite final Rust480pasados/dosignorados, UI301pasados/12omitidos y release compilado. La entrega de un turno nuevo real de Claude sigue sin probarse. Tampoco se afirma historia completa: el Hilo sigue siendo resumen y el acceso retenido común es T6.

### Fase 2 — unidad Antigravity

GENERIC DONE se entrega como `observation`, no como respuesta del asistente ni ToolEnd; GENERIC ERROR conserva el tipo de error con cuerpo y procedencia. La interfaz muestra «Observación de paso (sin correlación de herramienta)» y texto literal. No fabrica call_id, nombre de herramienta, tokens, cambio de archivos o fin de turno/proceso. RUNNING y estados desconocidos esperan un final y no se interpretan como éxito.

Parser de producción en tres archivos reales retenidos: 563 DONE, 18 ERROR y 19 RUNNING; se obtuvieron las 563 observaciones/18 errores y no cambiaron los archivos. No se copiaron conversaciones ni se lanzó un modelo. Pruebas sintéticas de repositorio: Rust484pasados/doscanariosignorados, UI301pasados/12omitidos, release compilado; independientes16Rust+1UI/typecheck y Chrome funcional pasaron. Dos probes de seguridad retenidos pasaron aparte después de la suite. No se afirma un turno real nuevo ni cobertura histórica completa; T6 sigue pendiente.

### Fase 2 — T6, parte 1: historial retenido de OpenCode

Nuevo backend de solo lectura `opencode_transcript` (detalle en `docs/opencode-transcripts.md`). A diferencia del Hilo, que resume a 4000 caracteres desde `/context`, lee los mensajes **completos** que OpenCode retiene en `/api/session/{id}/message`, del más antiguo al más reciente, en páginas JSONL de hasta 16.384 caracteres con cursor ligado a fuente, sesión y prefijo. Solo rutas GET fijas con IDs/cursores validados; sin POST, modelos ni base de datos. Filtro de secretos de mejor esfuerzo sobre valores ya parseados; las salidas de herramientas con argumentos sensibles se ocultan.

**Verificado con datos reales (solo conteos):** tres sesiones retenidas leídas hasta el final, 85/13/60 registros, cero líneas JSON inválidas y cero IDs duplicados; un conteo independiente por GET directo dio exactamente 85/13/60. Esa sonda reveló un defecto que los fixtures no veían: OpenCode termina con una página vacía tras un cursor `next`, y el lector llamaba «vacía» a una historia de 85 mensajes. Corregido con test RED→GREEN.

**Verificado solo con fixtures:** paginación Unicode con escapes, rechazo de selectores/cursores sin ejecutar GET, filtro de secretos, distinción vacía/no disponible/limitada, comillas del URI en Windows. Verificación independiente: 5/5 en un arnés propio, retenido como test.

**No probado / pendiente:** más de las tres sesiones muestreadas, historias de más de 8192 mensajes, sesiones que cambian durante la lectura y turnos nuevos en vivo. **AETHER todavía no usa este backend**; el lector JSONL nativo (Claude, Codex, Antigravity) y el puente con AETHER/cobertura siguen en T6.

### Fase 2 — T6, parte 2: transcripciones JSONL nativas

Backend de solo lectura `native_transcript` (detalle en `docs/native-transcripts.md`): Claude Code, Codex y Antigravity; Pi conserva su lector existente. La selección es por fuente, ID de sesión y, para hijos de Claude, `actorId`; nunca por una ruta libre. Devuelve los registros retenidos completos como JSONL filtrado, paginado por caracteres Unicode. Límite 16 MiB por archivo y 4096 entradas en el recorrido; fuentes ausentes, vacías, truncadas o limitadas se distinguen y no se convierten en cero actividad.

**Verificado con datos reales, solo conteos:** nueve archivos hasta EOF. Claude: 163/1094 registros en dos padres y 64 en un hijo; Codex: 140/101/26; Antigravity: 20/2/70. Todos coinciden con un recorrido independiente de los registros JSONL crudos; cero JSON inválido, prefijos originales intactos. Las sesiones más recientes pueden cambiar entre sondas. El censo de formas detectó 175 copias de imagen Claude `toolUseResult.file.base64`; ahora se omiten, junto con las firmas y bloques opacos conocidos. El filtro conserva `data/model/provider/headers`, IDs y referencias de árbol benignos; no es una garantía de detectar todos los secretos.

**Verificado solo con fixtures:** el verificador independiente reprodujo un pánico por nombre Codex multibyte y se fijó con RED→GREEN y validación UUID ASCII segura. La validación corregida pasó cinco casos: cinco junctions reales de Windows creadas y rechazadas (no omitidas), filtrado de copias de resultados/imágenes, BOM, reconstrucción Unicode y cursores ligados a fuente/sesión/actor/prefijo. El arnés completo se retuvo como test. Las formas anidadas `progress`, MCP y compaction se cubren con fixtures; el censo real no las encontró en los archivos disponibles.

**Pendiente/no probado:** archivos fuera de la muestra, cambios concurrentes distintos de append, nuevos turnos reales y fuentes mayores de 16 MiB. El puente AETHER de herramientas/cobertura se está implementando; sus comprobaciones y despliegue siguen pendientes. Leer salida capturada de un comando no es poseer ni controlar su terminal externa; las invariantes I1/Rust no cambian.

### Fase 2 — T6, parte 3: puente AETHER

Las herramientas `session_list` y `session_read` aceptan `source=pi|claude|codex|agy|opencode`; sin `source` conservan exactamente el contrato Pi anterior. `session_list` acepta además filtros opcionales en todas las fuentes, aplicados antes de paginar: `query` (todas las palabras en el id, la etiqueta o la carpeta), `folder` (ruta o nombre de proyecto) y `sinceHoursAgo` (0–720). Codex y AGY no guardan carpeta en su índice, así que con `folder` no devuelven filas y añaden un aviso; el detalle por fuente está en `docs/aether-native-tools.md`. Las listas nativas usan `cursor/next`; Claude usa `sessionId` más `actorId` para hijos. El tamaño de página se ajusta al presupuesto del modelo sin cortar el JSON serializado. `source_coverage` informa capacidades y límites, **no disponibilidad ni actividad en vivo**; la disponibilidad se obtiene al consultar cada fuente. Detalle: `docs/aether-retained-sources.md`.

Pruebas con proveedor simulado (sin modelos reales) observan el texto de cada fuente en el siguiente prompt, la separación padre/hijo, la paginación Unicode y el presupuesto, el contrato Pi preservado, ninguna acción de terminal y ningún cuerpo de herramienta en turnos persistidos o eventos emitidos. El World explica que su ventana observada no es historial vitalicio y usa «sin datos» cuando faltan eventos, no cero actividad. Verificador independiente: 4/4 casos ejecutados por la ruta pública de producción, incluida la CLI sintética propia de OpenCode, con caché original y sin Cargo. Suite: 520 Rust aprobados (dos canarios reales ignorados), 301 UI (12 omitidos) y release. No se invocaron modelos reales para esta prueba; no se acredita aceptación de una conversación nueva en vivo.

**Terminales y archivos:** el puente solo lee las salidas de comandos retenidas en los registros; no conecta buffers de consolas externas ni añade control sobre ellas. Los GET de shell/terminal persistente de OpenCode siguen como alternativa anunciada pero no integrada/probada en vivo. Solo los targets alojados por AETHER conservan control bajo I1/Rust. `git status/diff` puede demostrar cambios del proyecto, no autoría por proximidad temporal; se mantiene como alternativa evaluada, sin atribución automática ni nuevo watcher. La activación real del observador en hijos Pi continúa no probada; la lectura de archivos retenidos no demuestra captura en vivo.

### Orden propuesto para la Fase 2

1. Codex: llamadas/resultados y fin de turno abortado; no exponer `reasoning`.
2. OpenCode: herramientas/jerarquía y eliminar exclusión de sesiones posteriores a 32; conservar sondeo acotado como reconciliación. SSE es alternativa posterior si no puede probarse ahora.
3. Claude: completar lectura pasiva de herramientas/resultados hijos sin instalar ni modificar hooks existentes.
4. Antigravity: mostrar resultados retenidos, distinguiendo evidencia de solicitud, ejecución y éxito; no inventar correlaciones por adyacencia.
5. Gentle Shell: corregido el JSON en Fase 1, hacer visibles límites/cobertura y pérdidas del observador. Una fuente >16 MiB sigue siendo un límite explícito hasta una unidad con pruebas que lo cambie.

Para fuentes sin ruta fiable, `git status/diff` por proyecto puede mostrar cambios reales, pero con agentes concurrentes no demuestra autoría; no etiquetar esos archivos como «editados por X». Se evalúa como fuente común, no como sustituto de la evidencia de herramienta.
