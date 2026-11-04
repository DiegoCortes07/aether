# Observar las solicitudes y respuestas nativas de OpenCode

El adaptador de actividad convierte la API nativa de sesión/contexto de OpenCode 2.0.32 en eventos compartidos de Hilo. No infiere actividad a partir de estadísticas de uso, no inspecciona credenciales ni contacta modelos. La conexión con la aplicación y las comprobaciones públicas sintéticas de Hilo están implementadas; la aceptación en vivo de la interfaz sigue pendiente.

## Integración

La aplicación declara todos los módulos nativos y construye `OpenCodeWatcher::new` con el mismo `event_sink` y la misma bandera de captura de texto (siempre activa) que usan los adaptadores existentes. `NativeWorkers` conserva su `Arc` y el handle de `spawn()` junto con los handles de agy y de estadísticas. ExitRequested llama a `stop()`, impide la salida inmediata y hace join en un hilo en segundo plano antes de `app.exit`. Drop también señala la detención y programa los joins pendientes fuera del hilo de la interfaz. El enlace del colector ocurre antes de iniciar los workers; solo se inicia un vigilante por fuente.

`Sink` es el callback existente del colector. La bandera de captura está siempre activa; no hay ningún ajuste de usuario. El adaptador la comprueba al analizar y justo antes de **cada** emisión al sink.

`opencode_process::run(Command, &AtomicBool, Duration, byte_cap)` es reutilizable por el adaptador de estadísticas; ahora el adaptador de estadísticas usa ese mismo ejecutor. Devuelve los bytes de stdout o un `Failure` categórico, nunca diagnósticos de stderr. Las estadísticas agregadas existentes deben permanecer separadas de la acumulación de tokens de eventos; no sumes estos totales de mensajes nativos a los totales agregados por segunda vez.

## Interfaz nativa verificada

El padre observó respuestas de la versión instalada 2.0.32 para estos comandos; las pruebas de aquí usan solo fixtures sintéticos:

- `opencode api GET /api/session`: `{data: [{id, parentID, time: {created}, ...}], cursor: {previous, next}}`; `next` es una cadena opaca o null.
- `opencode api GET /api/session/<id>/context`: `{data: [{id, type, time, ...}]}`

La CLI se encarga del descubrimiento del servidor, su inicio y la autenticación. El adaptador nunca lee archivos de autenticación, contraseñas, configuración, títulos de sesión, directorios ni texto de sistema/razonamiento. No se cambia ninguna configuración externa. En Rust no hay conversión de rutas de Git Bash. En Windows, npm requiere `cmd.exe /d /s /c` alrededor de `opencode.cmd`; solo las dos rutas GET permitidas, IDs validados y el cursor URL seguro validado pueden llegar a ese shim; no se usa `--param`.

| Registro nativo | Evento de Hilo | Contenido capturado |
|---|---|---|
| Sesión recién creada vista mientras hay conexión | `session.start` | Sin título ni ubicación |
| `user` | `prompt` | `text` |
| `assistant` completado con al menos una parte `text` (`time.completed`) | `model.call`, luego `message` | ID de proveedor/modelo, tokens de entrada/salida/lectura de caché; solo partes `content` con `type: text`, el texto del prompt y de la respuesta siempre se incluye |
| `assistant` completado sin parte `text` (paso solo de razonamiento/herramienta) | solo `model.call` | Tokens y modelo; sin marcador de mensaje vacío |
| `idle` | `turn.end` | Sin texto de resultado |
| Parte `tool` en `assistant.content` | `tool.start`, y `tool.end` solo al llegar `completed` o `error` | ID de parte correlacionado, nombre y resumen acotado de input explícito y bloques de texto del resultado; no se publican imágenes ni otros campos |
| Registros de razonamiento, sistema o desconocidos | Ninguno | Siempre se ignoran |

