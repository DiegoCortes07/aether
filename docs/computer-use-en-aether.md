# Computer Use en Aether — estado, funcionamiento y visión

*Estado revisado el 20 de diciembre de 2026 · copia versionada en `docs/computer-use-en-aether.md`*

> Esta copia incorpora la revisión de diseño sobre inyección de instrucciones desde la pantalla, clases de acción, listas blancas, topes por motor, teclado, navegador y self-test. El original del Escritorio no se modifica.

> **Diciembre de 2026.** El control del escritorio completo en tiempo real ya existe y se pide [en el chat, con tus palabras](aether-desktop.md). Este documento describe la versión anterior, de una sola ventana, que sigue disponible con `/computer window`, y las razones de seguridad que comparten las dos.

## Resumen

Computer Use ya está implementado e integrado en `main` en Aether, pero es una versión **mínima y muy supervisada**: permite autorizar una sola ventana de Windows, observarla (árbol de accesibilidad y, opcionalmente, captura) y ejecutar acciones semánticas o un clic izquierdo, con confirmación manual por acción y límites estrictos.

Hoy solo dos rutas de modelo pueden recibir capturas: **DeepSeek API directo (`deepseek-flash`)** y **Anthropic API (modelos Claude)**. El resto de motores/modelos solo pueden usar el árbol de accesibilidad (AX).

La visión a futuro es convertir esto en un **operador autónomo supervisado** que use varios modelos aprobados, navegue webs, conteste mensajes, haga pruebas reales (por ejemplo, probar Aether con datos y cuotas reales) y deje un informe de errores.

La revisión añade una condición central: **la pantalla es contenido no confiable**. En una sesión autónoma se quita la confirmación por acción justo donde el contenido es más hostil (webs y mensajes), y los topes de tiempo, acciones o gasto limitan el daño pero no lo previenen. Por eso el diseño separa acciones libres (leer, navegar y hacer scroll) de acciones que siempre se confirman (enviar, pagar, borrar o publicar), y acota el alcance con listas blancas de dominios y ventanas.

---

## 1. Estado actual

- Integrado en `main` el 15/12/2026 (merge `20aed9c`), con commits posteriores de endurecimiento:
  - `440ad87` validación de HWND, captura en memoria y protección de entrada
  - `aa0344e` recorrido acotado de UI Automation y re-resolución de acciones
  - `2d92970` worker aislado de un solo uso y cancelable
  - `fe83369` lease auditado por observación y acción confirmada
  - `281522e` selección local de ventana, vista previa y atajo de emergencia en la TUI
  - `1260ec0` documentación
- Guías: [autorizar y detener](aether-computer-use.md) y [modelos, fuentes y mantenimiento](computer-use-modelos.md).
- Código: `src-tauri/src/aether/computer/`
  - `mod.rs` — tipos y despacho al worker
  - `policy.rs` — concesión, lease, auditoría, herramientas del modelo
  - `window.rs` — identidad y captura de ventana, clic
  - `uia.rs` — árbol de accesibilidad y acciones UI Automation
  - `worker.rs` — proceso aislado, pipe privado, atajo de emergencia
  - `tests.rs` y `src-tauri/src/aether/tests/computer_use.rs` — pruebas
- Para comprobar esta versión, ejecuta `cargo test --lib computer` desde `src-tauri/`. Incluye pruebas de protocolo, observaciones simuladas, autorizaciones, selección de modelos y renderizado en terminal de prueba. El filtro también coincide con algunos nombres no relacionados.
- Las pruebas no sustituyen una sesión manual con una aplicación real y una cuenta de proveedor. Si usas un binario instalado, comprueba que incorpore estos cambios.

---

## 2. Cómo funciona hoy

### 2.1 Autorización manual

1. `/computer window pick` — da 4 segundos para enfocar la ventana deseada; o `/computer window 0xHWND`.
2. Opciones: sin opciones (solo AX), `images` (captura), `actions` (acciones semánticas), `actions click` (clic izquierdo).
3. Aether identifica la ventana en el worker aislado y muestra una vista previa local con un código aleatorio de un solo uso.
4. `/computer allow <código>` dentro de 60 segundos.
5. El indicador **CU** muestra la cuenta atrás en el borde del chat clásico o en el compositor de riel. En el riel, pulsarlo equivale a `/computer status`: muestra una instantánea local de la ventana, el modelo, el uso y los permisos, sin otra observación. `/computer off` o **Ctrl+Alt+Shift+Backspace** apagan el acceso. Si no se puede registrar el atajo, se deniega la autorización.

El modelo nunca puede activar el permiso ni elegir el HWND: solo lo activa un comando escrito por el usuario.

### 2.2 Elegibilidad de la ventana

