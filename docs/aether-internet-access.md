# Salida a internet en Aether: problemática y comportamiento deseado

Diagnóstico y diseño. Este documento no anuncia cambios aplicados: describe cómo decide Aether hoy si una petición sale a internet, por qué el uso normal se traba, y qué tendría que hacer distinto. Estado observado del código: `main` en `715b6ff`.

Se apoya en lectura estática del código de `src-tauri` y en las [dos](aether-web-research.md) [guías](aether-agent-web-search.md) existentes. No se ejecutaron pruebas ni compilaciones: la política del proyecto pide editar y revisar en local y validar en una máquina aparte.

## 1. Resumen

Aether ya sabía salir a internet por tres caminos —búsqueda nativa del proveedor, Tavily o Exa como alternativa, y la búsqueda propia del agente en una misión— y las guías lo documentan con precisión. El problema está un paso antes: **la puerta que decide si una frase del chat merece internet es un filtro de texto con listas cerradas de palabras**, no una comprensión de la intención.

De ahí salen los síntomas que se vieron en uso real:

- El usuario tiene que acertar la palabra y la forma. Una pregunta natural con signos de interrogación, un seguimiento como «muéstrame lo que encontraste», o un título como «proyectos de participantes en la hackmas de fly.io» se quedan en el chat local **sin ningún aviso**.
- El modelo del chat no puede pedir internet: no existe herramienta invocable y el sistema le prohíbe expresamente simular una búsqueda.
- Los modelos sin búsqueda nativa dependen de claves que solo se configuran por variables de entorno, sin interfaz, sin prueba de conexión, sin reintento y sin cambio de proveedor cuando el primero falla.
- Las misiones a agentes solo reciben una frase de instrucción —y solo si el encargo empieza por uno de diez prefijos literales—; Aether no les entrega ninguna herramienta web propia.
- Nada registra ni explica por qué un mensaje no salió a internet. La decisión de no buscar es silenciosa por diseño.

## 2. Cómo sale hoy Aether a internet

| Ruta | Quién busca | Cuándo aplica | Dónde vive |
| --- | --- | --- | --- |
| 1. Nativa | El proveedor del chat | Claude, Codex, OpenAI API o Anthropic API, en un turno aparte y efímero | `assistant_claude.rs:178`, `assistant_codex.rs:147`, `assistant_openai_api.rs:115`, `assistant_anthropic_api.rs:139` |
| 2. Alternativa | Aether ejecuta Tavily o Exa | Cualquier otro proveedor del chat (OpenCode, Agy, DeepSeek, Compat, Local: `assistant.rs:1619` no declara búsqueda nativa) | `web_research/fallback.rs` |
| 3. Agente | El propio agente | Misión delegada cuyo encargo pide búsqueda con un prefijo concreto | `aether/edit/handoff.rs:35-51,177-178` |

Las rutas 1 y 2 comparten una puerta única en el chat: `aether.rs:3172-3210` decide si el turno es una entrada independiente de conversación (sin voz, adjuntos, rutas, trabajo en curso, continuación ni agente seleccionado, y fuera de modo plan) y llama a `research::topic()` (`research.rs:112-141`); si ese filtro no reconoce la intención, `web_chat` devuelve `None` y el turno sigue como chat local ordinario (`research.rs:513-545`).

Configuración actual, toda por entorno:

- `TAVILY_API_KEY_FILE` (ruta absoluta a un archivo privado) o `TAVILY_API_KEY` (clave en línea, debe empezar por `tvly-`) → ruta Tavily; si no existe ninguna, ruta Exa, que no pide clave (`fallback.rs:6-32,41-58`).
- `AETHER_OFFLINE=1` desactiva las rutas de red de Aether (`offline.rs:1-7`, `handoff.rs:39`).

## 3. La problemática

### 3.1 El filtro exige palabras y formas concretas

`topic()` acepta el mensaje solo si cumple la lista de condiciones que sigue; el orden es el del código.