Los IDs de sesión son `opencode:<native-session-id>`; los IDs de evento también contienen el ID nativo del mensaje y un sufijo fijo de evento. Los conteos de tokens aparecen solo en `model.call`, nunca de nuevo en `message`. El texto y los tokens de un mensaje parcial del asistente no se emiten hasta completarse, incluidos los parciales presentes durante la línea base inicial. Las partes de herramienta se observan por identidad y estado aunque el mensaje siga parcial; una herramienta iniciada antes de la línea base puede aportar después solo el evento de fin. Los registros completados se emiten una sola vez. El `parentID` válido se adjunta como `opencode:<id>` a los eventos hijos; no se infiere por nombre o repositorio. Una ruta `input.path` indica únicamente una solicitud, no una escritura confirmada. `pending` no significa éxito; solo `completed` y `error` terminan la herramienta. No se fabrica cuota, facturación ni tiempo de solicitud. Las llamadas al modelo son observaciones de finalización, no una interceptación de solicitudes de red en tiempo real.

## Línea base y sondeo acotado

El arranque toma como línea base los contextos existentes sin reproducirlos. Las sesiones descubiertas después se leen desde el principio solo si su hora de creación nativa es igual o posterior a la hora de inicio del vigilante y la observación estaba conectada. Una respuesta de lista de sesiones fallida o mal formada marca todas las sesiones para una línea base nueva. Un contexto fallido o mal formado marca esa sesión para línea base. La reconexión descarta intencionalmente la actividad completada durante el hueco en lugar de reproducir respuestas históricas. Los registros pendientes del asistente aún pueden terminar después de una línea base exitosa.

| Límite | Política |
|---|---|
| Listado de sesiones | Una página por ciclo; sigue `cursor.next` solo si es ASCII `A-Za-z0-9_-` y mide 1–4096 bytes. Un cursor no compatible o repetido termina el recorrido y reinicia desde la primera página; no se ejecuta como texto arbitrario |
| Sondeo de contextos | Como máximo **8** contextos por ciclo, rotando por equidad |
| Identidades almacenadas | **128** sesiones, **8192** mensajes y **8192** identidades de herramienta por sesión; al saturarse se ignoran los IDs nuevos en lugar de expulsar y reproducir los antiguos |
| Bytes de respuesta | **2 MiB** de stdout/stderr combinados por invocación de la CLI; si se excede, falla cerrado |
| Duración de la CLI | **1 segundo** más como máximo **250 ms** de sondeo para limpiar el proceso hijo directo |
| Duración del ciclo | Se comprueba un presupuesto de **5 segundos** antes de cada contexto; un comando en curso puede extenderlo; luego **2 segundos** de espera interrumpible |
| Prompt/respuesta capturados | **4000 caracteres Unicode**, con la convención de truncado existente del adaptador |

Los resúmenes de input y resultado respetan la bandera de captura y se recortan a 4000 caracteres; se vuelve a comprobar la bandera antes de cada emisión. El sondeo no es SSE: la espera entre ciclos y la rotación añaden latencia; tras una desconexión se vuelve a establecer la línea base y pueden perderse eventos. No se escribe ninguna caché de reproducción persistente. Las identidades retenidas sobreviven a la desaparición de la lista pero no al reinicio de la aplicación; el reinicio siempre vuelve a tomar una línea base. Los contextos muy grandes fallan cerrado; los cursores incompatibles, las listas que superan el tope, las sesiones descubiertas tarde, los mapas de identidad saturados, las respuestas lentas de la CLI y los intervalos desconectados pueden perder observaciones. Este sondeador acotado no es un flujo de eventos sin pérdidas.

## Seguridad de procesos

El ejecutor reutilizable actualmente solo admite Windows; las demás plataformas devuelven `Failure::Unsupported`. No hacen falta cambios en las dependencias de Cargo. Usa objetos de trabajo (job objects) de Win32 y el punto de entrada nativo de Windows `NtResumeProcess`:

1. Crea un job que mata al cerrarse; inicia la CLI suspendida con stdout/stderr por pipe y stdin nulo.
2. Asígnala al job antes de reanudarla, impidiendo que los descendientes escapen antes de la asignación. Falla cerrado si la asignación o la reanudación fallan.
3. Sondea los pipes con `PeekNamedPipe`, leyendo solo fragmentos acotados disponibles en el mismo hilo. No hay hilos lectores ni archivos de salida.
4. Ante éxito, error, tiempo de espera, exceso de tamaño o detención, termina/cierra el job, incluidos los descendientes tras la salida del hijo directo. Sondea `try_wait` durante no más de 250 ms; nunca llama a `wait`, `output` ni `taskkill` bloqueantes.

