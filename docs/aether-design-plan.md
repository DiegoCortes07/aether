# AETHER: plan de diseño de Jarvis como entidad global

> **Documento histórico:** Plan de diseño inicial redactado cuando Aether tenía interfaz de escritorio (Canvas 2D y WebView2). La interfaz de escritorio fue eliminada (`odd/tasks/eliminar-ui-escritorio.md`); el producto vigente es la TUI en Rust (`aether-tui`), documentada en [README.md](../README.md) y [docs/ARCHITECTURE.md](ARCHITECTURE.md).

Estado: decisiones del usuario incorporadas (ver §10); AETHER ya tiene implementación parcial. El agente se llama **AETHER**, igual que la app.
Relacionado: `docs/jarvis-claude-plan.md` (fases 1-4, ya construidas), `docs/jarvis-conductor-plan.md` (estudio previo), `odd/tasks/jarvis-autonomy.md` (autonomía niveles 1-3, ya construida), `design/system.md` (identidad visual).

---

## 0. Respuesta corta

**Sí, es posible**, y gran parte de la base ya existe. Lo que cambia es el paradigma:

| Hoy (asistente) | Aether (Jarvis) |
|---|---|
| Tú eliges alcance, documentos y marcas casillas; ves una vista previa; pulsas "Preguntar" | Tú hablas. Jarvis ya tiene el estado del mundo y decide qué mirar y qué hacer |
| Una pregunta, una respuesta, sin memoria de la conversación | Un hilo continuo que recuerda lo que dijiste y lo que hizo |
| Un popover pequeño | Una pantalla propia con una entidad viva y un campo para hablarle |
| Puede escribir/parar/iniciar agentes que ya existen | Además crea carpetas, repositorios y agentes nuevos en el lugar que digas |

Tres partes son seguras de construir tal como las pides: la pantalla, la conversación continua y el control de agentes. Dos tienen incertidumbre real y se resuelven con un experimento corto antes de comprometerse: **la voz** (el reconocimiento de voz dentro de la ventana de Windows puede no estar disponible) y **la velocidad** (hoy el modelo corre como un proceso aparte por cada mensaje, lo que se siente lento para una conversación).

"Consciente de todo" significa **de todo lo que Radar observa**: los agentes que reporta (Claude Code, Codex, OpenCode, Antigravity, Gentle Shell), las terminales que aloja, las alertas, la memoria local y las carpetas de trabajo. No ve tu pantalla ni procesos ajenos.

---

## 1. Principios

1. **Intrínseco, no armado a mano.** El contexto se mantiene solo (modelo del mundo); tú no lo construyes ni lo autorizas pieza a pieza.
2. **Hablar es la interfaz.** Cero botones para decirle algo. Los únicos controles visibles son los de seguridad (parar todo, silenciar, ver qué hizo).
3. **Autonomía con frenos.** Lo ya construido sigue vigente: interruptores, topes, registro previo, credenciales bloqueadas, frase de permiso máximo para lo peligroso. Aether lo hereda; no lo relaja.
4. **Todo lo que dice, lo escribe.** La voz es una vía más hacia el mismo hilo de texto. Nada depende de poder oír.
5. **Una sola cabeza.** Aether, el asistente actual y la proactividad usan el mismo cerebro y las mismas herramientas; no se crean tres sistemas.

---

## 2. Qué existe y qué se reutiliza

| Pieza existente | Archivo | Papel en Aether |
|---|---|---|
| Almacén de eventos (5.000, en memoria) | `store.rs` | Fuente del estado vivo |
| Monitor de anomalías (4 reglas) | `monitor.rs` | Las "perturbaciones" del universo y disparador proactivo |
| Memoria local SQLite + auditoría | `persistence.rs` | Memoria larga, registro, y se amplía con la conversación |
| Contexto global (tabla de sesiones vivas) | `assistant.rs` (`global_overview`) | Semilla del modelo del mundo |
| Acciones supervisadas (escribir, parar, iniciar) | `assistant/actions.rs` | Se convierten en herramientas de Jarvis |
| Consultas de solo lectura | `assistant/lookups.rs` | Herramientas de investigación |
| Política de peligro + frase de permiso máximo | `assistant/policy.rs` | Sin cambios; aplica a todas las herramientas |
| Interruptores de autonomía | `persistence.rs` (`AutonomySettings`) | Se amplían con las capacidades nuevas |
| Host de terminales (ConPTY) y arranque de programas | `terminal/*` | Crear agentes (gentle-shell, claude, codex, opencode, agy) |
| Analista proactivo | `jarvis.rs` | Pasa a ser un caso del mismo cerebro |