Debe ser visible, top-level sin dueño, no elevada (integridad no mayor que Aether y Aether no elevado), estar en el escritorio `Default`, tener título y no pertenecer a procesos protegidos (Aether, terminales, Explorer, sistema, etc.). Su identidad (PID, ruta, fecha de creación, título, clase) se valida en cada operación; si cambia, se bloquea.

### 2.3 Lease acotado

- Duración: **180 segundos**.
- Máximo **20 observaciones**.
- Máximo **5 acciones confirmadas**.
- Máximo **2 imágenes distintas**.
- No se persiste.
- Se revoca al cambiar de proveedor/modelo/conversación, entrar en `/plan`, cancelar o pulsar el atajo de emergencia.

### 2.4 Herramientas que ve el modelo

Solo aparecen en el catálogo mientras hay un lease activo para ese motor/modelo/conversación:

- `computer_observe { screenshot?: bool }` — árbol AX y, opcionalmente, captura.
- `computer_act { kind, id, value?, down?, x?, y? }` — `invoke`, `toggle`, `set_value`, `select`, `scroll`, `click`.

### 2.5 Observación

- **AX**: UI Automation por COM directo. Límites: profundidad 8, 160 nodos, 10 KiB de salida. Campos de contraseña excluidos y marcados como sensibles. IDs opacos `u-<hash>` ligados a runtime ID y metadatos.
- **Acciones detectadas**: para los primeros 32 controles se consultan hasta cinco patrones por control. Una pista como `[invoke,toggle]` no confirma que el control esté habilitado ni reemplaza la autorización. Si falta, no se puede inferir que el control no admita acciones.
- **Imagen**: captura de la ventana con `PrintWindow` a memoria (nunca del escritorio), PNG hasta 1280×720 y 384 KiB; rechaza capturas vacías o negras. Solo se permite tras observar AX y solo en modelos soportados.

### 2.6 Acciones

- Semánticas vía patrones UI Automation sobre el ID observado, revalidando y re-resolviendo el control antes de actuar.
- **Cada acción requiere confirmación escrita individual**; por voz solo se puede rechazar.
- `set_value` exige texto literal del mensaje del usuario, máximo 2048 caracteres, sin caracteres de control y sin parecer secreto. La tarjeta muestra longitud y SHA-256, no el valor.
- **Límite de esa regla en modo autónomo**: exigir texto literal del mensaje del usuario solo es viable con confirmación por acción. Con teclado autónomo se sustituye por una herramienta estructurada y acotada por campo, con confirmación obligatoria al enviar o publicar lo escrito (ver §7). El comportamiento actual no cambia.
- **Clic**: solo botón izquierdo en coordenadas cliente. Tras confirmar hay 5 segundos para enfocar la ventana y colocar el puntero; Aether nunca mueve el cursor ni envía teclado/atajos globales. Se cancela si cambia el foreground, el puntero o hay input físico.
- Después de actuar, se reobserva para comprobar la poscondición.

### 2.7 Aislamiento y auditoría

- Cada operación corre en un proceso hijo de un solo uso (`--computer-worker`), dentro de un Job Object con `KILL_ON_JOB_CLOSE`, por un pipe privado con protocolo binario acotado y timeout de ~2 s.
- El hijo verifica que el padre es el mismo ejecutable y pertenece a un job.
- Todo pasa por `Op::ComputerUse` y deja fila de auditoría `computer_use` con hashes (sin texto de pantalla ni valores crudos).
- No entra en el journal portable.
- La salida se marca como no confiable, se redacta y la confirmación avisa de que la acción afecta a la aplicación y no se puede deshacer.

### 2.8 Límites actuales

- Solo Windows 11 de escritorio interactivo.
- Una sola ventana fija; no se cambia de ventana.
- No hay escritura de teclado, atajos, arrastre ni captura de escritorio.
- Solo clic izquierdo, con el puntero colocado manualmente.
- Depende de UI Automation: apps sin UIA o escritorios protegidos pueden no devolver nada.
- Imágenes solo en las dos rutas de modelo mencionadas.

---

## 3. Modelos que pueden usarlo

`/computer models` consulta las recomendaciones locales. `/computer model flash`, `/computer model opus` y `/computer model astra` guardan el proveedor y modelo del chat y revocan la autorización. No hay cambio automático de proveedor durante una sesión autorizada. La [lista mantenible](computer-use-modelos.md) distingue las capacidades del proveedor de las entradas que Aether entrega.

### 3.1 Captura de pantalla (`images`)

Solo estos:

| Motor | Modelo | Notas |
|---|---|---|
| `deepseek` (DeepSeek API directo) | `deepseek-flash` (DeepSeek V4.1 Flash) | `deepseek-v4-pro` no está incluido |
| `anthropic-api` (Anthropic API) | Modelos `claude-*` válidos del catálogo: `claude-sonnet-5-5`, `claude-opus-5-6`, `claude-opus-5-5`, `claude-fable-5-2`, `claude-haiku-5-5`, etc. | Anthropic API directa, no Claude Code CLI |

La regla está en [`screenshot_route`](../src-tauri/src/aether/mcp_rpc.rs). Para mostrar recomendaciones, `seeded_screenshot` usa el catálogo local sin consultar credenciales. Al autorizar y entregar capturas, `supports_screenshot` comprueba el modelo con el catálogo válido del proveedor.

### 3.2 Solo AX (sin `images`)

Cualquier otro motor/modelo seleccionado en el chat: Claude Code CLI, Codex/OpenAI (CLI y API), Antigravity AGY (Gemini), OpenCode, DeepSeek V4 Pro, modelos locales y gateways compatibles. Pueden usar `actions` y `click` según permisos.

### 3.3 Qué pasa con casos concretos

| Configuración | Captura | Qué ocurre |
|---|---|---|
| OpenCode + DeepSeek V4.1 Flash | No | Motor `opencode`; al pedir `images` responde “This model is AX-only. Omit images.” |
| Claude Opus vía Anthropic API directa | Sí | Computer Use completo con imágenes |
| Claude Opus vía Claude Code CLI o AGY | No | Solo AX + acciones |
| GPT-6.3 Astra vía OpenAI API directa | No | AX y acciones autorizadas; Aether no transporta capturas en este canal |

### 3.4 Por qué no están los demás

El límite es deliberado y conservador: solo se habilitaron las rutas cuya capacidad para aceptar imágenes como resultado de herramienta estaba verificada.

- `native_api.rs::results()` solo convierte resultados de herramienta en bloques de imagen para `Wire::Anthropic` y `Wire::Deepseek`. OpenAI/Compat y el resto envían solo texto.
- `allow_images` en `native_api.rs` se calcula con `supports_screenshot(...)`, así que para otros motores ni se piden imágenes a la herramienta.
- La ruta “envelope” (motores no nativos/fallback) está fijada como AX-only y sin píxeles (`rich = false`), para no filtrar datos de ventana a través de fallback entre proveedores.
- `docs/aether-computer-use.md` lo documenta: imágenes solo en DeepSeek API directo `deepseek-flash` y Claude en Anthropic API; CLIs, gateways compatibles y Codex/OpenAI quedan en AX.

No es una limitación del modelo (Opus, Astra o DeepSeek pueden ser buenos viendo pantallas), sino de la ruta por la que Aether les entrega la captura.

### 3.5 Por qué es posible ampliarlo

Los motores CLI (Claude Code, Codex, OpenCode, AGY) usan el **puente MCP de Aether** para llamar a las herramientas:

- `TurnTools::call_rich` devuelve `ToolResult { text, images }` con el PNG.
- `mcp_rpc.rs` ya serializa las imágenes como bloque MCP `{"type":"image","data":"<base64>","mimeType":"image/png"}`, con límites de tamaño.
- La captura ya se produce en el worker y se adjunta si el modelo pidió `screenshot` y hay lease activo.

Lo que falta es ampliar la lista blanca **ruta por ruta** y verificar que cada CLI/versión realmente le muestra el bloque de imagen al modelo. No alcanza con asumir que el puente MCP lo transporta: cada ruta debe pasar una **prueba canario** con una imagen conocida (por ejemplo, un patrón o texto que el modelo solo pueda responder viendo la captura). Si el canario falla o el motor rechaza imágenes, la ruta queda en AX y se vuelve a AX automáticamente:

- **Claude Code / Opus**: MCP soporta imágenes y Claude ve imágenes; el caso más probable de funcionar casi directo, sujeto a canario.
- **Codex / Astra**: depende de si la versión de Codex propaga imágenes de resultados MCP al modelo; requiere canario.
- **OpenCode / DeepSeek V4.1 Flash**: depende de OpenCode y del proveedor configurado; el nombre del modelo no garantiza el mismo trato que en DeepSeek directo; requiere canario.
- **AGY / Gemini**: hay que probarlo con canario.

Para API directa OpenAI/Compat además hay que implementar en `native_api.rs::results()` el formato de imagen en resultados de herramienta según lo que acepte la API, y verificarlo con el mismo canario.

---

## 4. Herramientas externas que existen

