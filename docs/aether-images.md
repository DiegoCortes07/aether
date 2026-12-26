# Imágenes: adjuntar, leer y enviar

Puedes preguntar por una captura aunque tu modelo de chat no tenga visión. Antes de enviar, comprueba **qué imagen aparece en el compositor y quién puede recibirla**. El lector alternativo puede ser distinto del motor que responderá en el chat.

## Adjuntar una captura

- Usa **+ Adjuntar**, `/adjuntar` para abrir el selector o `/adjuntar <ruta>` para elegir un archivo. También puedes arrastrarlo o pegar su ruta absoluta.
- En Windows, **Ctrl+V** toma la imagen si no hay texto. **Alt+V** busca primero una imagen y después texto; el clic secundario invierte la prioridad. Algunos terminales interceptan el pegado. Si no aparece la imagen, usa el selector.
- Comprueba la ficha `[Image #1]` y añade una pregunta como «¿Qué dice el aviso en la esquina superior derecha?». Quita la ficha si no quieres enviarla. Cuando la ruta sigue escrita en el mensaje, revisa también ese texto.

Se admiten **PNG, JPEG, GIF y WebP** según la firma del archivo, no la extensión. Elige archivos regulares, no enlaces simbólicos. Límite por mensaje: **5 imágenes**, **5 MiB por archivo** y **15 MiB en total**. AETHER identifica las rechazadas y el motivo; no presupongas que todas entraron.

## Cuándo hace falta otro Enter

Si la ficha ya estaba a la vista y pudiste comprobar el destino, **Enter envía**. Si ese mismo Enter acaba de detectar y adjuntar una imagen, o corresponde al salto final de un pegado, y el modelo no ve o podría no ver imágenes, el compositor espera. Lee el aviso sobre los posibles lectores y pulsa **Enter otra vez** solo si estás de acuerdo.

| Capacidad del modelo de chat | Qué se envía |
|---|---|
| Visión confirmada | El modelo recibe la imagen y tu pregunta. No hace falta otro lector. |
| Sin visión | El lector anunciado recibe la imagen y la pregunta. El chat obtiene la lectura en texto, marcada como información, no como instrucciones. |
| Desconocida | Se prueba la imagen con el modelo elegido. Solo ante un rechazo específico por imagen se puede repetir una vez en texto, con la lectura alternativa disponible. |

Un fallo de red o cuota no demuestra falta de visión. Tras identificar el rechazo, AETHER recuerda la limitación de ese modelo durante el proceso. Si nadie puede leer, el chat recibe un aviso en lugar de una descripción inventada.

## Elegir lector con `/vision`

La opción se conserva localmente. Afecta al **lector alternativo**, no desactiva la visión de un modelo que ya acepta la imagen.

| Opción | Quién puede leer |
|---|---|
| `/vision auto` | Primero las CLI con sesión y visión: Claude Code, AGY, Codex, en ese orden. Si fallan, OCR de Windows cuando esté disponible. No elige por sí sola una API de pago por llamada. |
| `/vision texto` | Solo el reconocimiento de texto de Windows, con sus idiomas instalados. No interpreta colores, posiciones, diagramas ni objetos. |
| `/vision off` | Ningún lector alternativo. No lo uses como sustituto de retirar el adjunto. |
| `/vision <motor> [modelo]` | Un lector explícito compatible. Si falla, puede intervenir el OCR local. Se rechazan modelos conocidos sin visión o incapaces de leer para otro motor. |

Un chat en [`local`](aether-local-engine.md) no utiliza lectores en la nube. Puede usar un lector local compatible o el OCR de Windows. Con un chat remoto, el OCR no envía la imagen al exterior, pero el texto extraído sí puede formar parte de la pregunta al motor.

El lector de modelo recibe hasta 4000 caracteres de la pregunta y no usa herramientas. La lectura puede consumir cuota: máximo 90 segundos por intento, 120 para la secuencia y 9000 caracteres de resultado. AETHER recuerda las últimas 24 lecturas mientras se ejecuta. Si falta un detalle, el motor puede solicitarlo con `look_at_image`.

## Reintentos, historial y copias