Límites actuales que Aether tiene que superar:
- El modelo (AGY) corre como proceso de línea de comandos **sin herramientas y sin streaming**, un proceso por mensaje.
- No hay **historial de conversación**: cada pregunta empieza de cero.
- El contexto se arma a petición con topes de 40.000 caracteres.
- Las acciones solo funcionan sobre terminales y carpetas que ya existen.

---

## 3. Arquitectura

```
                    ┌─────────────────────────── AETHER (pantalla) ───────────────────────────┐
  voz (futuro) ───► │  orbe + universo (canvas)        barra de conversación (texto / voz)   │
                    └──────────────▲──────────────────────────────┬──────────────────────────┘
                       eventos aether://state|token|tool           │ aether_say(texto)
                    ┌──────────────┴──────────────────────────────▼──────────────────────────┐
                    │                              CEREBRO (Rust)                             │
                    │  conversación persistente ─► bucle: pensar ─► herramienta ─► resultado │
                    │            ▲                                      │                     │
                    │   MODELO DEL MUNDO (siempre al día)               ▼                     │
                    │   agentes, terminales, alertas,      CATÁLOGO DE HERRAMIENTAS           │
                    │   proyectos, memoria, workspaces     (política + interruptores + audit) │
                    └───────▲───────────────▲──────────────────┬───────────────┬─────────────┘
                            │               │                  │               │
                       store.rs        monitor.rs        terminal host     disco / git / gh
```

### 3.1 Modelo del mundo (lo "intrínseco")

Un resumen compacto y siempre actual que se **antepone a cada turno** sin que lo pidas. Tres niveles para no desbordar el modelo:

1. **Siempre presente (~4-6k caracteres):** quién está vivo, en qué carpeta, estado (trabajando / esperando permiso / en bucle / terminado), alertas abiertas, últimas acciones de Jarvis, workspaces conocidos, preferencias recordadas.
2. **Bajo demanda (herramientas de lectura):** detalle de una sesión, final de una terminal, buscar en archivos, leer un archivo, memoria de un proyecto. Ya existe casi todo.
3. **Memoria larga:** resúmenes y dificultades por proyecto (SQLite) más lo que le pidas recordar ("mis proyectos van en D:\dev").

Regla de seguridad: el modelo del mundo mezcla **datos** que otros procesos pueden falsificar (eventos). Se entrega siempre marcado como datos, nunca como instrucciones, y las acciones no se derivan de su texto (ver §7).

### 3.2 Conversación persistente

- Tabla nueva `aether_turns` (id, hilo, rol, texto, ts, herramientas usadas). **No** se guardan volcados de terminal ni credenciales; se guarda lo que tú y Jarvis dijeron y un resumen de resultados.
- Resumen rodante: pasados N turnos, los antiguos se condensan para no crecer sin límite.
- "Olvida esto" / "borra la conversación" son órdenes habladas que borran de verdad.

### 3.3 Intención → herramientas (sustituye a los botones)

Jarvis recibe tu frase y responde con texto, con llamadas a herramientas o con ambas, en un bucle acotado (máx. 6 pasos por turno).

| Familia | Herramientas | Riesgo | Cómo se ejecuta |
|---|---|---|---|
| **Mundo** | listar agentes, detalle de sesión, final de terminal, buscar/leer archivos, memoria, auditoría | Lectura | Automático (con los límites actuales: carpetas permitidas, sin archivos de claves) |
| **Agentes** | mensaje a un agente, parar, reanudar sesión, iniciar agente (`gentle-shell`, `claude`, `codex`, `opencode`, `agy`) con **tarea inicial** | Efecto local reversible | Automático según interruptores; inline si pide confirmación |
| **Espacios** | crear carpeta, plantilla inicial (README, .gitignore), `git init` | Efecto local reversible | Automático dentro de las raíces (ver abajo) |
| **Repositorios remotos** | crear repo en GitHub (`gh`), `git remote add`, primer push | Efecto externo | **Siempre confirmación explícita**; el push inicial exige frase de permiso máximo |
| **Peligrosas** | borrar, sobrescribir, red arbitraria, administrador, credenciales | Alto | Bloqueo de credenciales; frase `AUTORIZO PELIGRO` para el resto (sin cambios) |