| Requisito actual | Código | Qué deja fuera |
| --- | --- | --- |
| Al menos una palabra de la lista: `investiga`, `investigar`, `investigues`, `investigame`, `averigua`, `averiguar`, `averigues`, `busca`, `buscame`, `buscar`, `buscarme`, `busques`, `detallame`, `detallar`, `research`, `search`, `online` | `research.rs:78-80` | Sinónimos, otras lenguas, otro tiempo verbal |
| O una frase exacta: `look up`, `ve si`, `ve que`, `mira si`, `mira que`, `que se sabe de`, `que hay de nuevo`, `que novedades hay`, `quien gano`, `cuando sale`, `cuanto cuesta`, `a cuanto esta`, `precio actual`, `ultima version`, `ultimas noticias`, `noticias sobre`, `clima en`, `tiempo en`, `que tiempo hace`, `who won`, `the latest`, `latest news`, `how much does`, `current price`, `weather in`, `que me detalles`, `buscalo quiero saber` | `research.rs:81-86` | Cualquier reformulación |
| O una pregunta de identidad (`quien es`, `quienes son`, `who is`) o una comprobación de existencia (`revisa/verifica/… si hay/existe`) | `research.rs:72-77,106` | Resto de preguntas públicas |
| Y que no parezca «sobre el trabajo»: si el mensaje contiene `error`, `errores`, `bug`, `bugs`, `fallo`, `fallos`, `falla`, `fallan`, `fallando`, `falta`, `faltan`, `compilar`, `compilacion`, `compilando`, `boton`, `botones`, `menu`, `panel`, `scroll`, `pestana`, `pendiente`, `puerto`, `guardar`, `rompa`, `rompe`, `rompio`, `ese`, `esa`, `esos`, `esas`, `errors`, `crash`, `crashes`, `fails`, `failing`, `button` (o ciertas frases como `detallame el plan`), necesita además una señal de lugar: ` en internet `, ` por internet `, ` a internet `, ` en la web `, ` a la web `, ` en google `, ` on the web `, ` on the internet `, ` search the web `, ` ojo afuera ` | `research.rs:61-64,96-105` | Preguntas públicas que usan esas palabras en su sentido corriente, por ejemplo «cuánto cuesta el puerto…» |
| Y que no caiga en los rechazos de `local_or_mixed`: posesivos `mi`/`my`, palabras de segunda tarea (`luego`, `despues`, `entonces`, `tambien`, `ademas`, `then`, `afterwards`, `also`, `separately`), imperativos de trabajo al inicio (`crea`, `corrige`, `revisa`, `edita`…), `y`/`and` seguido de verbo de acción, fragmentos de repositorio (`este repositorio`, `this project`…), o los signos `?`, `;`, `. `, `:` (salvo `internet:`) | `research.rs:296-330` | **Cualquier pregunta con signos de interrogación**, mensajes con dos frases, párrafos |
| Y que no contenga los tokens vetados de `public_subject`: `codigo`, `repo`, `proyecto`, `git`, `rama`, `commit`, `archivo`, `carpeta`, `ruta`, `local`, `log`, `diff`, `funcion`, `clase`, `dependencia`, `config`, `env`, `agente`, `sesion`, `chat`, `mensaje`, `clave`, `token`, `secreto`, `adjunto`, `terminal`, `memoria`, `historial`, `engram`, `encargo`, `mision`, `pruebas`, `servidor`, `login`, `file`, `code`, `project`, `agent`, `session`, `branch`, `private`, `secret`, `offline`, `localhost`… | `research.rs:230-245` | Consultas públicas que usan esas palabras |
| Y que no sea una negación de búsqueda: `sin`, `no`, `nunca`, `without`, `not`, `never`, `don't` seguido —en cualquier punto posterior de la frase— de `internet`, `web`, `online`, `conexion`, `red`, `network`, `look`, `afuera` o de una palabra que empiece por `busc`, `busqu`, `naveg`, `brows`, `search`, `investig`, `averigu`, `consult`, `research`, `detall` | `research.rs:285-293` | Frases que mencionan una negación y después piden buscar, por ejemplo «no sé, investiga…» |
| Y que no sea voz, adjunto, ruta, continuación, backlog ni modo plan | `aether.rs:3172-3174` | Todo lo anterior en esos estados |

Detalles de la comparación que agravan la fragilidad:

- Las listas de palabras se comparan por **palabra completa**; las frases hechas (señales de lugar y frases clave) se buscan como subcadena sobre el texto rellenado con espacios. `muéstrame` no es `muestra`; `muestra` sí está en los verbos de acción, `muéstrame` no está en ninguna lista de búsqueda.
- Se pliegan mayúsculas y vocales con tilde (`investigá` → `investiga`), pero **no la `eñe`** (`research.rs:37-49`, `investigation_intent.rs:11-15`).
- La lista de palabras clave está solo en español e inglés.
- `public_subject` y `validate_query` miran el texto **original**, no el normalizado.

