# Revisar una prueba sin salir del chat

Pide a AETHER una prueba, lee el plan y apruébalo por escrito. `/live` abre el panel de observación; puedes seguir conversando. `/live close` solo oculta el panel. No cancela la prueba, no envía teclas y no cierra otras aplicaciones.

## 1. TUI aislada

1. Escribe `/live` y pide: **«Prueba la TUI aislada: espera a ver AETHER, abre la ayuda, comprueba que aparece y vuelve al radar»**.
2. Revisa las teclas y comprobaciones de la tarjeta. Al aprobarla, AETHER abre una TUI de prueba con datos de ejemplo, no tu sesión real.
3. Mira el resultado de cada paso. «Tecla enviada» no significa «pantalla comprobada». Para mirar otra aplicación **ya alojada** en Radar, usa `/agents` y `/live terminal t-…` con su ID exacto. Esa vista no controla la terminal ni crea una bitácora.

## 2. Web: navegador visible o HTTP básico

1. Con tu servidor de desarrollo ya iniciado, pide: **«Prueba en navegador visible http://localhost:5173/pedidos. Rellena #nombre con Ana, pulsa Guardar, espera el texto Pedido guardado, toma una captura y déjame interactuar 20 segundos»**.
2. La tarjeta debe decir **Navegador visible**. Comprueba la URL, los selectores y los valores antes de aprobar. Usa datos de prueba, nunca contraseñas. `goto` no permite cambiar de origen: cambiar el puerto o pasar de `localhost` a `127.0.0.1` ya es otro origen.
3. Interactúa en la ventana de Chromium durante el paso autorizado. `expect_text` comprueba texto visible tras el renderizado. La captura se guarda como `live-test-<uuid>.png` junto a la base de datos de Aether. El navegador temporal se cierra al terminar; no usa tu perfil habitual. No se admiten descargas, ventanas emergentes ni WebSockets (la recarga automática de Vite puede no funcionar).

**Preparación opcional:** usa una instalación local **de confianza**, fuera del proyecto revisado, de Playwright o playwright-core (1.48 o posterior) con su Chromium compatible ya instalado. Si falta ese binario, el runner intenta Google Chrome estable con las mismas restricciones. Antes de iniciar Aether, configura `AETHER_LIVE_PLAYWRIGHT` con la ruta absoluta al **directorio del paquete**. Si Node no está en una ubicación estándar, configura `AETHER_LIVE_NODE` con la ruta absoluta a su ejecutable. Aether no instala paquetes ni ejecuta el Playwright del proyecto.

**Sin navegador:** pide **«Comprueba por HTTP si http://127.0.0.1:5173/pedidos devuelve el texto Pedidos»** y aprueba el nuevo plan. El adaptador HTTP no sigue redirecciones ni ejecuta JavaScript. Un resultado HTTP **no** demuestra que se haya renderizado una SPA. En este modo, `/live open` abre manualmente la página en tu navegador normal, fuera del navegador de pruebas.

## 3. Documento local

1. Pide **«Quiero revisar el documento C:\\Proyectos\\demo\\informe.pptx»**, o **«Revisa /home/ana/proyectos/demo/informe.pdf»** en Linux. Usa la ruta absoluta de un archivo existente bajo una raíz aprobada.
2. Aprueba el paso de disponibilidad y escribe `/live open`. Solo entonces se solicita abrir el archivo en la aplicación predeterminada. Aether compara una huella SHA-256 local para detectar cambios, sin enviar el contenido al chat ni guardarlo en la bitácora. «Disponible» no significa que AETHER haya interpretado, renderizado o aprobado el documento.
3. Mientras lo miras, escribe `/live note Cambiar el título de la diapositiva 2`. También puedes decir **«Anota: falta el pie del gráfico»**. Puedes seguir añadiendo notas después de que termine el paso.

Se admiten HTML, Markdown, PDF, PPTX, DOCX, PNG y JPEG. Se rechazan rutas protegidas y salidas de la raíz. Si editas o reemplazas el archivo, retiras la raíz o reinicias Aether, vuelve a proponer el documento para abrirlo. El historial guarda evidencia, no permiso para abrir el archivo. Revisa solo archivos de confianza: la aplicación externa tiene sus propios permisos.

## Revisar hallazgos y encargar la corrección

- **Guardar:** cada prueba deja en SQLite su ID, objetivo, pasos, resultados, motivos y fechas. Una nota se vincula al último paso registrado (o a la corrida si aún no empezó un paso). No se guardan pantallas de la terminal, HTML, valores de formulario ni pulsaciones como evidencia del chat.
- **Anotar texto exacto:** por ejemplo, `/live note Cambiar "Enviar" por "Guardar"`. Se conservan las comillas, los emojis y los saltos de línea de una nota de chat; los secretos se ocultan. El límite es de 240 caracteres por nota y 20 notas por corrida. Si necesitas más espacio, divide la observación en varias notas.
- **Recuperar:** usa `/live history` para listar las últimas 20 pruebas y `/live show 7` para revisar la número 7. `/live note <texto>` anota sobre la prueba seleccionada. Cierra el historial y abre `/live` para seguir la actual. Una prueba sin cierre registrado no es un éxito.
- **Decidir:** pide **«Revisa la prueba 7 y mis notas. Explícame qué falló y qué corregirías»**. AETHER puede ofrecerte recomendar un agente o seguir revisando. Si eliges agente, indica el repositorio o la carpeta de trabajo. La propuesta incorpora el objetivo, los fallos y tus notas; revisa el encargo y confirma su lanzamiento por separado. Para un encargo demasiado largo para un mensaje inicial, usa una misión con handoff y `/edits on`.

Una sola prueba supervisada se ejecuta a la vez, con hasta 20 pasos. Una aserción fallida no oculta los resultados posteriores. Cerrar Aether no reanuda la ejecución al volver a abrirlo: conserva lo registrado hasta ese momento.