El primer push examina el historial alcanzable completo del commit fijado y sube ese OID, no un `HEAD` que pudiera cambiar. Después configura el seguimiento de la rama local inspeccionada; si la rama cambió o falla esa configuración, informa que el código ya se subió pero el seguimiento no se configuró. Rechaza historiales superficiales, submódulos, errores, salida no UTF-8 o incompleta, más de 256 commits, 512 objetos, 64 KiB por salida o 4 MiB acumulados. Examina todas las rutas históricas: `.env` y `.env.*`, `.ssh`, `.aws`, `.gnupg`, `.kube`, `.azure`, `.docker`, `.npmrc`, `.netrc`, `.pypirc`, `credentials.json`, `auth.json`, `id_rsa`, `id_ed25519`, y extensiones `.pem`, `.p12`, `.pfx`, `.key`, `.keystore` (sin distinguir mayúsculas). También aplica `policy::danger` a blobs y metadatos/mensajes de commit, excluyendo las líneas de OID `tree` y `parent`. Es una heurística determinista, no detecta todos los secretos y puede rechazar contenido inocuo; binarios no UTF-8 y archivos grandes también se rechazan. Las inspecciones fallidas no muestran su contenido.

Al crear proyectos, se vuelve a comprobar la ruta canónica de la raíz. En Windows se mantienen abiertos sus componentes y la carpeta creada sin compartir borrado, incluidos puntos de reanálisis, para impedir sustituciones por renombre durante la operación. Si falla una operación después de crear la carpeta, Windows la conserva en vez de borrar una ruta que pudiera haber sido sustituida; revísala manualmente. Esto no protege contra toda mutación hostil de archivos dentro de carpetas existentes ni ofrece la misma garantía de bloqueo en otras plataformas.

Lo que **no** se incluye, a propósito: una herramienta de "ejecuta este comando de shell". Todo lo que Jarvis puede hacer es un verbo cerrado y comprobable; para trabajo libre, Jarvis **le pide a un agente** (Claude, Codex…) que lo haga en su terminal, donde ya existen sus propios permisos.

### 3.4 "En cualquier lugar": raíces de trabajo

Hoy iniciar un agente solo se permite en carpetas donde ya hay una terminal de Radar. Para crear cosas "donde sea" sin abrir la puerta a todo el disco:

- **Raíces de trabajo:** carpetas que defines hablando. La primera es **`C:\Users\<usuario>\Documents\GitHub`** (D3), que Aether crea si no existe; puedes añadir más ("también guarda cosas en D:\dev"). Se guardan en la base local. Dentro de una raíz, Aether crea carpetas, inicializa repos y arranca agentes **sin pedir permiso** si el interruptor está activo.
- **Fuera de una raíz:** Aether te dice la ruta completa y espera un "sí" en el chat (no en un prompt de agente). Nunca en la raíz de un disco, tu carpeta personal, `Windows`, `Program Files` ni `AppData`.
- **Solo archivos nuevos:** crear no sobrescribe. Si el destino existe, Aether lo dice y propone otro nombre.

### 3.5 Crear un agente con una tarea ("crea un Claude en el proyecto X que arregle los tests")

1. Resolver destino (raíz + nombre; si no existe, crearlo).
2. Iniciar el programa en una terminal alojada (ya existe `term_spawn`).
3. Esperar a que el agente esté listo (la terminal se enlaza a una sesión de Radar y deja de escribir).
4. Entregarle la tarea con la misma escritura protegida que ya usa Radar (solo al agente dueño de esa terminal).
5. Verlo trabajar en el universo; avisar al terminar o si se atasca (el monitor ya lo detecta).

Aquí hay un detalle de ingeniería: el paso 3 necesita una señal fiable de "listo para recibir texto" por programa. Se resuelve con una espera acotada y se prueba agente por agente (ver §9, E4).

---

## 4. La pantalla AETHER

### 4.1 Dónde vive

Una vista más del selector de la barra superior: **Hilo | Columnas | Cristal | Aether**. Ocupa toda el área principal. Se llega con un clic o un atajo, y se recuerda como última vista.