Trazado estático de las frases de la sesión observada, aplicando esas reglas tal como están escritas:

| Entrada | Veredicto | Primera compuerta |
| --- | --- | --- |
| «busca en internet proyectos de participantes sobre la hackaton de Hackmas fly.io» | aceptada por el filtro | ninguna |
| «busca las bases de la hackaton hackmas de fly.io» | aceptada por el filtro | ninguna |
| «proyectos de participantes en la hackmas de fly.io» | rechazada | ausencia de palabra clave y de señal de lugar (`research.rs:176`) |
| «quita las comillas y busca otra vez» | aceptada por el filtro | ninguna |
| «muéstrame lo que encontraste» | rechazada | `public_request` (`research.rs:176`); `muestrame` no está en la lista |
| «investiga qué hay sobre Hackmas fly.io sin usar el escritorio» | aceptada por el filtro | ninguna |

Dos de las tres frases del filtro deberían haber abierto la búsqueda; por eso el incidente concreto no se puede explicar solo con esta tabla (§3.7).

### 3.2 El seguimiento y la corrección de una búsqueda no existen como estado

Aether no guarda «búsqueda en curso» ni «última búsqueda» en la sesión del chat. Cada mensaje se juzga aislado, así que:

- «muéstrame lo que encontraste» o «enséñame los enlaces» caen en el chat local.
- «quita las comillas y busca otra vez» solo funciona si vuelve a incluir una palabra clave; si el usuario dice «otra vez, pero en Exa» o «cambia de proveedor», no hay forma de expresarlo: no existe conmutación de proveedor para una consulta ya hecha (§3.4).
- `explicit_followup` y `leans_on_the_reply` (`research.rs:143-160`) solo toleran un seguimiento cuando el mensaje vuelve a contener la palabra clave y no depende de la respuesta anterior («investiga la opción 2» se queda local a propósito).

### 3.3 El modelo del chat no puede decidir buscar

- No existe herramienta de búsqueda o lectura web invocable por el modelo: los nombres `web_search`, `web_fetch` y `web_research_intent` están auditados como retirados del catálogo (`research.rs:10-12`; pruebas en `aether/tests.rs:1793-1797` y `native_turn/tests.rs:2167`).
- El prompt del turno privado le prohíbe intentarlo: «This private/local turn cannot browse. Never simulate a web search…» (`native_tools.rs:163`); una llamada se rechaza con «esta herramienta no existe en el chat; no simules una búsqueda web» (`aether.rs:2268,4284,5185`).
- En las rutas CLI del chat, Aether lanza Claude sin herramientas (`--tools ""`, `assistant_claude.rs:25`) y Codex con `web_search=disabled` (`assistant_codex_native.rs:308`). La búsqueda nativa solo se enciende en un turno efímero separado.

Consecuencia: el modelo no puede pedir internet aunque entienda que la pregunta lo requiere, y tampoco puede decirle al usuario que no tiene esa vía. La única puerta es el filtro de texto.

### 3.4 Los modelos sin búsqueda nativa funcionan a medias

- **Configuración invisible**: fuera de `src-tauri`, `TAVILY` solo aparece en la guía (`docs/aether-web-research.md:35`). No hay ajuste en la interfaz, ni prueba de conexión, ni estado («Exa listo», «Tavily sin clave»). La única forma de configurar es exportar una variable de entorno y reiniciar.
- **Ruta fija y fallo cerrado**: el orden es Tavily si hay clave, si no Exa; una clave con formato inválido no cae a Exa (`fallback.rs:17-32,56-58`, prueba `fallback.rs:204`). Es correcto por seguridad, pero deja al usuario sin búsqueda sin explicarle por qué.
- **Sin reintento ni conmutación**: un fallo devuelve «{proveedor} no pudo completar la búsqueda web. No se usó otro proveedor.» y, según el caso, «configura Tavily» o «revisa la clave y la cuota» (`research.rs:630-652`). Los diagnósticos crudos no se muestran al modelo, lo cual está bien.
- **Transporte rígido**: conexión 5 s, total 45 s, 1 MiB, sin redirecciones, sin proxies, sin reintentos (`fallback.rs:108`).
- **Límites de consulta**: 400 bytes, un máximo de 8 resultados, títulos de 160 caracteres, y `validate_query` rechaza secretos, rutas, IP, saltos de línea y consultas con aspecto de extensión de archivo (`web_research.rs:22-25,110-164`). Un dominio como `fly.io` tiene forma de «nombre.extensión» y es candidato a ese rechazo; no se comprobó ejecutando.
- **El turno nativo tiene sus propios topes**: 120 s de plazo, consulta de hasta 1000 caracteres, salida de 1 MiB, y en Claude se exige que las herramientas sean exactamente `["WebSearch"]` (`assistant_claude/web_search.rs:14-22,115`; `assistant_codex/web_search.rs:34`).
- **La búsqueda puede morir por un cambio de modelo**: si el proveedor o modelo cambia entre aceptar y ejecutar, se responde «El proveedor o modelo cambió. No envié la consulta web. Pídemela de nuevo.» (`research.rs:573-574`). La petición ya aceptada se pierde y hay que repetirla.