| Categoría | Ejemplos | Qué son |
|---|---|---|
| Servidores MCP de computer use | Windows-MCP, Cua Driver, computer-use-mcp, computer use integrado de Claude Code y de Codex | Exponen `Screenshot`, `Snapshot`, `Click`, `Type`, etc. a cualquier cliente MCP |
| APIs nativas de computer use | Anthropic, OpenAI, Gemini | El modelo maneja su propio bucle de captura y clic |
| Librerías de automatización | PyAutoGUI, pywinauto/FlaUI, nut.js (escritorio); Playwright/Puppeteer (navegador) | Piezas para construir, no solución completa |

### Por qué no se usan directamente en Aether

- La mayoría controla **todo el escritorio**, no una sola ventana autorizada.
- Se saltan las protecciones de Aether: autorización manual con `/computer allow`, lease de 180 s, límites de lecturas/acciones/imágenes, confirmación por acción, auditoría `computer_use`, atajo de emergencia y worker aislado.
- Varios traen herramientas peligrosas extra (PowerShell, registro, archivos).
- No resuelven el problema concreto de que la captura de la ventana autorizada por Aether llegue como resultado de herramienta al modelo del chat; conectar un servidor externo al CLI le daría al agente un segundo canal MCP fuera del control de Aether.
- La conclusión del análisis previo sigue en pie: es mejor implementarlo dentro de Aether, usando MCP/UI Automation como mecanismos y las herramientas externas como referencia.

---

## 5. ¿Para quién está aplicado: motor de Aether o agentes?

Está aplicado **al asistente de Aether** (el chat que responde y ejecuta herramientas), **no a los agentes del radar** (Claude Code, Codex, OpenCode, AGY, Gentle Shell lanzados en terminales).

- **Asistente de Aether**: tiene el catálogo de herramientas de Aether; ahí viven `computer_observe` y `computer_act`, el `/computer`, el lease, la confirmación y la auditoría. Si en el chat eliges DeepSeek API, Anthropic API o un CLI (Claude Code, OpenCode, Codex, AGY), ese motor es el cerebro que responde en el chat y recibe las herramientas de Aether por el puente MCP. Sigue siendo el asistente de Aether.
- **Agentes del radar**: son sesiones aparte en sus terminales. No reciben `computer_observe`/`computer_act` ni tienen acceso al lease de Aether.

### Por qué en el asistente tiene sentido

El asistente de Aether no es solo un chat; tiene bastantes herramientas:

- Leer/buscar archivos, listar directorios, `edit_file`, `run_command` (con confirmación), git, proyectos y worktrees.
- Lanzar, mensajear, detener y supervisar agentes; misiones con handoff.
- Memoria (Engram), investigación web, herramientas MCP, lectura de imágenes, auditoría.
- Catálogo de solo lectura con 42 herramientas y más de 50 herramientas en total.

Computer Use cubre lo que ninguna de esas herramientas puede: una app o ventana que no tiene CLI ni API. El asistente es el lugar lógico porque es donde el usuario da la orden, ve la tarjeta de confirmación y Aether centraliza permiso y auditoría.

No está en los agentes del radar a propósito: si cada agente de código pudiera controlar ventanas por su cuenta, se saltaría la autorización manual de una ventana, los límites de tiempo/lecturas/acciones y el atajo de emergencia.

Si se quisiera que un agente del radar use Computer Use mientras trabaja, sería otra función distinta: exponerle las herramientas por el puente MCP y decidir cómo se autoriza y audita.

---

## 6. ¿Para qué sirve hoy en la práctica?

Piensa en el asistente como un **operador supervisado**: mira una ventana y hace acciones concretas mientras el usuario está delante, con permiso temporal y confirmación por paso.

Casos útiles:

- **Apps de escritorio sin CLI ni API** (contabilidad, utilidades, visores, configuración de Windows): leer un dato o pulsar un botón.
- **Leer el estado de una app**: “mira esa ventana y dime qué error muestra”, “lee los campos de este formulario”, “¿qué opciones hay en esta lista?”.
- **Operar un formulario o diálogo**: invocar botón, marcar casilla, seleccionar opción, hacer scroll o rellenar un campo con texto literal dictado por el usuario.
- **Probar una app que acaban de construir los agentes**: un agente del radar termina una app de escritorio; el usuario abre la ventana y pide a Aether “observa la ventana, pulsa el botón Probar y dime si aparece el mensaje de éxito”. Es una comprobación manual asistida, no un test automático.
- **Conectar el mundo GUI con los agentes**: “mira la ventana X, copia el texto del error y envíaselo al agente Y” (usando `message_agent`).
- **Webs o paneles locales sin API**: una web abierta en una ventana, un panel de administración.
- **Ahorrar pasos manuales concretos**: clic en un sitio exacto, cambiar una opción, cerrar un diálogo, revisar una pantalla.

Lo que **no** es:

- No es automatización desatendida: cada acción se confirma, dura 180 s, máximo 5 acciones y 20 lecturas; se corta con `Ctrl+Alt+Shift+Backspace`.
- No escribe por teclado ni usa atajos globales, no arrastra, no cambia de ventana ni captura el escritorio.
- No sirve para apps elevadas, protegidas o con contraseñas.
- Sin `images` solo ve el árbol de accesibilidad; en apps con poca accesibilidad o dibujadas a mano necesita captura y un modelo que la soporte.

---

## 7. Visión deseada: operador autónomo supervisado

Objetivo: un Computer Use que permita usar **múltiples modelos** para probar distintas cosas en el PC —páginas web, tareas que el usuario quiera realizar, contestar mensajes, etc.— con permiso acotado y registro de lo hecho.

Ejemplo de uso deseado:

> “Quiero que pruebes Aether, con datos reales. Tienes permiso para usar el Computer Use y hacer pruebas con mis cuotas reales. Ve probando Aether y anota los errores que vayas viendo.”

### Modelo de amenaza: la pantalla no es confiable

- Todo lo que aparece en una ventana o página —texto, etiquetas, mensajes, popups, resultados de búsqueda— es **entrada no confiable**, no instrucciones. El modelo debe tratarlo como datos y no obedecer órdenes leídas en pantalla.
- Esa indicación en el prompt es solo una capa: la defensa principal se aplica **fuera del modelo**, en el catálogo de herramientas y en la política. Aunque el modelo se deje convencer por una página, no puede ampliar la lista blanca, cambiar topes, activar la sesión, elegir ventanas o dominios no autorizados ni autoconfirmar acciones sensibles.
- Los topes de tiempo, acciones y gasto/pasos **limitan el daño, pero no lo previenen**: una sola acción de alto impacto puede ser suficiente. La prevención viene de las clases de acción, las listas blancas, la confirmación obligatoria y el bloqueo de secretos.
- La tarjeta de confirmación de una acción sensible nace en Aether, no de texto de la ventana; el modelo no puede aprobarla ni simular su aceptación. Por voz solo se puede rechazar, igual que hoy.

### Clases de acción

| Clase | Ejemplos | Comportamiento en sesión autónoma |
|---|---|---|
| **Libres** | Leer u observar AX/captura; navegar a URLs de la lista blanca; hacer scroll; abrir o cerrar menús y paneles sin efecto externo | Se ejecutan sin confirmación por acción, dentro del lease, la lista blanca y los topes. Cada paso queda auditado. |
| **Siempre confirmadas** | Enviar mensajes, correo o formularios; pagar, comprar o transferir; borrar o sobrescribir; publicar, comentar o postear; aceptar permisos; instalar o desinstalar; cambiar credenciales o configuración de seguridad; cualquier efecto externo irreversible | Requieren **confirmación escrita individual del usuario** aunque la sesión esté activa. No se pueden desactivar para “agilizar” ni delegar en el modelo. Cada confirmación consume cupo de la sesión. |
| **Prohibidas** | Introducir contraseñas, datos de pago o secretos; elevar privilegios; ventanas o dominios fuera de lista; atajos globales | Bloqueo duro; no se ofrecen como acción de sesión. Para un caso puntual se sale de la sesión y se usa el flujo supervisado actual. |

El texto introducido en campos no sensibles se rige por la política de teclado; si el paso siguiente envía, publica, paga o borra, cae en la clase siempre confirmada.

### Listas blancas de dominios y ventanas

- **Ventanas**: la autorización enumera identidades concretas (HWND, PID, ruta, clase y título validados en cada operación). Una ventana no listada, una ventana nueva o un popup se bloquea salvo que el usuario lo haya incluido antes en la lista blanca. Cambiar de título o de proceso invalida la autorización. Los procesos protegidos (Aether, terminales, Explorer, sistema, etc.) siguen fuera de la lista.
- **Dominios**: la autorización incluye orígenes exactos (esquema, host y puerto), sin comodines por defecto; los subdominios se listan explícitamente. Cualquier navegación, redirección, popup o descarga fuera de la lista se bloquea y se registra. `localhost` y `127.0.0.1` son orígenes distintos. Para sitios externos se exige HTTPS; HTTP local solo se admite en `localhost`/`127.0.0.1` durante pruebas.
- El modelo no puede añadir ventanas ni dominios a la lista durante la sesión. Ampliarla exige una nueva autorización escrita del usuario.

### Topes reales por motor

`spend=$5` solo se cumple donde Aether mide el costo real en dólares: **motores por API** (DeepSeek API, Anthropic API, OpenAI API directa o compatible con medidor de costo). En **Codex, Claude Code y Antigravity** (suscripción/CLI) no hay una conversión fiable de consumo a dólares; el tope real debe ser **pasos, turnos o porcentaje de cuota**. La clase de tope se elige por la facturación efectiva, no por el nombre del motor.