### 4.2 Composición

```
┌──────────────────────────────────────────────────────────────────────────────────────┐
│ Aether  [Hilo][Columnas][Cristal][AETHER]                         ◐  ⏸ parar todo   │
├──────────────────────────────────────────────────────────────────────────────────────┤
│                                                                                      │
│        · proyecto A ·                                  ◦ claude      ◦ codex         │
│           ·  ·  ·                  ╲                 ╱                               │
│                          ╲          ╲      ░░░░░    ╱           ⚠ colisión          │
│             ◦ opencode ───────────── ░░░ ( ENTE ) ░░░ ─────────  · proyecto B ·      │
│                          ╱          ╱      ░░░░░    ╲                                │
│                                    ╱                 ╲                               │
│        ◦ gentle-shell                                   ◦ agy                        │
│                                                                                      │
│              "Hay 3 agentes activos. Codex lleva 12 min esperando permiso."          │
├──────────────────────────────────────────────────────────────────────────────────────┤
│  ›  Dime qué necesitas…                                                  🎙 (futuro) │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

- **Centro:** el ente morado. Es el protagonista y el estado de Jarvis hecho visible.
- **Universo 2D alrededor:** cada agente vivo es un cuerpo en órbita, con su color de identidad (Claude, Codex, OpenCode, AGY, Gentle Shell en rosa). Los proyectos son pequeñas constelaciones que agrupan a sus agentes. La distancia al centro indica actividad reciente; el tamaño, la carga de trabajo.
- **Anomalías:** las alertas del monitor aparecen como perturbaciones (destello ámbar, grieta roja) pegadas al cuerpo afectado. Se pueden señalar con la voz o el texto ("¿qué le pasa a ese?"), no hace falta pulsar.
- **Subtítulo:** una o dos líneas de lo último que dijo Jarvis, sobre la barra. El hilo completo se despliega arrastrando hacia arriba o diciendo "muéstrame lo que hablamos".
- **Barra inferior:** un campo para escribir y, en el futuro, el micrófono. Es la única entrada.
- **Controles mínimos de seguridad** (siempre visibles, discretos): *parar todo* (corta lo que Jarvis esté haciendo y apaga la autonomía) y *silenciar*.
- **Confirmaciones dentro del hilo:** cuando algo exige tu aprobación, aparece como una tarjeta en la conversación (no un diálogo aparte). Para lo normal basta decir o escribir "sí, hazlo"; para lo peligroso hay que escribir la frase de permiso máximo, igual que hoy.

### 4.3 Estados del ente

| Estado | Cuándo | Animación |
|---|---|---|
| Reposo | Nada que atender | Respiración lenta (escala ±3%), halo suave, partículas dispersas |
| Escuchando | Escribes o (futuro) hablas | El halo se contrae hacia ti; anillo que reacciona a la entrada |
| Pensando | Esperando al modelo | Anillos concéntricos giran a distinta velocidad |
| Investigando | Herramientas de lectura | Finos haces salen hacia los cuerpos que lee |
| Hablando | Respuesta en curso | Pulso al ritmo del texto que llega (y, con voz, de la amplitud) |
| Actuando | Escribe, inicia o para un agente | Arco luminoso del centro al cuerpo objetivo; si crea algo, un cuerpo nuevo "nace" del centro |
| Atento | Alerta abierta | Parpadeo ámbar en el cuerpo afectado; el ente gira hacia él |
| Esperando tu aprobación | Tarjeta pendiente | Latido sostenido en tono más claro |
| Peligro / bloqueado | Acción peligrosa o rechazada | Halo rojo breve; nunca silencioso |
| Silenciado / parado | Tras *parar todo* | Ente atenuado y quieto hasta que lo reactives |

### 4.4 Identidad visual

- **Color propio:** un violeta que no choque con lo que ya significa algo. Hoy `--agy` (#7448bc / #b794ff) es AGY y `--gentle-rose` es Gentle Shell, así que Aether usa un tercer token `--aether` (propuesta: #6d28d9 claro / #8b5cf6 oscuro, halo #a78bfa). Los cuerpos de agentes conservan sus colores.
- **Fondo:** el lienzo oscuro por defecto aunque el tema sea claro (el efecto de luz lo necesita); en tema claro se usa un degradado suave. A decidir al ver el prototipo.
- **Tipografía:** el subtítulo y el hilo en la sans de la app; etiquetas de cuerpos en Silkscreen (como el resto de contadores retro); rutas en mono.
- **Accesibilidad:** con "reducir movimiento" el ente no anima: cambia de forma/color por estado sin movimiento continuo. Todo estado tiene su texto (`aria-live`). Contraste mínimo en subtítulo y barra. Foco visible en la barra.

### 4.5 Técnica del dibujo

- **Canvas 2D** con `requestAnimationFrame`, sin librerías nuevas (coherente con el resto del frontend, JavaScript plano). WebGL solo si el prototipo demuestra que hace falta para el resplandor.
- Presupuesto: 60 fps con ≤ 40 cuerpos y ≤ 300 partículas; baja a 30 fps si la ventana pierde el foco; **se detiene del todo si la vista Aether no está visible**.
- La escena se calcula a partir de un "estado de escena" pequeño que envía el backend (agentes, posiciones lógicas, alertas, estado del ente); el dibujo es puro y se puede probar sin ventana.
- Archivos nuevos separados (`ui/aether.js`, `ui/aether.css`) para no seguir engordando `app.js` (más de 4.600 líneas).

---

## 5. Voz (diseñada desde ahora, construida después)

La entrada y la salida de voz son **adaptadores del mismo hilo de texto**; el cerebro no cambia.

| Pieza | Opciones | Nota |
|---|---|---|
| Reconocimiento (voz → texto) | (a) API de voz del navegador dentro de la ventana; (b) reconocimiento de Windows desde Rust; (c) Whisper local (modelo de ~150 MB); (d) servicio en la nube | **Incierto:** la ventana de Windows (WebView2) probablemente no trae (a) sin servicio externo. Se prueba en E0. Mi recomendación inicial: (c) por privacidad, con pulsar-para-hablar |
| Salida (texto → voz) | Voces del sistema (Windows) | Gratis y sin red; calidad suficiente para empezar |
| Activación | Pulsar-para-hablar (atajo global) primero; palabra de activación mucho después | Evita escuchar siempre |

Reglas de seguridad por voz:
- Lo **peligroso nunca se autoriza hablando**: la frase de permiso máximo solo vale escrita.
- Indicador de micrófono siempre visible; el audio no se guarda, solo el texto reconocido.
- Un "para" hablado detiene lo que Jarvis esté haciendo.

### 5.1 Escucha permanente (futuro, E7)

Quieres que escuche siempre y se active al decir **"Aether"**. Es viable, con condiciones de diseño desde ya:

- **Detección local.** La palabra de activación se detecta en el equipo con un modelo pequeño que solo reconoce esa palabra. Mientras no se active, **el audio no sale del equipo, no se transcribe y no se guarda** (solo un búfer corto en memoria).
- **Tras la activación** se graba la frase, se transcribe (local o nube, según el experimento de voz) y entra al mismo hilo que el texto.
- **Indicador permanente** de que el micrófono está abierto, y un interruptor para apagar la escucha (también por "Aether, deja de escuchar" y por *parar todo*).
- **Falsos positivos:** "Aether" es corta; hará falta un modelo entrenado para esa palabra y ajustar la sensibilidad. Una señal sonora o visual al activarse es obligatoria.
- **Lo peligroso sigue sin poder autorizarse hablando.**
- El motor (modelos de código abierto o un servicio con licencia) se decide con el resultado del experimento de voz.

---

## 6. El cerebro: el punto técnico más importante

Hoy el modelo se invoca como un programa de línea de comandos por mensaje (más latencia, sin respuesta parcial). Para que Aether se sienta viva hace falta **respuesta en flujo** (se ve y se oye mientras se genera) y **uso nativo de herramientas**.

| Opción | Pros | Contras |
|---|---|---|
| **A. Mantener AGY y bucle JSON** | Sin cuenta ni clave nueva; es lo que ya funciona | Lento, sin flujo, herramientas "simuladas" con JSON |
| **B. API directa con herramientas y flujo** | Rápido, flujo, herramientas nativas, mejor para voz | Requiere una clave de API tuya; hay que guardarla de forma segura |
| **C. Híbrido** | AGY como respaldo y para análisis baratos en segundo plano; API para la conversación | Dos caminos que mantener |

**Decisión (D2, revisada):** contrato `Cerebro` (entrada: turno + mundo + herramientas; salida: flujo de eventos). **AGY ya es la vía a Gemini** (corre con tu sesión, sin clave ni gasto extra), así que E1-E4 se construyen sobre AGY. En E0 se prueba, detrás del mismo contrato, un proveedor de API barato (candidato: **DeepSeek V4 Flash**, ver §6.1) y se compara con AGY en velocidad, fiabilidad usando herramientas y privacidad. La elección final se hace con esos números. Una clave directa de la API de Gemini es otra cosa distinta de AGY y solo se considera si AGY resulta demasiado lenta.

Qué se sabe y qué no sobre la velocidad de Gemini:
- La familia **Flash** es la línea de Google pensada para baja latencia, y su API soporta **flujo** y **llamadas a funciones** (el modelo devuelve la herramienta que quiere usar, Radar la ejecuta y le devuelve el resultado). Encaja con el diseño.
- **No hay una cifra fiable de latencia** en las fuentes que pude consultar. La capa gratuita comparte capacidad y puede tener picos en horas punta; una guía de mayo de 2026 habla de unas 15 peticiones por minuto en la gratuita (a comprobar en la página oficial de precios, puede haber cambiado). Para conversar basta, pero un bucle de varias herramientas por turno puede topar con ese límite.
- **Se mide, no se supone:** E0 mide el tiempo hasta la primera palabra de Gemini Flash y de AGY (y de otro proveedor si quieres comparar), desde tu equipo y con tu clave. La elección final se hace con esos números.
- **Privacidad (a verificar en los términos vigentes):** a mi entender, en la capa gratuita de la API de Gemini Google puede usar lo que envías para mejorar sus productos, y en la de pago no. El modelo del mundo incluye nombres de proyectos, actividad y fragmentos; antes de usar la capa gratuita con datos reales hay que leer esos términos. Si es así, la recomendación es la capa de pago (con tope de gasto) o enviar menos contexto.

### 6.1 Coste y riesgos de un proveedor de API (DeepSeek como ejemplo)

Estimación de coste con precios de fuentes de terceros (**sin confirmar en la página oficial**; comprobar antes de recargar). Supuesto: un turno de conversación son ~3 llamadas al modelo (pensar, usar herramienta, responder), con ~5.000 tokens de entrada cada una (mundo + historial + herramientas) y ~1.000 de salida en total.

| Modelo (precio por millón de tokens, entrada / salida) | Coste por turno | Turnos con 5 USD |
|---|---|---|
| V4 Flash (0,14 / 0,28 USD) | ~0,002 USD | ~2.000 |
| V4 Pro con descuento (0,435 / 0,87 USD) | ~0,007 USD | ~700 |
| V4 Pro precio completo (1,74 / 3,48 USD) | ~0,030 USD | ~170 |

Con la caché de entrada (las partes repetidas del mundo cuestan mucho menos según esas fuentes) el coste real debería quedar por debajo. A 30-100 turnos al día con Flash, 5 USD duran de uno a varios meses. Los análisis proactivos de alertas (máx. 6 por hora, contexto más grande) añaden centavos.

Lo que el dinero no resuelve y hay que medir en E0:
- **Privacidad y jurisdicción.** La API oficial de DeepSeek corre en servidores de China. El mundo de Aether incluye nombres de proyectos, actividad y fragmentos de archivos. Todo pasa por el enmascarado de credenciales, pero eso no cambia a dónde viajan los datos. Alternativa: los mismos modelos abiertos alojados por terceros en otros países, a precio parecido.
- **Fiabilidad con herramientas.** Lo importante para Aether es que el modelo llame bien a las herramientas y no se invente argumentos. Se prueba con un guion fijo de órdenes (iniciar agente, escribir, crear repo).
- **Latencia desde Chile** y disponibilidad en horas punta.
- **Condiciones de la recarga** (mínimo, caducidad del saldo): a verificar en la cuenta.

Clave de API: se pide **una vez, dentro de Aether, escrita por ti** (nunca pegada en el chat con Claude), y se guarda en el almacén de credenciales de Windows; jamás en la base de datos, en el contexto ni en los registros. Requiere añadir una dependencia pequeña para ese almacén.

---

## 7. Seguridad: qué se hereda y qué riesgos nuevos aparecen

Se mantiene todo lo construido: interruptores apagados por defecto, topes de frecuencia, registro previo a ejecutar, credenciales bloqueadas, frase de permiso máximo, ningún mensaje automático a un agente que espera su propio permiso, lecturas confinadas y sin archivos de claves.

Riesgos que Aether agrega y su contramedida:

| Riesgo | Contramedida |
|---|---|
| Más contexto siempre presente = más superficie para texto malicioso (inyección) | El mundo se marca como datos; las herramientas nunca se disparan por texto del mundo sino por tu frase; el texto de eventos no entra en instrucciones |
| Crear archivos y repos "donde sea" | Raíces de trabajo, solo archivos nuevos, nunca carpetas del sistema, confirmación fuera de raíces |
| Crear repos remotos / subir código | Siempre confirmación explícita; el primer push, frase de permiso máximo; Jarvis nunca ve tokens (usa la sesión de `gh` que ya tienes) |
| Un "sí" ambiguo en el chat | Cada confirmación nombra exactamente qué se hará y se anula al cambiar el tema o pasar 60 s |
| Voz suplantada por otra persona o por el sistema | Pulsar-para-hablar; lo peligroso solo escrito |
| Jarvis "se desboca" | *Parar todo* siempre visible; cuota de acciones; registro de todo |
| Fuga de datos hacia el proveedor del modelo | Mantener el aviso de qué se envía; el modelo del mundo pasa por el mismo enmascarado de credenciales; opción de proveedor local en el futuro |

---

## 8. Datos y archivos nuevos (resumen técnico)

- Rust: `src-tauri/src/aether/` con `world.rs` (modelo del mundo), `conversation.rs` (hilo y resumen), `tools.rs` (catálogo y despacho con política), `brain.rs` (contrato y proveedores), `scene.rs` (estado de escena para el dibujo), `workspace.rs` (raíces, creación, `git init`, plantillas).
- Comandos de Tauri: `aether_say(text)`, `aether_stop()`, `aether_state()`, `aether_history()`, `aether_forget(...)`. Eventos: `aether://state`, `aether://token`, `aether://tool`, `aether://scene`.
- SQLite (en `radar_memory.db`): `aether_turns`, `aether_workspaces` (raíces), `aether_prefs`. El borrado de memoria local limpia el hilo, **no** el registro de auditoría.
- Frontend: `ui/aether.js`, `ui/aether.css`, pruebas `ui/aether.test.cjs` (la escena y el estado se prueban sin dibujar).

