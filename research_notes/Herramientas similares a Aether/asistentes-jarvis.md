# Asistentes "Jarvis" residentes y agentes de computer-use: panorama para Aether (noviembre 2026)

## 1. ¿Qué asistentes "Jarvis" de código abierto existen y en qué estado están?

### Takeaway

El ecosistema abierto está partido en dos: infraestructura madura y mantenida (Open Interpreter, Khoj, Open WebUI, LocalAI, Home Assistant Assist) y una capa de proyectos "Jarvis" de escritorio que en su mayoría son demos personales de un solo autor. **open-jarvis/OpenJarvis** es el más completo de estos últimos, pero orquesta agentes propios; solo **Dodaios** (antes "Personal Jarvis") combina presencia visual, voz y orquestación de agentes de código externos.

### Cited Findings

- **Microsoft JARVIS / HuggingGPT** es un proyecto de investigación (MIT): un LLM actúa como controlador que planifica y despacha tareas a modelos expertos. El repositorio sigue público pero sin actividad: último push el 29 de julio de 2025 — [github.com/microsoft/JARVIS](https://github.com/microsoft/JARVIS). Nunca se distribuyó como producto de escritorio.
- **Open Interpreter** mantiene una app de escritorio open source para macOS, Windows y Linux, con voz que puede funcionar offline y un modelo de aprobaciones antes de ejecutar código; el modo de ejecución local es el eje del producto — [openinterpreter.com/docs/desktop](https://www.openinterpreter.com/docs/desktop), [repositorio](https://github.com/OpenInterpreter/open-interpreter). Es el proyecto abierto con arquitectura de permisos más explícita y con más uso real documentado.
- **Leon** (MIT) sigue vivo pero en reescritura: la versión 2.0 se distribuyó como *dev preview* en marzo de 2026, con lo que la rama estable 1.x quedó congelada — [github.com/leon-ai/leon](https://github.com/leon-ai/leon).
- **Khoj** (AGPL-3.0) es el caso más claro de "open source que sobrevive a su producto comercial": Khoj Cloud cerró el 15 de abril de 2026 y el equipo se reorientó a Open Paper/Pipali, mientras el código self-hosted permanece — [github.com/khoj-ai/khoj](https://github.com/khoj-ai/khoj).
- **Open WebUI** usa una licencia BSD-3 modificada con cláusula de marca que obliga a conservar la atribución por encima de 50 usuarios; es interfaz sobre modelos locales/remotos, no un asistente residente — [docs.openwebui.com](https://docs.openwebui.com/).
- **AnythingLLM** (MIT) se distribuye como app de escritorio y contenedor Docker para RAG sobre documentos; **LocalAI** (MIT) añadió agentes y soporte MCP en su núcleo desde la 4.0 — [anythingllm.com](https://anythingllm.com/), [localai.io](https://localai.io/).
- **Home Assistant Assist** resolvió el problema de contexto con un modelo distinto al de los agentes de escritorio: no se expone "el sistema", se expone una lista explícita de entidades autorizadas, y el pipeline de voz puede correr entero en local — [home-assistant.io/voice_control](https://www.home-assistant.io/voice_control/).
- **open-jarvis/OpenJarvis** (Apache 2.0) es la excepción más ambiciosa: ocho agentes integrados en tres modos de ejecución (bajo demanda, programado y **continuo**), presets de arranque (`morning-digest`, `deep-research`, `code-assistant`, `scheduled-monitor`) y despliegue en escritorio o Docker — [github.com/open-jarvis/OpenJarvis](https://github.com/open-jarvis/OpenJarvis). Su propia documentación admite el agujero: `shell_exec` corre comandos arbitrarios como el usuario, "sin allowlist, sin denylist y sin sandbox salvo que se active uno", y las herramientas vienen vacías por defecto — [docs/user-guide/system-access.md](https://github.com/open-jarvis/OpenJarvis/blob/main/docs/user-guide/system-access.md).
- El resto de proyectos "Jarvis" de escritorio encontrados son repositorios personales de alcance limitado: **Open.Jarvis** (máquina de estados de runtime), **isair/jarvis**, **bertrandmbanwi/Jarvis** (HUD tipo arc reactor), **hzaid01/Jarvis** (`ArcReactor.jsx`) y **Dodaios/Personal Jarvis** — [github.com/Dodaios/Dodaios](https://github.com/Dodaios/Dodaios).
- **Dodaios** es Apache 2.0, corre en local, acepta frase de activación y dictado, y lanza **Claude Code, Codex y OpenCode en paralelo** con memoria persistente por agente. Su interfaz no es un chat: es un espacio navegable ("Verse") con la entidad dentro — [github.com/Dodaios/Dodaios](https://github.com/Dodaios/Dodaios).
- Ninguno de los proyectos revisados documenta un modelo de mundo del sistema operativo (qué agente corre, qué archivo tocó, qué herramienta falló) como artefacto de primera clase; lo más cercano es el estado de runtime y la lista de agentes activos de Dodaios.

### Inferences

- La categoría "Jarvis open source" tiene mucha oferta nominal y poca sustancia: la mayoría son UIs de voz sobre una API, no asistentes con contexto propio.
- La infraestructura ya resuelta y reutilizable es la de *inferencia local* (Ollama/llama.cpp/LocalAI), *RAG* (AnythingLLM, Khoj) y *control de dispositivos* (Home Assistant). Lo que falta —y es exactamente el hueco de Aether— es la capa de *observación y orquestación de agentes de código*.
- El patrón de Home Assistant (exponer entidades, no el mundo) es la alternativa más barata y auditable al screenshot-loop, y encaja mejor con un producto que ya sabe qué agentes existen.
- Que Dodaios sea el único con orquestación multi-agente sugiere que el foso de Aether no es "hablarle a la computadora" sino el modelo de mundo y la observación pasiva sin proxies.

### Gaps

- No hay métricas de adopción (estrellas, descargas, issues activos) para la mayoría de los repos "Jarvis"; el juicio de "demo personal" se basa en el alcance del código y la ausencia de releases, no en datos de uso.
- No encontré benchmarks públicos de latencia, precisión de intención ni tasa de éxito por tarea para ningún asistente abierto de escritorio.
- Se desconoce si Dodaios tiene usuarios fuera del autor o una hoja de ruta publicada; su madurez está sin verificar por terceros.

## 2. Panorama comercial: qué sigue vivo, qué pivotó y qué está muerto (noviembre 2026)

### Takeaway

La ola de hardware dedicado fracasó y sus empresas murieron o pivotaron a software; las grandes plataformas siguen vivas pero **retrocedieron** en integración de IA durante 2026; y los agentes de computer-use se consolidaron dentro de suites existentes (OpenAI, Anthropic, Google, Meta) en lugar de como productos independientes.

### Cited Findings

#### Tabla de estado

| Producto | Categoría | Estado (nov 2026) | Evidencia |
|---|---|---|---|
| Humane AI Pin | Asistente wearable | **Muerto** (feb 2025) | HP compró activos por US$116M; el dispositivo se discontinuó — [HP](https://www.hp.com/us-en/newsroom/press-releases/2025/hp-accelerates-ai-software-investments-to-transform-the-future-of-work.html) |
| Rabbit R1 | Hardware + asistente | **Pivotado** (22 sep 2026) | Fabricación del R1 detenida; el producto pasa a ser el software OS3 — [The Verge](https://www.theverge.com/ai-artificial-intelligence/999094/rabbit-ai-agent-os3), [WIRED](https://www.wired.com/story/rabbit-r1-os3-jesse-lyu/) |
| Dot (New Computer) | Wearable/app | **Muerto** (5 oct 2025) | Aviso de cierre en [new.computer](https://new.computer/) |
| Limitless Pendant | Wearable con memoria | **Adquirido y discontinuado** | Meta; ventas hasta el 5 dic 2025 — [limitless.ai](https://www.limitless.ai/) |
| Rewind | Captura de pantalla local | **Muerto como producto** (19 dic 2025) | Captura desactivada — [rewind.ai](https://www.rewind.ai/) |
| Friend | Wearable conversacional | **Vivo** (Friend 2.0, US$249) | [friend.com](https://friend.com/) |
| Khoj Cloud | Asistente personal | **Cerrado** (15 abr 2026) | [github.com/khoj-ai/khoj](https://github.com/khoj-ai/khoj) |
| Windows Recall | Memoria del SO | **Vivo**, opt-in y local | [Microsoft Learn](https://learn.microsoft.com/en-us/windows/client-management/manage-recall), [privacidad](https://support.microsoft.com/windows/d404f672-7647-41e5-886c-a3c59680af15) |
| Copilot en Windows | Asistente de plataforma | **Vivo con recortes** (ene–mar 2026) | Puntos de entrada retirados de Notepad, Fotos, Widgets y Recortes — [TechCrunch](https://techcrunch.com/2026/03/20/microsoft-rolls-back-some-of-its-copilot-ai-bloat-on-windows/) |
| ChatGPT agent / Operator | Computer-use | **Vivo**; Operator absorbido en "agent" | [OpenAI Help](https://help.openai.com/en/articles/11752874-agent) |
| Project Mariner | Computer-use (navegador) | **Cerrado** (4 may 2026) | [labs.google/mariner](https://labs.google/mariner) |
| Claude Cowork + computer use | Computer-use | **Vivo** | [soporte de Anthropic](https://support.claude.com/en/articles/14128542) |
| Manus 2.0 / Cue | Agente autónomo | **Vivo** | [manus.im](https://manus.im/blog/introducing-manus-2-0) |
| Meta Muse | Agente personal | **Vivo** (sep 2026) | [about.fb.com](https://about.fb.com/news/2026/09/introducing-muse-personal-ai-agent) |
| Apple Siri + App Intents | Asistente del SO | **En desarrollo** (preview 27.3, 3 nov 2026) | [Apple Developer](https://developer.apple.com/news/?id=gdk2umrf) |
| Vellum | Asistente con memoria | **Vivo** | [vellum.ai/docs](https://vellum.ai/docs) |
| Dodaios | Asistente open source | **Vivo** | [github.com/Dodaios/Dodaios](https://github.com/Dodaios/Dodaios) |

- **Humane**: el AI Pin se apagó con la operación; lo que HP compró fue la plataforma Cosmos, 300+ patentes y el equipo, no el negocio del dispositivo. Los fundadores pasaron a liderar HP IQ — [HP](https://www.hp.com/us-en/newsroom/press-releases/2025/hp-accelerates-ai-software-investments-to-transform-the-future-of-work.html).
- **Rabbit**: el R1 dejó de fabricarse y la empresa se reposicionó como software. OS3 corre en la nube pero ejecuta en local sobre Windows, Mac y Linux, admite hasta cinco equipos por cuenta, permite traer modelos propios y conserva chats y memorias en servidores de Rabbit — [The Verge](https://www.theverge.com/ai-artificial-intelligence/999094/rabbit-ai-agent-os3).
- **Microsoft**: en enero de 2026 se reportó una reevaluación de la estrategia de IA en Windows 11, con reducción de integraciones de Copilot y revisión de Recall — [Windows Central, 30 ene 2026](https://www.windowscentral.com/microsoft/windows-11/microsoft-is-reevaluating-its-ai-efforts-on-windows-11-plans-to-reduce-copilot-integrations-and-evolve-recall). En marzo se hizo oficial el recorte de puntos de entrada en apps del sistema — [TechCrunch, 20 mar 2026](https://techcrunch.com/2026/03/20/microsoft-rolls-back-some-of-its-copilot-ai-bloat-on-windows/).
- **Recall** sobrevivió al escándalo porque cambió el diseño: opt-in por usuario, snapshots analizados y almacenados en local, filtros por app y sitio, límite de retención configurable (30/60/90/180 días) y exportación autenticada con Windows Hello — [Microsoft Learn](https://learn.microsoft.com/en-us/windows/client-management/manage-recall).
- **Copilot Vision** es visión de mínimo privilegio: la sesión la inicia el usuario, se comparten como máximo dos apps o ventanas, el asistente ve pero **no hace clic, no escribe ni desplaza**, y el contexto se limita a la sesión activa (los datos se conservan hasta 47 h y no se reutilizan entre chats). Es el contrario conceptual de un agente residente — [soporte de Microsoft](https://support.microsoft.com/en-us/microsoft-copilot/using-copilot-vision-with-microsoft-copilot).
- **OpenAI** integró Operator en "ChatGPT agent": hay *takeover mode* (el usuario retoma el control) y pausa obligatoria ante inicios de sesión o datos sensibles — [OpenAI Help](https://help.openai.com/en/articles/11752874-agent).
- **Anthropic**: computer use en Claude exige permiso por aplicación, mantiene una lista negra de apps y **no** ofrece sandbox — el aislamiento es responsabilidad del usuario — [soporte de Anthropic](https://support.claude.com/en/articles/14128542).
- **Meta Muse** (sep 2026) ejecuta en una VM segura y pide confirmación antes de actuar — [about.fb.com](https://about.fb.com/news/2026/09/introducing-muse-personal-ai-agent).
- **Manus 2.0 / Cue** va más lejos en la fantasía del "empleado digital": corre en su propio computador y tiene email, teléfono y billetera propios — [manus.im](https://manus.im/blog/introducing-manus-2-0).
- **Apple** abre App Intents a Siri AI en la preview 27.3 (3 nov 2026): el asistente del sistema pasa a poder ejecutar acciones de apps concretas, no a controlar la pantalla — [Apple Developer](https://developer.apple.com/news/?id=gdk2umrf).
- **Project Mariner**, el agente de navegador de Google, cerró el 4 de mayo de 2026 — [labs.google/mariner](https://labs.google/mariner).

### Inferences

- El mercado castigó dos cosas distintas e igual de letales: hardware que exige un objeto nuevo (Humane, Rabbit, Dot, Limitless) y software que se impone sin consentimiento (Copilot en Windows). Aether no comete ninguna de las dos, pero hereda la carga de prueba de ambas.
- La supervivencia de Recall no vino de mejorar la IA sino de **mover el control al usuario**: opt-in, local, filtros, retención y export. Es el patrón de confianza que sí funciona.
- La consolidación en suites (Operator→ChatGPT agent, Cowork→Claude) indica que el agente de computer-use no es un producto vendible por separado; el valor está en la capa de orquestación y observación, que es donde Aether compite.
- Que Mariner y el hardware dedicado hayan muerto en el mismo año sugiere que "agente que navega por ti" y "gadget que te acompaña" eran promesas con más demo que uso repetido.

### Gaps

- No hay cifras públicas de usuarios activos, retención o ingresos para Manus, Genspark, Meta Muse, Vellum, Ambi ni Project SKY; solo material de vendor.
- La información sobre **Ambi** y **Project SKY** es demasiado escasa para afirmar nada con solidez: no encontré revisión independiente, precio ni disponibilidad verificable. Se excluyen de la tabla a propósito.
- No pude verificar con fuente primaria las condiciones exactas del cierre de Project Mariner (solo la página oficial de labs.google, sin nota de prensa).
- No hay datos de cuánto del "pullback" de Copilot fue por presión de usuarios y cuánto por métricas internas de uso; las fuentes son reportes de prensa, no comunicados.

## 3. ¿Cómo se representa la presencia de un asistente residente?

### Takeaway

Los productos con presencia memorable no usan "chat con avatar": usan un **objeto persistente con estados legibles** (orbe, puck, nave, reactor) y reservan el texto para el detalle. La presencia funciona cuando comunica *qué está haciendo* sin exigir atención, y fracasa cuando es solo decoración animada.

### Cited Findings

- **Open.Jarvis** (dmrr35) define su presencia como una máquina de estados explícita: `BOOTING`, `STANDBY`, `LISTENING`, `PROCESSING`, `EXECUTING`, `SPEAKING`, `ERROR`, `OFFLINE`, acompañada de un "command stream" estructurado para la UI y los diagnósticos. El estado es el contrato entre el sistema y el usuario, no un efecto visual — [github.com/dmrr35/Open.Jarvis](https://github.com/dmrr35/Open.Jarvis).
- **Surajmatole/AI-Jarvis-Assistant** usa el mismo vocabulario en una UI CustomTkinter con un robot animado: `Waiting`, `Listening`, `Processing`, `Speaking`, `Executing` — [github.com/Surajmatole/AI-Jarvis-Assistant](https://github.com/Surajmatole/AI-Jarvis-Assistant).
- **hzaid01/Jarvis** implementa la presencia como un `ArcReactor.jsx`: un reactor que cambia de intensidad y color según la actividad — [github.com/hzaid01/Jarvis](https://github.com/hzaid01/Jarvis).
- **bertrandmbanwi/Jarvis** describe su HUD como "un arc reactor que se resuelve en un orbe de partículas", es decir, una metáfora espacial que se transforma con el estado — [github.com/bertrandmbanwi/Jarvis](https://github.com/bertrandmbanwi/Jarvis).
- **Dodaios** organiza la presencia como un espacio navegable ("Verse") con una nave y los agentes como tripulación; el estado del sistema se lee en la posición y el movimiento de los elementos, no en un panel — [github.com/Dodaios/Dodaios](https://github.com/Dodaios/Dodaios).
- **Friend 2.0** es el ejemplo comercial más puro: un puck que brilla y habla, sin pantalla ni chat. Su presencia es un objeto físico con un único canal de salida — [friend.com](https://friend.com/).
- **Humane AI Pin** usaba un proyector láser sobre la palma como superficie de salida en lugar de una pantalla; el producto se discontinuó en 2025 (se cita como lección de diseño, no como referencia viva) — [HP](https://www.hp.com/us-en/newsroom/press-releases/2025/hp-accelerates-ai-software-investments-to-transform-the-future-of-work.html).
- **Recall** es el mejor ejemplo de presencia de bajo coste basada en convención del SO: un icono en la bandeja del sistema indica en todo momento si se están guardando snapshots, y el usuario pausa o reanuda desde ahí — [soporte de Microsoft](https://support.microsoft.com/windows/d404f672-7647-41e5-886c-a3c59680af15).
- Aether va en la dirección opuesta a la barra de estado: una pantalla propia (`data-view="aether"`) con un universo pixel-art donde la entidad reside y los agentes orbitan (README del proyecto).

### Inferences

- Una presencia útil necesita tres cosas y no más: **un lugar estable** (donde siempre está), **un estado legible a distancia** (sin leer texto) y **una transición honesta** (si está pensando, se ve que está pensando).
- El error de Humane no fue el proyector sino la superficie: la presencia exige un soporte que el usuario ya mire. La pantalla del escritorio es ese soporte; la palma no.
- La metáfora espacial (Verse, galaxia, órbitas) escala mejor que el avatar único cuando hay varios agentes: la posición relativa comunica jerarquía y paralelismo sin una lista.
- El chat sigue siendo necesario para el detalle, pero como *panel secundario*; cuando el chat es la presencia, el producto se percibe como "otra ventana de ChatGPT".

### Gaps

- No hay estudios de usabilidad comparando presencia espacial vs. barra de estado para asistentes de escritorio; la afirmación de que la primera reduce interrupciones es inferencia, no medición.
- Se desconoce cuánto del atractivo de Friend 2.0 es presencia y cuánto novedad; no hay datos de uso a largo plazo.
- No encontré especificaciones de accesibilidad (lectores de pantalla, contraste, reducción de movimiento) en ninguno de los proyectos "Jarvis" revisados, incluido Dodaios.

## 4. ¿Cómo obtiene un asistente contexto del escritorio sin convertirse en un riesgo?

### Takeaway

Hay tres formas de obtener contexto y solo una es barata: **capturar la pantalla** (Recall; Copilot Vision en versión acotada), **consultar APIs o el árbol de accesibilidad del SO** (App Intents, Home Assistant) y **observar artefactos que ya existen** (logs, JSONL, hooks). Aether usa la tercera; la evidencia disponible dice que es la que mejor relación contexto/riesgo/coste tiene para agentes de código.

### Cited Findings

- **Recall** guarda snapshots periódicos de la pantalla, los analiza con OCR local y los indexa semánticamente; nada sale del dispositivo y el usuario puede filtrar apps y sitios, pausar, borrar o exportar — [Microsoft Learn](https://learn.microsoft.com/en-us/windows/client-management/manage-recall).
- **Copilot Vision** no observa de forma continua: el usuario comparte una o dos apps durante una conversación de voz, el asistente las ve pero no hace clic, escribe ni desplaza, y el contexto muere al terminar la sesión — [soporte de Microsoft](https://support.microsoft.com/en-us/microsoft-copilot/using-copilot-vision-with-microsoft-copilot). Es el diseño de mínimo privilegio aplicado a la visión.
- **El coste de contexto no es neutro**: leer el árbol de accesibilidad cuesta decenas o cientos de tokens, mientras que una captura de pantalla procesada como imagen cuesta del orden de 1.200–5.000 tokens. El árbol es más barato, más preciso para acciones y más fácil de redactar — [análisis de zylos.ai](https://zylos.ai/research/2026-07-16-desktop-agent-uis-ambient-computing).
- **Microsoft Agent Workspace** aísla al agente en una sesión de Escritorio Remoto hija, con una cuenta de bajos privilegios y desactivado por defecto: el agente no ve el escritorio real del usuario — [análisis de zylos.ai](https://zylos.ai/research/2026-07-16-desktop-agent-uis-ambient-computing).
- **Home Assistant** evita el problema de raíz: el asistente no "ve" la casa, recibe una lista de entidades expuestas explícitamente y solo puede actuar sobre ellas — [home-assistant.io/voice_control](https://www.home-assistant.io/voice_control/).
- **Aether** observa sin proxies: hooks HTTP locales y transcripciones JSONL de Claude Code, detección pasiva en disco de Codex y Antigravity, API de sesión de OpenCode y archivos JSONL de Gentle Shell (README del proyecto). El coste marginal de contexto es casi cero porque los artefactos ya existen.
- El riesgo de la captura indiscriminada no es teórico: **EchoLeak (CVE-2025-32711)** demostró exfiltración zero-click en Microsoft 365 Copilot, y en abril de 2026 se publicó "TotalRecall Reloaded", una prueba de concepto que reconstruye datos sensibles a partir de snapshots de Recall — [NVD](https://nvd.nist.gov/vuln/detail/CVE-2025-32711), [análisis de zylos.ai](https://zylos.ai/research/2026-07-16-desktop-agent-uis-ambient-computing).
- La obligación de transparencia de la **EU AI Act (art. 50)** se aplica desde el 2 de agosto de 2026: un sistema que interactúa con personas debe declararse como IA — [artificialintelligenceact.eu](https://artificialintelligenceact.eu/article/50/).

### Inferences

- Para un orquestador de agentes de código, la captura de pantalla es la peor opción: cara, ruidosa y con el mayor radio de exposición. Los JSONL y hooks no solo son más baratos, son *la fuente de verdad* de lo que el agente hizo.
- El principio de Home Assistant (exponer entidades, no el mundo) es trasladable a Aether: exponer "agentes, workspaces, alertas y cuotas" como entidades con nombre, en lugar de dar al modelo acceso al filesystem.
- La combinación ganadora es **observación pasiva + acciones explícitas**: el asistente sabe mucho porque lee artefactos, y hace poco porque cada acción pasa por una herramienta acotada.
- El diseño de Copilot Vision (una o dos apps, sin clic, sin memoria) muestra que se puede tener visión útil sin vigilancia continua; es el modelo a copiar si Aether alguna vez añade contexto visual.

### Gaps

- No hay medición pública del ahorro real de tokens entre árbol de accesibilidad y screenshot en un flujo de trabajo completo; las cifras citadas son estimaciones de un análisis, no un benchmark reproducible.
- Se desconoce si Aether puede leer el árbol de accesibilidad de Windows de forma fiable para apps Electron (VS Code, terminales), que es justo su dominio.
- No encontré evidencia de que los hooks de Claude Code o los JSONL de Codex sean estables entre versiones; el riesgo de rotura del modelo de mundo no está documentado por los proveedores.
- La aplicación real de la EU AI Act a un asistente local de un solo usuario no está aclarada en fuentes primarias; la obligación está citada, su alcance práctico no.

## 5. ¿Qué límites de autonomía y patrones de consentimiento usan los productos vivos?

### Takeaway

Ningún producto serio confía la autorización al LLM. Los patrones que se repiten son: **permiso por app o por acción**, **interrupción obligatoria en puntos sensibles**, **aislamiento de la sesión** y **registro auditable**. Aether ya tiene los cuatro, y su combinación de frase de seguridad no delegable al modelo es más estricta que la de la mayoría.

### Cited Findings

- **Claude computer use**: permiso por aplicación antes de actuar, lista negra de apps y ausencia de sandbox; la documentación advierte explícitamente que el aislamiento corre por cuenta del usuario — [soporte de Anthropic](https://support.claude.com/en/articles/14128542).
- **ChatGPT agent**: *takeover mode* para que el usuario retome el control, y pausa obligatoria cuando el agente llega a un inicio de sesión o a un dato sensible — [OpenAI Help](https://help.openai.com/en/articles/11752874-agent).
- **Microsoft Agent Workspace**: sesión aislada en un escritorio remoto hijo, cuenta de bajos privilegios y función desactivada por defecto — [análisis de zylos.ai](https://zylos.ai/research/2026-07-16-desktop-agent-uis-ambient-computing).
- **Dodaios** clasifica cada acción en cuatro clases — `safe`, `monitor`, `ask`, `block` — y aplica la política antes de ejecutar, no después — [github.com/Dodaios/Dodaios](https://github.com/Dodaios/Dodaios).
- **Open Interpreter** ejecuta en sandbox y pide aprobación antes de correr código fuera de él; el modo de ejecución es una decisión de configuración visible, no un flag oculto — [openinterpreter.com/docs/desktop](https://www.openinterpreter.com/docs/desktop).
- Varios proyectos "Jarvis" evitan el shell libre y exponen un **conjunto cerrado de comandos**: Surajmatole permite lanzar una lista fija de apps (VS Code, Chrome, Notepad, Explorador) y exige confirmación para apagar o reiniciar el equipo — [github.com/Surajmatole/AI-Jarvis-Assistant](https://github.com/Surajmatole/AI-Jarvis-Assistant).
- **La coherencia de las confirmaciones es el punto débil incluso en proyectos serios**: en OpenJarvis `shell_exec`, `git_commit` y `agent_kill` están marcados `requires_confirmation`, pero el comportamiento depende del punto de entrada — en `jarvis chat` pregunta, mientras que **en la app de escritorio y el servidor HTTP auto-aprueba** — [docs/user-guide/system-access.md](https://github.com/open-jarvis/OpenJarvis/blob/main/docs/user-guide/system-access.md).
- **Aether**: máximo 6 pasos de herramientas por turno, interruptor maestro y permisos granulares desactivados por defecto, confirmaciones sí/no evaluadas en Rust (nunca por el LLM), frase literal `AUTORIZO PELIGRO` para acciones críticas que **no puede autorizarse por voz**, bloqueo de `.env`, credenciales y claves SSH, y auditoría en SQLite (README del proyecto).
- **Meta Muse** pide confirmación antes de ejecutar y corre en una VM segura — [about.fb.com](https://about.fb.com/news/2026/09/introducing-muse-personal-ai-agent).
- **Manus/Cue** operan con identidad propia (email, teléfono, billetera y computador), lo que traslada el riesgo de "la máquina del usuario" a "la identidad del agente" — [manus.im](https://manus.im/blog/introducing-manus-2-0).

### Inferences

- La autorización fiable tiene que vivir fuera del modelo. Cualquier diseño donde el LLM "decide si es peligroso" es una vulnerabilidad de prompt injection con pasos extra.
- La política de confirmación debe aplicarse en el **ejecutor de herramientas**, no en la capa de UI. El caso de OpenJarvis (la misma herramienta pregunta en CLI y auto-aprueba en escritorio) muestra que si la política depende del punto de entrada, el escritorio —justo la superficie de un asistente residente— es el camino menos protegido.
- El permiso por app es la granularidad mínima viable en escritorio; el permiso por acción es el techo de usabilidad. Aether está en el punto medio correcto con acciones nombradas + confirmación.
- La frase literal para acciones críticas es una buena solución de fricción asimétrica: casi nunca se necesita, y cuando se necesita no se puede automatizar ni dictar por voz.
- El aislamiento (VM, sesión hija, sandbox) y la auditabilidad (log inmutable) son complementarios, no alternativos: uno limita el daño, el otro lo hace reconstruible.
- La deuda de Aether no es de permisos sino de *presentación*: seis pasos y un interruptor maestro son correctos, pero el usuario necesita ver el presupuesto restante y el motivo de cada bloqueo en el momento, no en un log.

### Gaps

- No hay evidencia empírica de que los usuarios comprendan la diferencia entre `ask`, `monitor` y `block`; Dodaios no publica estudios de comprensión.
- Se desconoce la tasa real de aprobaciones rutinarias ("prompt fatigue") en Claude Cowork o ChatGPT agent; sin ese dato no se puede calibrar cuántas confirmaciones son demasiadas.
- No encontré auditoría independiente de seguridad de ningún asistente residente de escritorio, ni de Aether ni de Dodaios.

## 6. ¿Qué lecciones de producto y UX aplican a Aether?

### Takeaway

La literatura sobre agentes ambientales converge en un punto: **el valor está en interrumpir poco y bien**. Notificar es caro (minutos de recuperación), preguntar es más caro y revisar es lo más barato. Un asistente residente debe ganarse la interrupción con relevancia, no con volumen.

### Cited Findings

- El estudio de proactividad presentado en **CHI 2025** encontró que la proactividad útil depende de la relevancia percibida y del control del usuario sobre el momento; la proactividad no solicitada sin contexto se percibe como interrupción — [arXiv 2502.18658](https://arxiv.org/abs/2502.18658).
- El coste de una notificación no es el segundo que tarda en leerse: la recuperación del foco tras una interrupción se estima en **~23 minutos**, y las guías de producto recomiendan un presupuesto de **3–5 notificaciones proactivas al día** — [análisis de zylos.ai](https://zylos.ai/research/2026-07-16-desktop-agent-uis-ambient-computing).
- La taxonomía que usa la literatura de agentes ambientales es **notify / question / review**: informar sin bloquear, preguntar cuando la decisión es del usuario, y pedir revisión cuando hay un artefacto que aprobar. Confundirlas (preguntar lo que debería notificarse) es la causa más común de fatiga — [análisis de zylos.ai](https://zylos.ai/research/2026-07-16-desktop-agent-uis-ambient-computing).
- **Microsoft** aprendió por la vía dura que la integración forzada destruye confianza: el recorte de Copilot en Windows 11 se justificó con "ser más intencionales sobre cómo y dónde Copilot se integra" — [TechCrunch](https://techcrunch.com/2026/03/20/microsoft-rolls-back-some-of-its-copilot-ai-bloat-on-windows/).
- Los productos muertos dejan una lección de salida: Humane apagó el dispositivo y su servicio en la nube tras vender los activos a HP, dejando hardware que dependía de un backend desaparecido — [HP](https://www.hp.com/us-en/newsroom/press-releases/2025/hp-accelerates-ai-software-investments-to-transform-the-future-of-work.html); Limitless dejó de vender su péndulo tras la adquisición por Meta y Rewind desactivó la captura de pantalla — [limitless.ai](https://www.limitless.ai/), [rewind.ai](https://www.rewind.ai/).
- Recall hace explícita la salida: exportación de snapshots con autenticación, borrado por app o sitio y retención configurable — [Microsoft Learn](https://learn.microsoft.com/en-us/windows/client-management/manage-recall).
- La EU AI Act obliga a declarar la naturaleza de IA del sistema desde el 2 de agosto de 2026, lo que convierte la transparencia en requisito de producto, no en tono de marca — [artificialintelligenceact.eu](https://artificialintelligenceact.eu/article/50/).

### Inferences

- Aether debería tener un **presupuesto de interrupciones explícito** (p. ej. N proactivas por sesión) y una jerarquía visual que distinga "te necesito" de "esto pasó". El panel de atención del README ya es la materia prima.
- La primera sesión debe ser una tarea útil real (arrancar un agente, revisar una alerta), no un wizard de configuración. Los productos que piden configurar antes de dar valor son los que se abandonan.
- La memoria debe ser un artefacto **editable y citable**: si Aether recuerda que un agente falló por X, el usuario tiene que poder ver la entrada, corregirla y borrarla. La memoria opaca es el fallo de diseño que convirtió a Recall en un problema político.
- El modo de degradación importa tanto como el modo ideal: sin micrófono, sin WebView2 con voz, sin `gh` autenticado, sin cuota. El README ya declara desactivar la voz "de forma honesta"; ese principio debería extenderse a cada capacidad.
- La salida es una feature: exportar memoria, auditoría y configuración en un formato legible es lo que separa un asistente residente de un secuestro de datos.

### Gaps

- Las cifras de "23 minutos" y "3–5 notificaciones" provienen de literatura de productividad y de un análisis secundario, no de un estudio específico de asistentes de escritorio; deben presentarse como heurísticas.
- No hay evidencia sobre qué formato de memoria entienden mejor los usuarios (texto, grafo, línea de tiempo); es una decisión de diseño sin respaldo empírico.
- No encontré estudios de onboarding para agentes residentes; la recomendación de "primera tarea útil" es inferencia de productos SaaS, no de esta categoría.

## 7. Asistentes orientados a desarrolladores y orquestación de agentes de código

### Takeaway

Este es el segmento donde Aether tiene menos competencia directa y más ventaja estructural: los asistentes generales no entienden de agentes de código, y los agentes de código no tienen presencia ni modelo de mundo. Solo Dodaios cruza la frontera, y lo hace desde el código abierto.

### Cited Findings

- **Dodaios** lanza Claude Code, Codex y OpenCode en paralelo, mantiene memoria persistente por agente y usa frase de activación + dictado; su propuesta es explícitamente "un Jarvis que dirige a tus agentes" — [github.com/Dodaios/Dodaios](https://github.com/Dodaios/Dodaios).
- **Microsoft JARVIS** ya había formulado el patrón en 2023: un LLM planificador que despacha a modelos especializados. El patrón sobrevive; el proyecto no — [github.com/microsoft/JARVIS](https://github.com/microsoft/JARVIS).
- **Rabbit OS3** apunta al mismo hueco desde el lado comercial: agentes que operan varios equipos, escriben y depuran código, y eligen modelo por tarea. Es un competidor conceptual de la capa de orquestación, no del IDE — [TechSpot](https://www.techspot.com/news/113954-rabbit-launches-os3-agentic-ai-platform-desktop-telegram.html).
- **Claude Cowork** y **ChatGPT agent** son agentes de propósito general con computer-use; ninguno observa sesiones de otros agentes ni tiene un modelo del estado del sistema — [soporte de Anthropic](https://support.claude.com/en/articles/14128542), [OpenAI Help](https://help.openai.com/en/articles/11752874-agent).
- **Aether** cubre cinco agentes (Claude Code, Codex CLI, OpenCode, Antigravity CLI y Gentle Shell), con jerarquía de subagentes, panel de atención, monitor de cuotas de 5 h/semanales y terminales ConPTY persistentes (README del proyecto). Ningún producto revisado, abierto o comercial, reúne observación multi-agente + cuotas + terminales + entidad.
- **Apple App Intents** y **Home Assistant** muestran la alternativa a la orquestación libre: acciones declaradas por la app, con parámetros tipados y permisos por intención — [Apple Developer](https://developer.apple.com/news/?id=gdk2umrf), [home-assistant.io](https://www.home-assistant.io/voice_control/).
- El coste de contexto favorece los artefactos estructurados sobre la imitación del usuario: leer un árbol de accesibilidad o un log cuesta decenas o cientos de tokens, mientras que procesar una captura de pantalla cuesta del orden de 1.200–5.000 — [análisis de zylos.ai](https://zylos.ai/research/2026-07-16-desktop-agent-uis-ambient-computing).

### Inferences

- La ventaja defendible de Aether no es el modelo ni la voz: es el **modelo de mundo multi-agente** y la posibilidad de responder "¿qué pasó mientras no estaba?" sin que el usuario arme contexto.
- Dodaios valida la categoría pero compite por el mismo usuario técnico; la diferenciación debe ser la profundidad de observación (subagentes, archivos tocados, fallos, cuotas) y no la presencia, que ambos pueden copiar.
- El riesgo de esta posición es la dependencia: si Claude Code o Codex cambian el formato de sus transcripciones, el modelo de mundo se degrada. La observación por hooks conviene tratarla como integración versionada, no como scraping.
- Las acciones declaradas (App Intents, entidades de Home Assistant) son el modelo correcto para el catálogo de herramientas de Aether: cada herramienta con nombre, parámetros y política, en lugar de un shell libre.

### Gaps

- No existe un benchmark público que compare orquestadores multi-agente de escritorio; no se puede afirmar que Aether sea más rápido o fiable que Dodaios.
- Se desconoce si Dodaios soporta subagentes jerárquicos o solo sesiones paralelas; su README no lo detalla y no hay documentación de arquitectura.
- No encontré evidencia de que los formatos JSONL de Codex/Antigravity/Gentle Shell estén documentados o garantizados por sus proveedores; la sostenibilidad de la integración pasiva es una incógnita.
- Falta investigar el segmento "IDE con agente residente" (Cursor, Windsurf, Zed) que quedó fuera del alcance de estas notas y podría solaparse con Aether en la capa de observación.