### 3.5 Los agentes nativos tienen la instrucción, pero no la herramienta

- En una misión, Aether **no añade ninguna herramienta web**. Solo anexa la indicación de texto `WEB_RESEARCH_GUIDANCE` («Si está permitido, usa tu búsqueda web nativa; respeta las aprobaciones y restricciones vigentes…», `handoff.rs:35`).
- Esa indicación se emite **solo** si el encargo original empieza literalmente por uno de diez prefijos: `busca en internet `, `busca en la web `, `busca por internet `, `buscar en internet `, `investiga en internet `, `investiga en la web `, `search the web `, `search online `, `browse the web `, `research online `, admitiendo antes un «por favor»/«please»/«puedes»/«can you» (`handoff.rs:38-51`). Y se suprime si el texto o las restricciones contienen alguna palabra de rechazo (`sin internet`, `sin conexión`, `sin red`, `solo local`, `no busques`, `no uses`, `no accedas`, `no investigues`, `offline`, `local only`, `no web`, `no internet`, `do not`, `don't`, `never `).
- El proceso de OpenCode arranca sin las claves de búsqueda de Aether (`opencode_process.rs:264,420`). Es lo correcto para no exponer secretos, pero deja al agente sin ninguna vía si su CLI no trae búsqueda.
- La propia guía admite el callejón sin salida: si el agente no puede buscar, Aether no debe eludir permisos y la alternativa que ofrece es «úsalo desde el chat de Aether».
- Así que «investiga las bases de la Hackmas de fly.io» dentro de un encargo **no recibe ni la instrucción**, porque no empieza por el prefijo literal. Y aunque la reciba, depende de que el CLI del agente tenga búsqueda web propia habilitada, algo que Aether no configura.

### 3.6 Nada explica por qué no hubo internet

`research.rs` no tiene ninguna línea de registro (ni `log`, ni `trace`, ni `eprintln`) y no hay mensaje al usuario cuando el filtro descarta la petición: el turno sigue como chat local con la respuesta de siempre. Tampoco se distingue «el modo plan lo apagó», «faltaba proveedor», «el turno no era independiente» o «el proveedor falló», salvo por los cuatro textos que sí existen (`OFFLINE`, `CANCELLED`, cambio de proveedor, sin proveedor; `research.rs:13-15,570-574`). El usuario no puede saber si Aether no quiso, no pudo o no entendió.

### 3.7 Lo que este diagnóstico no puede afirmar

Ninguna comprobación se ejecutó (política del proyecto y alcance de documentación). Por tanto:

- **No está confirmada la causa concreta del incidente.** La frase «busca en internet proyectos de participantes sobre la hackaton de Hackmas fly.io» pasa el filtro según el trazado estático. Las condiciones candidatas que restan, y cómo se confirmarían, están en la tabla siguiente. Ninguna la convierte en respuesta local en silencio, salvo que el estado del turno no fuese independiente.