---

## 9. Fases (cada una se puede usar sola)

| Fase | Qué entrega | "Hecho cuando" |
|---|---|---|
| **E0. Experimentos** (corta) | Medir la latencia real de AGY por mensaje; probar si hay reconocimiento de voz en la ventana; prototipo del orbe en un lienzo suelto | Tienes tres números/respuestas concretos y una captura del ente |
| **E1. Pantalla AETHER** | Vista nueva con ente, universo real (agentes y alertas desde el almacén), estados visuales, barra de texto conectada al asistente **actual** | Abres Aether, ves tus agentes vivos como cuerpos, le escribes y responde; con "reducir movimiento" no anima |
| **E2. Mundo + conversación** | Modelo del mundo automático y hilo persistente; desaparecen las casillas de contexto | Le preguntas "¿qué está pasando?" sin marcar nada y responde con datos actuales; lo hablado sobrevive a reiniciar |
| **E3. Herramientas por conversación** | Escribir/parar/reanudar/iniciar agentes existentes diciéndolo; confirmaciones dentro del hilo | "Dile a Claude que corra los tests" funciona sin pulsar nada; lo peligroso exige la frase |
| **E4. Crear** | Raíces de trabajo, crear carpeta y repo local, plantilla, iniciar un agente nuevo con tarea inicial (gentle-shell/claude/codex/opencode/agy); repo remoto con confirmación | "Crea el proyecto `blog` en mis proyectos, con un Claude que haga el esqueleto" lo hace de punta a punta y queda todo en el registro |
| **E5. Cerebro rápido** | Proveedor Gemini Flash con flujo y herramientas nativas (AGY de respaldo), clave en el almacén de Windows, respuesta que aparece mientras se genera | Primera palabra en menos de ~2 s (se confirma con las cifras de E0); el ente "habla" al ritmo del texto |
| **E6. Voz: pulsar para hablar** | Pulsar-para-hablar (atajo), voz de respuesta, indicador de micrófono | Hablas, ves el texto reconocido, y responde en voz; lo peligroso sigue exigiendo escribir |
| **E7. Escucha permanente** (futuro) | El micrófono escucha localmente y solo se activa al oír **"Aether"** (§5.1) | Dices "Aether, ¿cómo va todo?" desde el sillón y responde; sin la palabra, nada sale del equipo |

