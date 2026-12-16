# Observar y revisar pruebas locales en vivo

`/live` es el panel espectador de la prueba actual y su bitácora: no inicia ni detiene una ejecución por abrirse o cerrarse. Cada plan requiere revisión y aprobación explícitas en su tarjeta. Comprueba el destino, los pasos y los datos antes de aceptar.

## Recorrido práctico

1. Pide una prueba pequeña y aislada, por ejemplo: «Comprueba en la TUI aislada que aparece AETHER, abre la ayuda y vuelve al radar; no uses mi sesión real».
2. Lee la propuesta: destino, objetivo y cada acción. En una tarea web de desarrollo podrías pedir: «En `http://127.0.0.1:5173/pedidos`, verifica el formulario con datos ficticios; rellena `#nombre` con `Prueba local`, pulsa `button[type=submit]` y confirma que aparece `Pedido guardado`». No autorices si la página, selector o efecto no corresponden a tu entorno de prueba.
3. Aprueba solo después de revisar el plan. Observa el panel `/live`; después revisa el resultado y la evidencia de cada paso. Un clic enviado no demuestra que el cambio ocurrió.
4. Opcionalmente añade contexto con `/live note El envío mostró el mensaje esperado` y consulta el historial con `/live history`.

El ejemplo web exige una aplicación local real en ese puerto. Sustituye ruta y selectores por los de tu aplicación aislada; no uses datos personales, claves, acciones de compra, envío ni publicación. Una aserción HTTP de `web` inspecciona el cuerpo recibido, no una página renderizada; usa `browser` cuando debas observar controles visuales.

## Comandos del panel

| Comando | Resultado |
|---|---|
| `/live` | Abre o restaura la vista de bitácora. No inicia una prueba. |
| `/live close` | Cierra/olvida la selección visible; no cancela la ejecución ni borra la bitácora. |
| `/live open` | Abre la página web local aprobada o el documento local aprobado en su visor. No abre terminales ni páginas no aprobadas. |
| `/live history` | Muestra hasta 20 ejecuciones recientes. |
| `/live show <ID>` | Selecciona una bitácora por ID numérico positivo. |
| `/live note <texto>` | Agrega una nota a la ejecución actual o bitácora seleccionada; no cambia el resultado. |
| `/live terminal <t-ID exacto>` | Observa una terminal alojada identificada, por ejemplo `t-123`; solo lectura, no envía teclas. |

## Destinos y límites

Un plan admite 1–20 pasos. El objetivo admite 256 bytes; etiqueta de paso, 100 bytes; valor de paso, 256 bytes; URL, 512 bytes; selector, 256 bytes. Los límites se validan antes de ejecutar. Cada destino acepta solo acciones compatibles:

| Destino | Uso y restricciones |
|---|---|
| `tui` | Escena aislada; `expect` y `press` con teclas permitidas. No opera el TUI real del usuario. |
| `web` | Petición HTTP local a `http://127.0.0.1:<puerto>` y ruta local segura. `html_contains` comprueba texto en el cuerpo; respuesta máxima 1 MiB, tiempo máximo 2 s y texto esperado máximo 8192 bytes. Sin credenciales, query, fragmento, proxy, DNS ni redirecciones. |
| `browser` | Navegador visible contra aplicación local; permite `goto`, `click`, `fill`, `expect_text`, `screenshot` e `interact`. La navegación permanece en el mismo origen; `localhost` y `127.0.0.1` cuentan como orígenes diferentes. `interact` admite 1–60 segundos. |
| `document` | Ruta local aprobada que se vuelve a validar al ejecutarse. Extensiones admitidas: HTML, Markdown, PDF, PPTX, DOCX, PNG, JPG y JPEG. `review` usa `local`; `/live open` abre el documento autorizado. |

El navegador local necesita Playwright provisto en un directorio local absoluto mediante `AETHER_LIVE_PLAYWRIGHT`; el ejecutable Node local se puede fijar con `AETHER_LIVE_NODE` (en Windows se busca también la instalación estándar indicada por la aplicación). No se usa `node_modules` del proyecto, PATH ni navegador remoto. Tiempos máximos internos: 18 s al iniciar navegador y 7 s por paso. No destines la prueba a producción ni a un origen externo.

## Observar y dejar evidencia

- `/live terminal t-123` requiere el ID completo exacto y crea una vista observada de la terminal alojada; no equivale a adjuntarse a ella. Una sesión solo observada en el radar no necesariamente tiene terminal alojada: si falta el ID `t-…` o no existe, el comando lo rechazará; Enter en el radar no cambia `/live terminal` en un selector aproximado.
- Usa `/live history` y luego `/live show 42` con el ID real que devuelve el historial. El argumento no es el número de posición de la lista.
- `/live note Revisar el texto de confirmación` añade una nota a la bitácora activa o seleccionada, nunca confirma un paso. El panel puede mostrar espera o error de bitácora; vuelve a consultar, no interpretes ausencia de registro como éxito.
- Cerrar el panel conserva la prueba y su historial. La tarjeta y el estado final son la fuente para confirmar ejecución, no que el panel estuviera abierto.

## Fuentes

- [Validación de objetivos y acciones](../src-tauri/src/live_test.rs), [límites HTTP locales](../src-tauri/src/live_test/web.rs), [navegador local](../src-tauri/src/live_test/headed.rs), [revisión de documentos](../src-tauri/src/live_test/document.rs)
- [Comandos del panel](../src-tauri/src/tui/chat/panel.rs), [vista espectadora](../src-tauri/src/tui/live_test_view.rs), [scripts del navegador](../scripts/live-browser.cjs)

[Índice de documentación](README.md)