| Hipótesis | Cómo se confirmaría |
| --- | --- |
| La búsqueda sí salió, pero falló el proveedor o la red | Mensaje de error de proveedor en la sesión; repetir con `TAVILY_API_KEY` o con proveedor nativo |
| `validate_query` rechazó `fly.io` por parecer extensión de archivo | Probar `validate_query` con «… sobre la hackaton de Hackmas fly.io» y con la misma frase sin dominio |
| El turno no era independiente (adjunto, agente seleccionado, continuación, backlog) | Estado del turno en `aether.rs:3172-3174`; no hay registro que lo confirme hoy |
| `investigation_intent` clasificó `fly.io` como `Request::File` y otro punto de `aether.rs` cortó antes del chat | Revisar los llamadores de `investigation_intent` fuera de las líneas leídas |
| El proveedor o el modelo cambió entre la propuesta y la ejecución | Mensaje «El proveedor o modelo cambió…» en la sesión |
| `AETHER_OFFLINE=1` activo | Debe aparecer «Modo sin conexión…»; comprobar el entorno |

- **No se midió conectividad ni cuota** de Tavily/Exa ni del proveedor: no se hicieron peticiones de red.
- **`egress.rs` no es comportamiento actual**: es un módulo declarado como futuro `web_fetch`, con política https/443/host no numérico/sin secretos (`egress.rs:1,52-63,106`). Sirve como referencia de por dónde debe pasar la salida a internet, no como prueba de que exista.
- **No se comprobó** si un CLI de agente instalado fuera de Aether puede buscar por su cuenta; Aether no controla esa configuración externa, como la propia guía dice.

## 4. Comportamiento deseado

### 4.1 Entender la intención, no la forma de la frase

- La salida a internet se decide porque **el modelo lo pide con una herramienta** o porque él mismo resuelve que la pregunta requiere fuentes externas. El filtro de texto deja de ser la única puerta: queda como atajo opcional y como salvaguarda de «solo local», nunca como condición necesaria.
- Cualquier paráfrasis, en cualquier idioma, con signos de interrogación o en dos frases se entiende igual. Se elimina la dependencia de listas cerradas de palabras y de señales de lugar exactas.
- El seguimiento se conserva: `muéstrame lo que encontraste`, `quita las comillas y busca otra vez`, `busca lo mismo en Exa`, `cambia de proveedor` reutilizan la consulta anterior. Para eso la sesión guarda un estado de búsqueda (última consulta y sus variantes, proveedor usado, resultados, motivo del último fallo).
- Una petición pública nunca se descarta en silencio: o se ejecuta, o el chat dice por qué no se hizo y ofrece hacerla.

### 4.2 Herramientas reales, mismo contrato para todos los modelos

- El catálogo del chat incorpora `web_search` y `web_fetch` como herramientas invocables, con los mismos límites de seguridad de §4.6. La regla que hoy le prohíbe simular búsqueda se sustituye por: el turno puede proponer búsqueda, Aether decide según la política y la ejecuta.
- Si el proveedor tiene búsqueda nativa, Aether la usa como hoy; si no, ejecuta Tavily o Exa; **el resultado llega al turno con el mismo formato**: consulta, proveedor, URL, título, extracto, fecha y estado.
- Se elimina el turno efímero como punto de fallo: la búsqueda es una llamada dentro del turno normal, no una segunda sesión que puede morir si cambió el modelo («El proveedor o modelo cambió…»).
- Las citas se muestran como metadatos estructurados y son enlazables.

### 4.3 Agentes nativos con sus herramientas completas

- Política explícita de búsqueda **por misión**: sí, no o preguntar. Esa política se refleja igual en el encargo y en los indicadores con que se lanza el CLI, de modo que nunca diga «usa tu búsqueda» mientras se lanza apagada.
- La autorización de búsqueda se deduce de la intención del encargo, no de diez prefijos literales. Las palabras de rechazo solo restan cuando el usuario pide expresamente no salir.
- Si el agente no tiene herramienta web propia, Aether se la ofrece: una herramienta de búsqueda/lectura expuesta por MCP (`mcp__aether`, ya autorizado en las rutas nativas) que Aether ejecuta en su nombre, sin pasarle las claves.
- Si la política dice que no, la misión lo declara; no se deja al usuario adivinando por qué el agente no investigó.
- El agente puede usar el resto de sus herramientas autorizadas sin recortes adicionales de Aether; los recortes que se conserven (por ejemplo `--tools ""`) deben responder a la política y no a una precaución fija.

### 4.4 Modelos sin salida nativa: fiables y visibles