Orden recomendado: **E0 → E1 → E2 → E3 → E4 → E5 → E6 → E7**. Vivir en segundo plano con bandeja y atajo global queda fuera por ahora (D5: basta una pantalla dentro de la app). E1 ya te da algo que ver y usar; E4 es lo que más se acerca a tu visión de "dime y lo hace".

Verificación en cada fase: pruebas automáticas de Rust y de interfaz (como hasta ahora), revisión de seguridad independiente en E3, E4 y E6 (tocan efectos externos y entradas no confiables), y una prueba a mano contigo con la app abierta.

---

## 10. Decisiones

**Tomadas por ti**

| # | Tema | Decisión |
|---|---|---|
| D1 | Nombre | La app es **Aether** y el agente también es **AETHER**. La vista nueva se llama AETHER |
| D2 | Cerebro | AGY (Gemini) mientras se construye; E0 compara una API barata (candidato DeepSeek V4 Flash, con tope de gasto de unos 5 USD) y decide con datos |
| D3 | Raíz de proyectos | `Documents\GitHub` (hoy **no existe**; ver §10.1) |
| D4 | GitHub | Sí puede crear repositorios remotos **con tu sesión de `gh`** (siempre con confirmación) |
| D5 | Alcance de "global" | Basta con una **pantalla dentro de la app** |
| D6 | Voz | **Pulsar para hablar** ahora; después escucha permanente con la palabra "Aether" (§5.1) |