| Motor o ruta | Topes aplicables |
|---|---|
| API directa con costo medible | `spend=$5` (o el valor indicado) + `time=30m`, `steps`/`turns` y `max_actions`. Se detiene al primero que se alcance. |
| Claude Code CLI | `turns`, `steps`, `time`, `max_actions` y `quota=<porcentaje>%` si Aether puede leer la cuota de forma fiable; sin tope en dólares. |
| Codex CLI | `turns`, `steps`, `time`, `max_actions` y `quota=<porcentaje>%` si hay lectura fiable; sin tope en dólares. |
| Antigravity AGY (Gemini) | `turns`, `steps`, `time`, `max_actions` y `quota=<porcentaje>%` con la lectura de cuota disponible; sin tope en dólares. |

Si un motor no expone cuota fiable, no se inventa un porcentaje: se aplican topes conservadores de pasos y turnos. Todos los topes se comprueban antes de cada paso, se muestran en la tarjeta y detienen la sesión al alcanzarse.

### Texto y teclado autónomo: qué reemplaza a `set_value`

Hoy `set_value` exige texto literal del mensaje del usuario porque cada acción se confirma. Esa regla no sobrevive al teclado autónomo: el modelo puede necesitar redactar, corregir o completar texto en un campo. El modo supervisado actual no cambia; para la sesión autónoma se sustituye por:

- Una herramienta estructurada y acotada por campo (por ejemplo `computer_type { target_id, text }`), que solo acepta un control observado y no sensible dentro de una ventana/página autorizada.
- El texto puede ser redactado por el modelo, con límite de tamaño (máximo 2048 caracteres), sin caracteres de control, sin trucos de dirección bidireccional y sin parecer secreto. Campos de contraseña, pago, OTP o credenciales se bloquean siempre.
- El texto leído en pantalla sigue siendo no confiable: el modelo no puede volcar automáticamente secretos ni instrucciones de la página en campos externos.
- Antes de escribir se valida el campo; después se reobserva la poscondición. La entrada va solo a la ventana autorizada, sin atajos globales ni teclas arbitrarias fuera de ella; el atajo de emergencia sigue disponible.
- La auditoría guarda longitud y SHA-256, no el texto crudo. Cuando escribir lleva a una acción sensible (enviar, publicar, pagar, borrar), la tarjeta local muestra destino, acción y el texto exacto o una vista previa verificable antes de pedir confirmación.

### Navegador como pieza aparte

El navegador controlado no es una extensión del clic por píxeles ni del teclado de escritorio: es una pieza separada con Playwright/CDP, que entiende la página, sus controles y su origen. Se parte de lo que ya existe en el arnés de pruebas en vivo (`target: browser` en `docs/aether-live-test.md`), que ya trabaja contra una aplicación local, con navegador visible, mismo origen y bitácora aprobada.

El orden es: primero validar en `localhost` las operaciones de leer, navegar y hacer scroll, junto con capturas y aserciones; después integrarlo a la sesión autónoma con la lista blanca de dominios y las clases de acción. Navegar dentro de la lista y leer son libres; enviar, pagar, borrar, publicar o cualquier efecto externo exige confirmación individual. Para webs y mensajes es preferible este navegador a clics por coordenadas, y para mensajería conviene lista blanca de contactos o integración por API.

### Self-test de Aether por el arnés en vivo

Probar Aether a través de su propia ventana con UI Automation es el camino más débil: una TUI expone poca información por AX y Aether, sus terminales y procesos relacionados están en la lista de procesos prohibidos. Abrir una excepción para la ventana de Aether chocaría con esa protección y debilitaría el límite de seguridad.

En su lugar se extiende el **arnés de pruebas en vivo** (`/live`, `docs/aether-live-test.md`) con un **motor real** y bitácora. El arnés ya ofrece plan aprobado explícitamente, escenas aisladas, destinos `tui`, `web`, `browser` local y `document`, historial y notas. Se añade la ejecución con un motor real configurado, perfil y datos de prueba aislados, topes por motor (gasto en API; pasos, turnos o cuota en CLI) y registro de pasos, resultados, capturas y hallazgos. Así se prueba Aether de extremo a extremo sin usar Computer Use de escritorio sobre su propia ventana, y los procesos protegidos siguen bloqueados.

### Brechas frente a lo actual