- Ajuste visible de búsqueda web: proveedor preferido, entrada de clave (por archivo o por gestor de claves, nunca en el chat), prueba de conexión y estado actual («Exa listo», «Tavily sin clave»).
- Cadena de alternativa controlada: si el proveedor principal falla por un error transitorio, se intenta el siguiente configurado, con un número acotado de reintentos y un plazo total. Un formato de clave inválido sigue fallando cerrado, pero el usuario lo ve y puede corregirlo o elegir otro.
- La validación de consultas entiende dominios y preguntas naturales: `fly.io` no es un archivo. Si un límite recorta la consulta, se avisa en vez de recortar a escondidas.
- Los errores son accionables: mensaje claro, botón de reintentar y de cambiar de proveedor.
- Se conserva la regla de no filtrar diagnósticos crudos ni secretos al modelo.

### 4.5 Un flujo usable y transparente

- Cada respuesta del asistente ofrece la acción **«Buscar en internet»** para ejecutar la misma pregunta por la vía web, aunque el filtro no la hubiera reconocido.
- Si se respondió con documentos locales y existe una vía web disponible, el chat lo dice en una línea y ofrece el botón: «Respondí con documentos locales. ¿Lo busco en internet?». Hoy responde desde lo local sin decirlo.
- Se registra localmente el motivo de cada decisión (política, modo plan, sin conexión, sin proveedor, espera de agente, fallo del proveedor) y se puede mostrar en el chat o en el diagnóstico; es la trazabilidad que hoy no existe (§3.6).
- La salida a internet es una preferencia explícita («siempre», «preguntar», «solo local») y no el efecto colateral de variables de entorno y del estado del turno.
- Ninguna consulta se repite en otro modelo o proveedor a escondidas; si cambia porque el principal falló, se indica.

### 4.6 Límites que deben seguir en pie

Arreglar la salida a internet no es abrirla sin control. Se conservan:

- `AETHER_OFFLINE=1` y el modo plan como decisiones del usuario.
- El rechazo de secretos, rutas de archivos, IP y localhost en las consultas antes de cualquier proveedor.
- La política de salida de `egress.rs` para cualquier lectura web: solo https, puerto 443, sin hosts numéricos, sin secretos en la URL, redirecciones acotadas.
- Las claves fuera del entorno de los procesos hijos; el agente nunca ve `TAVILY_API_KEY`.
- Las aprobaciones y permisos de los agentes: Aether no los elude.
- Los diagnósticos crudos del proveedor fuera del contexto del modelo.

## 5. Cómo sabremos que está resuelto

| Situación del usuario | Comportamiento esperado |
| --- | --- |
| «busca en internet proyectos de participantes sobre la hackaton de Hackmas fly.io» | Búsqueda pública y respuesta con fuentes enlazadas |
| «proyectos de participantes en la hackmas de fly.io» | Búsqueda pública: la intención no depende de la palabra clave |
| «¿Qué se sabe de la Hackmas de fly.io?» | Búsqueda pública: los signos de interrogación no bloquean nada |
| «busca las bases de la hackaton hackmas de fly.io» y después «muéstrame lo que encontraste» | Mantiene o recupera los resultados de la búsqueda anterior |
| «quita las comillas y busca otra vez» | Repite la consulta sin las comillas, como variante de la anterior |
| «búscalo en Exa» / «cambia de proveedor» | Reintenta con el siguiente proveedor configurado |
| Modelo sin búsqueda nativa con solo Exa configurado | Responde con fuentes; si Exa falla, mensaje accionable y botón de reintento |
| Proveedor nativo con búsqueda disponible | Se usa la búsqueda nativa y se muestran las citas que devuelve |
| `AETHER_OFFLINE=1` o modo plan | Mensaje explícito; ninguna petición de red |
| Misión con «investiga sobre la Hackmas de fly.io» en el encargo | El agente recibe autorización y una herramienta web utilizable; el resultado trae fuentes |
| Misión o sesión en modo «solo local» | No sale; el chat lo dice |
| Cualquier mensaje que no salga a internet y pudiera haberlo hecho | El chat explica el motivo y ofrece «Buscar en internet» |

Pruebas que hoy fijan el comportamiento restrictivo y que el cambio tendrá que reescribir:

- `aether/tests/web_research_chat_tests.rs` (`private_mixed_negated_or_ambiguous_messages_are_not_web_requests`, `:71`; `native_search_accepts_natural_public_requests_without_a_fixed_command`, `:7`; `voice_plan_and_selected_agent_context_cannot_trigger_public_search`, `:199`).
- `aether/tests/web_research_intent_tests.rs` (`web_research_local_and_mixed_requests_stay_in_ordinary_chat`, `:83`; `a_request_about_the_work_is_not_sent_to_the_web_unless_it_names_it`, `:155`).
- `web_research/fallback.rs` (`:189-268`) y `aether/tests/web_research_tests.rs` (`:110,327,343,357`).
- `aether/edit/handoff_tests.rs:723-739` (presencia y ausencia de la indicación a agentes).
- `aether/tests.rs:1793-1797` y `aether/native_turn/tests.rs:2167` (herramientas web ausentes del catálogo).

## 6. Mapa de evidencia

| Archivo:línea | Qué demuestra |
| --- | --- |
| `src-tauri/src/aether.rs:3172-3210` | Puerta del chat: entrada independiente, modo plan y punto único de llamada a `web_chat` |
| `src-tauri/src/aether/research.rs:10-16` | Herramientas web retiradas del catálogo y textos `OFFLINE`, `CANCELLED`, `INVALID_QUERY` |
| `research.rs:37-49` | Normalización (tilde sí, eñe no; palabras vs subcadena) |
| `research.rs:61-64,78-86,96-105` | Señales de lugar, palabras y frases clave, temas de trabajo |
| `research.rs:112-141,143-160` | `topic()` y seguimientos |
| `research.rs:230-245` | Tokens vetados de `public_subject` |
| `research.rs:285-330` | Negaciones, `local_or_mixed`, `SECOND_TASK`, `ACTION_VERBS` |
| `research.rs:513-545` | `web_chat` devuelve `None` en silencio cuando el filtro no reconoce la intención |
| `research.rs:570-574,606,630-652` | Cambio de proveedor, fallo de síntesis y fallo de búsqueda con sus mensajes |
| `src-tauri/src/web_research.rs:22-25,110-164` | Límites de consulta y validación |
| `src-tauri/src/web_research/fallback.rs:6-32,41-58,108` | Rutas Tavily/Exa, configuración por entorno, validación de clave y transporte |
| `src-tauri/src/aether/edit/handoff.rs:35-51,61-64,177-178` | Indicación de búsqueda a agentes: prefijos literales, rechazos y supresión por `offline` |
| `src-tauri/src/aether/native_tools.rs:163` | Prohibición de simular búsqueda en el turno local |
| `src-tauri/src/aether/egress.rs:1,52-63,106` | Política de salida futura, aún no conectada |
| `src-tauri/src/assistant_claude.rs:25,178` · `assistant_claude/web_search.rs:14-22` | Claude: turno normal sin herramientas; búsqueda nativa en turno aparte |
| `src-tauri/src/assistant_codex.rs:147,194` · `assistant_codex_native.rs:308` · `assistant_codex/web_search.rs:34` | Codex: búsqueda solo en el turno público aislado |
| `src-tauri/src/assistant_openai_api.rs:115` · `assistant_anthropic_api.rs:139` · `assistant.rs:1619` | Búsqueda nativa por proveedor y valor por omisión |
| `src-tauri/src/opencode_process.rs:264,420` | Claves de búsqueda fuera del entorno de OpenCode |
| `src-tauri/src/offline.rs:1-7` | Interruptor `AETHER_OFFLINE` |
| `docs/aether-web-research.md` · `docs/aether-agent-web-search.md` | Contrato documentado de las tres rutas; coinciden con el código |

## 7. Decisiones abiertas

Son decisiones de producto, no técnicas; no las resuelve este documento.

1. ¿La salida a internet pide confirmación por consulta, por sesión o nunca, y cuál es el valor por omisión?
2. ¿Exa (gratuito, sin clave) sigue siendo el proveedor por omisión cuando no hay clave, o se exige una clave configurada?
3. ¿Los agentes reciben la herramienta web de Aether cuando su CLI no la trae, o solo se les autoriza la propia?
4. ¿Se conserva el filtro de texto como atajo rápido para lo explícito, o se retira del todo en favor de la decisión del modelo?
5. ¿Cómo se expone la trazabilidad de decisiones sin llenar el chat de ruido: solo a petición, o en cada mensaje?
6. ¿Qué alcance de lectura web se activa primero: solo búsqueda de resultados, o también `web_fetch` con la política de `egress.rs`?