La detención se comprueba antes del spawn, antes de reanudar, durante la recolección y antes de emitir. Una operación nativa de spawn/reanudación del SO en curso no se puede cancelar de forma síncrona; las comprobaciones posteriores terminan su job. La incompatibilidad de jobs anidados de la CLI falla cerrado. La prueba sintética de descendientes verifica la terminación cuando un proceso Node directo sale mientras su descendiente mantiene escritores de pipe heredados.

## Verificación y pruebas pendientes

Arnés independiente: `.tmp/opencode-activity/Cargo.toml`, que usa solo las dependencias existentes e incluye por ruta los módulos nuevos. Con un directorio temporal precreado compatible con Windows, ejecuta:

```bash
PATH=/c/Users/diego/.cargo/bin:$PATH TEMP=C:/Users/diego/agent-radar/.tmp/opencode-activity/temp TMP=C:/Users/diego/agent-radar/.tmp/opencode-activity/temp TMPDIR=C:/Users/diego/agent-radar/.tmp/opencode-activity/temp cargo test --offline --manifest-path .tmp/opencode-activity/Cargo.toml
```

Las pruebas cubren la conversión nativa, la privacidad, los topes Unicode, los IDs estables, la no duplicación de tokens, la línea base/reconexión, las transiciones de finalización, los límites de lista, la detención, el manejo de argumentos del shim sintético, la salida correcta del subproceso, el código de salida distinto de cero, el exceso de tamaño de stdout/stderr, el tiempo de espera y la limpieza de descendientes. Invocan solo Node/cmd instalados, no OpenCode ni un modelo.

`src-tauri/tests/native_activity.rs` alimenta registros nativos sintéticos a través de las APIs públicas del vigilante y del sink compartido de producción, comprobando que los eventos almacenados y emitidos sean idénticos, la privacidad desactivada/activada/desactivada, la ausencia de reproducción y la deduplicación de tokens. Escribe `.tmp/native-activity/events.json`; ejecuta la suite de Rust del repositorio antes de `ui/native-activity.test.cjs`, que entrega esos eventos producidos por Rust a través del listener público `agent-event` de la interfaz distribuida y comprueba el aislamiento de Hilo/modelo/fuente. No se fabrica ningún payload de actividad en JavaScript. La paginación URI se comprobó con GET reales: `/api/session?limit=2` devolvió dos sesiones y `/api/session?cursor=<opaco>` otras 45, sin solapamiento. `--param` aplicado a la ruta GET no paginaba en esa instalación y no se utiliza. La verificación independiente acotada del cambio pasó 22 tests y typecheck; se retuvieron cinco regresiones de rutas/captura/IDs/cursor/equidad Unicode en el repositorio. La prueba independiente adicional de 2 MiB confirmó el ejecutor sin cambios. La suite completa y el despliegue se registran en el tracker; el parser de la biblioteca de producción también se contrastó con tres contextos reales retenidos: 81 inicios y 81 resultados (80 completed, uno error), con cero eventos duplicados al releer. No se copiaron cuerpos a disco ni se lanzaron modelos. La jerarquía y la entrega activa al Hilo se verificaron solo con fixtures sintéticos, no con un turno nuevo real. Esto es un resumen acotado, no historial completo. Las sesiones nuevas en vivo, el renderizado en WebView, la compatibilidad de tiempos/tamaños de la CLI instalada y el apagado bajo el host real siguen sin verificarse. El uso monetario y la cuota de S3/S4 no los implementa este adaptador de actividad; Antigravity es un trabajo aparte.

## Aprendizajes clave

- OpenCode v2 expone registros nativos de solicitud/respuesta mediante sesión/contexto, no mediante `stats` agregado.
- Un asistente pendiente puede completarse sin cambiar su ID de mensaje; las identidades de la línea base deben conservar esa transición.
- Matar solo el proceso directo de la CLI no basta: los descendientes pueden mantener vivos los pipes después de que salga.