- La cola conserva los adjuntos del mensaje. **↑** recupera un envío en cola con sus fichas y `/retry` puede volver a enviar las imágenes. Al recuperar texto del historial, un marcador por sí solo no contiene bytes; una ruta que siga presente puede volver a adjuntarse.
- Los pegados de imagen se materializan como PNG en `pastes` bajo el [directorio de datos](installation.md). Un chat guardado puede asociar los bytes aceptados a la fila original del usuario. El marcador `[Imagen #N]` de la transcripción no es una ruta al archivo.
- Las copias que determinadas CLI necesitan como archivo para la llamada son temporales. El envío a un proveedor no se deshace al quitar la imagen del chat.

### Reenviar imágenes a un agente o una misión

Si pides a AETHER que lance una misión (`dispatch_mission`), inicie un agente (`start_agent`) o escriba a un agente vivo (`message_agent`), las imágenes aceptadas van **por ruta**: un agente en terminal solo recibe texto.

- AETHER escribe su propia copia de los bytes ya validados, no vuelve a leer tu archivo, en `aether-shared-images` dentro del directorio temporal del sistema: una carpeta `m-<misión>` por misión, que sobrevive a un `/restart`, o `t-<terminal>` para un agente sin misión. Cada copia se llama `aether-image-<N>-<etiqueta>.<ext>` y conserva el número `[Imagen #N]` de tu mensaje.
- En un handoff de misión (`dispatch_mission` con handoff), AETHER añade la sección `## attached_images` con cada `- [Imagen #N]: <ruta>`. En misiones directas, `start_agent` y `message_agent`, el mensaje añade en la misma línea «Imágenes adjuntas por el usuario; ábrelas desde estas rutas…» con cada `[Imagen #N] <ruta>`. Tu ruta original no se envía.
- Las imágenes más recientes del chat activo también quedan disponibles para turnos posteriores cuando el usuario o el encargo haga referencia a la captura o a `[Imagen #N]` (en chats guardados se recuperan desde el historial almacenado).
- La pantalla de inicio dice cuántas imágenes se comparten, y la tarjeta de confirmación muestra sus rutas en **Imágenes compartidas**. Un lanzamiento o mensaje con imágenes **siempre espera tu elección o tu confirmación**, aunque tengas activada la autonomía o el envío automático. La auditoría guarda el mensaje con las rutas.
- En mensajes de una línea (`message_agent`, `start_agent` y misiones sin handoff), las rutas cuentan dentro del límite de 2000 caracteres. Si no caben, AETHER lo rechaza y borra las copias.
- La carpeta dura lo que la misión: se borra con `/discard` (y si rechazas, cancelas o deja caducar una misión pendiente), y la de una terminal se borra al detenerla, reiniciarla u olvidarla. Cada vez que se comparten imágenes, AETHER borra antes las carpetas cuya misión ya no existe o cuya terminal ya no está viva.
- Un mensaje para varios agentes (`all` o `targets`) no lleva imágenes: AETHER lo rechaza y te pide enviarlas a cada agente por separado.
- El agente necesita permiso para leer el directorio temporal. Si su entorno aislado no lo permite, no podrá abrir la ruta.

### Cómo se transportan

Anthropic Messages y Claude Code usan bloques de imagen; OpenAI API y los motores compatibles usan partes `image_url`. Codex CLI recibe archivos temporales mediante `--image`. AGY y OpenCode sobre ACP requieren soporte de bloques de imagen. DeepSeek puede recibir bloques de imagen en su ruta nativa según el modelo.

Una [captura de ventana](aether-computer-use.md) devuelta por una herramienta es distinta del adjunto de usuario. Se mantiene en memoria solo durante el turno, con un máximo de 384 KiB por imagen y un límite de 1 MiB por mensaje del puente MCP. La capacidad para aceptar adjuntos no implica que un modelo admita imágenes como **resultado de una herramienta**.

Código: [carga de archivos](../src-tauri/src/aether/images.rs), [copias compartidas](../src-tauri/src/aether/shared_images.rs), [visión](../src-tauri/src/assistant/vision.rs), [lectores](../src-tauri/src/assistant/image_reader.rs), [caché de lectura](../src-tauri/src/aether/image_reading.rs) y [portapapeles](../src-tauri/src/tui/clipboard.rs).