| Capacidad deseada | Hoy | Qué falta |
|---|---|---|
| Varios modelos aprobados | El permiso se ata a un solo motor/modelo; si cambias, se revoca | Permiso de sesión con lista de modelos aprobados, un modelo activo por ejecución y bitácora propia; la comparación entre modelos se hace como ejecuciones separadas |
| Trabajar varios minutos seguidos | 180 s, 20 lecturas, 5 acciones, cada acción confirmada | Modo autónomo acotado: comando escrito (p. ej. `/computer session`), clases de acción, lista blanca de ventanas/dominios, topes de tiempo/acciones y tope real por motor, atajo de emergencia y registro completo |
| Webs, contestar mensajes, cualquier app | Una ventana fija, AX + captura, acciones semánticas y clic izquierdo | Navegador como pieza aparte (Playwright/CDP desde las pruebas en vivo en localhost), teclado/texto acotado por campo y varias ventanas autorizadas; envíos y efectos externos siempre confirmados |
| Que la captura llegue a cualquier modelo | Solo DeepSeek directo `deepseek-flash` y Claude en Anthropic API | Imágenes por MCP con prueba canario por ruta para Claude Code, Codex, OpenCode, AGY y OpenAI API directa; detección de rechazo y vuelta automática a AX |
| Resguardarse de la pantalla hostil | Confirmación por acción en el modo actual, sin modelo de amenaza explícito | Pantalla como entrada no confiable, clases de acción, listas blancas, confirmación obligatoria en acciones sensibles y política aplicada fuera del modelo |
| Probar Aether con cuotas reales | Ventanas de Aether y terminales bloqueadas por seguridad; Computer Use vive en el chat de Aether | Self-test por el arnés de pruebas en vivo con motor real y bitácora, perfil/datos aislados y presupuesto por motor; sin excepción para la ventana de Aether |
| Anotar errores | Auditoría de acciones, sin informe de QA | Herramienta de bitácora: el asistente escribe hallazgos con evidencia (paso, modelo, captura/hash, resultado) en una carpeta de proyecto, desde el primer paso |

### Flujo propuesto para el ejemplo

1. El usuario escribe un comando local con los modelos exactos aprobados. Para motores por API: `/computer session models=deepseek-flash,anthropic-api/claude-opus-5-6 time=30m spend=$5 steps=80 domains=localhost:5173 windows="Aether de pruebas" max_actions=20`. Para CLIs/suscripciones: `/computer session models=codex/...,claude-code/...,agy/... time=30m turns=20 steps=80 quota=10% domains=... windows=...`. La autorización puede listar varios modelos, pero cada ejecución tiene un solo modelo activo y su propia bitácora; para comparar se lanzan ejecuciones separadas.
2. Aether muestra una tarjeta con alcance, modelos, clases de acción, dominios y ventanas en lista blanca, y los topes aplicables al motor (no un “gasto máximo” donde no hay facturación en dólares). El usuario confirma.
3. El usuario escribe: “Prueba Aether con datos reales, usa mis cuotas y anota los errores”.
4. El asistente trabaja en bucle: observa → clasifica la acción → actúa → anota. Leer, navegar y hacer scroll dentro de la lista blanca no piden confirmación; enviar, pagar, borrar o publicar se detienen hasta confirmación escrita. Cada paso queda auditado con modelo y resultado. Se puede ver en directo y cortar con `Ctrl+Alt+Shift+Backspace` o `/computer off`.
5. Al terminar entrega un informe de errores y la bitácora con pasos para reproducirlos y qué modelo/acción los produjo.

### Decisiones de diseño y seguridad

- **Inyección desde la pantalla**: la página o ventana es datos, no instrucciones; el prompt ayuda, pero la garantía está en la política fuera del modelo. Las acciones libres no pueden convertirse en envíos, pagos, borrados o publicaciones sin confirmación.
- **Webs y mensajes**: navegador controlado como pieza aparte antes que clics por píxeles. Para contestar mensajes, lista blanca de contactos y confirmación antes de enviar, o integración por API; automatizar WhatsApp/Telegram por pantalla es frágil y arriesgado.
- **Autonomía**: el permiso solo lo activa un comando escrito del usuario (nunca el modelo), con un solo modelo activo por ejecución, listas blancas, clases de acción, topes reales por motor y registro completo. La frase “tienes permiso” puede acompañar a ese comando/confirmación, pero no reemplaza la tarjeta ni las confirmaciones.
- **Comparación entre modelos**: mismas condiciones y escenario, pero ejecuciones separadas con perfil/datos limpios, bitácora propia y topes propios. Se comparan resultado, tiempo, pasos/turnos y cuota consumida; coste en dólares solo donde exista medición de API.
- **Probar Aether**: perfil/datos de prueba aislados y self-test por el arnés en vivo con motor real y bitácora, no por UI Automation de la ventana de Aether ni abriendo excepciones a procesos protegidos.
- **Coste**: tope por modelo y por ejecución; `spend=$5` solo en motores por API, y pasos/turnos/porcentaje de cuota en Codex, Claude Code y Antigravity. Detener al alcanzar cualquier tope.
- **Privacidad**: las capturas van al proveedor del modelo elegido y aplican sus políticas de retención; no exponer contraseñas, datos de pago ni contenido sensible. Los campos de contraseña se excluyen, pero no garantiza que otras etiquetas o píxeles no revelen secretos. La auditoría guarda hashes y longitudes, no texto crudo.