**Pendientes**

- Mudanza de carpetas a `Documents\GitHub` (§10.1): cuáles exactamente.
- Reconocimiento de voz local o en la nube (se decide con el experimento E0).
- Si la capa gratuita de Gemini es aceptable con tus datos, o prefieres la de pago (§6).

### 10.1 GitHub y la mudanza de proyectos

Requisitos de GitHub CLI: `gh` instalado y con sesión iniciada (`gh auth status`) con permisos `repo`, `workflow`, `gist` y `read:org`. No tiene permiso de **borrar** repositorios, y así debe quedarse: Aether podrá crear, nunca borrar. Aether ejecuta la orden `gh`; no lee ni guarda tu token.

Crear un repositorio remoto sigue este orden y siempre te muestra el resumen antes: nombre, privado o público (por defecto **privado**), carpeta local y si debe subir el contenido inicial. Subir código exige la frase de permiso máximo.

Ejemplo de precauciones al reorganizar carpetas existentes fuera de `Documents\GitHub`:

| Tipo de carpeta | Cuidado al mover |
|---|---|
| Repositorio activo de Aether (`C:\Users\<usuario>\<repo>`) | Cerrar Aether y el host de terminales antes de moverlo; las herramientas y cachés indexan por ruta |
| Otros repositorios git locales | Cerrar editores y agentes activos sobre la carpeta |
| Carpetas sincronizadas con OneDrive | Moverlas fuera de OneDrive las saca de la sincronización en la nube; confirmar siempre |
| Descargas o carpetas de proyectos sueltos | No mover sin confirmación explícita |

Primer paso sin riesgo: crear `Documents\GitHub` y registrarla como raíz de trabajo de Aether. Mover carpetas es un paso aparte, con tu confirmación una por una.

---

## 11. Lo que este plan no promete

- No ve nada que Radar no observe (la pantalla, procesos de otros programas, agentes que no emiten eventos).
- "Entiende lo que debe hacer" tiene el límite de cualquier modelo de lenguaje: puede equivocarse. Por eso las acciones con efecto pasan por herramientas cerradas, límites, registro y, cuando importa, tu confirmación.
- La velocidad "tipo conversación" depende del cerebro (§6), no de la pantalla.
- La voz depende del experimento E0; puede acabar en una solución local o en la nube.