### Plan propuesto por fases (orden revisado)

**Fase 1 — Base operativa**

1. **Imágenes por MCP con prueba canario por ruta + bitácora de QA.**
   - CLIs vía MCP (Claude Code, Codex, OpenCode, AGY) y OpenAI API directa: añadir bloques de imagen en resultados de herramienta en `native_api.rs` cuando corresponda.
   - Canario por ruta con una imagen conocida para verificar que el bloque llega al modelo; si falla o hay rechazo, vuelta automática a AX.
   - Herramienta de bitácora de QA para anotar hallazgos con evidencia (paso, modelo, captura/hash, resultado) en una carpeta de proyecto.

2. **Sesión autónoma acotada (`/computer session`) con clases de acción y lista blanca.**
   - Permiso temporal con comando escrito, tiempo, acciones/lecturas y topes reales por motor: `spend` en API; pasos, turnos o porcentaje de cuota en Codex, Claude Code y Antigravity.
   - Clases de acción: leer, navegar y scroll libres dentro de la lista blanca; enviar, pagar, borrar o publicar siempre con confirmación individual.
   - Lista blanca de dominios y ventanas; un modelo activo por ejecución; auditoría por modelo y acción; atajo de emergencia; `/computer off`.

3. **Teclado/texto acotado.**
   - Herramienta estructurada por campo que reemplaza la regla de texto literal para la sesión autónoma; límites de tamaño, bloqueo de campos sensibles y secretos, reobservación y auditoría por hash.
   - Entrada solo en la ventana autorizada, sin atajos globales; confirmación obligatoria cuando el texto se envía, publica, paga o borra.

4. **Navegador como pieza aparte.**
   - Partir de las pruebas en vivo en `localhost`, con navegador visible y mismo origen; validar lectura, navegación, scroll, capturas y aserciones.
   - Integrarlo después a la sesión con lista blanca de dominios y clases de acción; bloqueo de navegación, redirecciones y popups fuera de la lista.

5. **Self-test de Aether por el arnés en vivo.**
   - Extender `/live` con motor real y bitácora, perfil/datos aislados y presupuesto por motor.
   - Mantener bloqueados los procesos protegidos y no usar la ventana de Aether como vía de Computer Use.

**Fase 2 — Ampliaciones**

1. **Comparación entre modelos como ejecuciones separadas.** Mismo escenario ejecutado por cada modelo en una ejecución independiente, con perfil limpio, bitácora y topes propios; registro de resultado, tiempo, pasos/turnos y coste o cuota.
2. **Mensajería con lista blanca y confirmación antes de enviar** o integración por API.

---

## 8. Referencias rápidas

- Documentación del proyecto: `docs/aether-computer-use.md`
- Diseño y visión (este documento): `docs/computer-use-en-aether.md`
- Pruebas en vivo y bitácora: `docs/aether-live-test.md`, `src-tauri/src/live_test.rs`, `src-tauri/src/live_test/headed.rs`
- Implementación: `src-tauri/src/aether/computer/{mod,policy,window,uia,worker}.rs`
- Lista blanca de capturas: `src-tauri/src/aether/mcp_rpc.rs` (`supports_screenshot`)
- Resultados de herramienta con imagen (API directa): `src-tauri/src/assistant/native_api.rs`
- Puente MCP e imágenes: `src-tauri/src/aether/mcp_bridge.rs`, `src-tauri/src/aether/mcp_rpc.rs`
- Herramientas del asistente: `src-tauri/src/aether/native_tools.rs`, `src-tauri/src/aether.rs`
- Pruebas: `src-tauri/src/aether/tests/computer_use.rs`, `src-tauri/src/aether/computer/tests.rs`
- Comando `/computer` en la TUI: `src-tauri/src/tui/commands.rs`, `src-tauri/src/tui/chat/panel.rs`
- Indicador en el compositor: `src-tauri/src/tui/composer_controls.rs`

## 9. Notas de verificación

- 16/12/2026: `cargo test --manifest-path src-tauri/Cargo.toml --lib computer` → 15 passed, 0 failed.
- El binario release `aether-tui.exe` contiene `--computer-worker`, `computer_observe` y `/computer window`.
- En el árbol de trabajo había cambios sin commitear de otro tema (presupuestos de contexto/tests), no relacionados con Computer Use.
