# Matriz de Perfiles de Gentle Shell para Delegación de AETHER

Este documento define la taxonomía y la matriz de perfiles de **Gentle Shell** configurados en el sistema (`C:\Users\diego\AppData\Local\gentle-shell\config\gentle-ai\profiles.json`).

Está diseñado para que **AETHER** (el superagente/copiloto de Agent Radar) pueda consultar el estado de las cuotas/suscripciones restantes (`quota.rs` / balance de proveedores) y **seleccionar o delegar dinámicamente** tareas a Gentle Shell bajo el perfil más eficiente y seguro.

---

## 1. Reglas de Enrutamiento Dinámico según Suscripción (Quota-Aware)

AETHER evaluará el saldo/cuota disponible en los proveedores antes de disparar una sesión o delegación a Gentle Shell:

```mermaid
flowchart TD
    Start["AETHER: Evaluar cuotas restantes"] --> CheckDeepSeek{"¿Subagentes baratos prioritarios?"}

    CheckDeepSeek -->|Sí (Máximo ahorro)| QuotaClaude{"¿Cuota Anthropic?"}
    CheckDeepSeek -->|No (Entorno cerrado)| SingleProvider{"¿Proveedor único forzado?"}

    QuotaClaude -->|Holgada| P1["👑 opus-sonnet-deepseek\n(Opus 5.5 + Sonnet 5.5 + DeepSeek)"]
    QuotaClaude -->|Media / Poca| P2["⚡ opus-terra-deepseek\n(Opus 5.5 + Terra + DeepSeek)"]
    QuotaClaude -->|Agotada| QuotaOpenAI{"¿Cuota OpenAI?"}

    QuotaOpenAI -->|Alta (Astra)| P3["🪐 astra-deepseek-hybrid\n(GPT-6.2 Astra + Terra + DeepSeek)"]
    QuotaOpenAI -->|Media (Sol)| P4["🧪 sol-deepseek-economy\n(Sol + DeepSeek en todo)"]
    QuotaOpenAI -->|Crítica / Agotada| P5["🚀 deepseek-only\n(100% DeepSeek Flash a coste mínimo)"]

    SingleProvider -->|Solo Anthropic| P6["🎭 opus-sonnet-balanced (Flagship)\nclaude-only-balanced (Económico)"]
    SingleProvider -->|Solo OpenAI| P7["🚀 astra-terra-balanced (Flagship)\ncodex-only-balanced (Económico)"]
    SingleProvider -->|Solo DeepSeek| P5
```

### Tabla de Heurísticas de Decisión para AETHER

| Estado de Cuota / Suscripción | Perfil Recomendado | Justificación |
| :--- | :--- | :--- |
| **Anthropic Óptimo + DeepSeek Disponible** | `opus-sonnet-deepseek` | Máxima calidad técnica: Opus diseña, Sonnet programa y DeepSeek absorbe las 6 lentes RDD gratis. |
| **Anthropic Limitado (Ahorro de tokens en escritura)** | `opus-terra-deepseek` | Opus mantiene la conversación y estrategia; Codex Terra pica código muy barato. |
| **Anthropic Agotado o Bloqueado** | `astra-deepseek-hybrid` | Salto a OpenAI Astra en la cúspide con subagentes DeepSeek. |
| **OpenAI y Anthropic en Cuota Mínima** | `sol-deepseek-economy` o `deepseek-only` | Modo supervivencia: ejecuta tareas complejas gastando céntimos. |
| **Aislamiento 100% Claude requerido** | `opus-sonnet-balanced` (Alta) / `claude-only-balanced` (Media) | Cero dependencias externas fuera de Anthropic. |
| **Aislamiento 100% OpenAI requerido** | `astra-terra-balanced` (Alta) / `codex-only-balanced` (Media) | Cero dependencias fuera de OpenAI Codex. |

---

## 2. Catálogo Detallado de Profiles

### Bloque A: Híbridos con DeepSeek (Velocidad y Ahorro Masivo)

En estos perfiles, las 6 lentes de revisión RDD (`review-risk`, `review-resilience`, `review-readability`, `review-reliability`, `review-refuter`, `review-validator`) y el explorador (`gentle-ai-explore`) corren sobre `deepseek/deepseek-flash`.

1. **`opus-sonnet-deepseek`** *(Recomendado para Features Nuevas)*
   - **Orchestrator:** `claude-bridge/claude-opus-5-5` (thinking: `medium`)
   - **Worker:** `claude-bridge/claude-sonnet-5-5` (thinking: `medium`)
   - **Explore & Verify:** `deepseek/deepseek-flash` (thinking: `low` / `max`)
   - **Judges:** Judge A: DeepSeek Flash | Fix: Sonnet 5.5 | Judge B: Opus 5.5 (`high`)
   - **Perfil de Coste:** Medio-Bajo (Opus solo en interacción y juicio final).

2. **`opus-terra-deepseek`** *(Recomendado para Tareas Rápidas con Guía de Alto Nivel)*
   - **Orchestrator:** `claude-bridge/claude-opus-5-5` (thinking: `medium`)
   - **Worker:** `openai-codex/gpt-6.1-terra` (thinking: `medium`)
   - **Explore & Verify:** `deepseek/deepseek-flash`
   - **Judges:** Judge A: DeepSeek Flash | Fix: Terra | Judge B: Opus 5.5 (`high`)
   - **Perfil de Coste:** Muy Bajo.

3. **`opus-deepseek-fleet`** *(Recomendado para Consultas y Sesiones Largas)*
   - **Orchestrator:** `claude-bridge/claude-opus-5-5` (thinking: `medium`)
   - **Worker:** `deepseek/deepseek-flash` (thinking: `high`)
   - **Explore & Verify:** `deepseek/deepseek-flash`
   - **Judges:** DeepSeek Flash en A y Fix; Opus 5.5 en B.
   - **Perfil de Coste:** Mínimo.

4. **`astra-deepseek-hybrid`** *(Recomendado cuando OpenAI es el stack principal)*
   - **Orchestrator:** `openai-codex/gpt-6-astra` (thinking: `medium`)
   - **Worker:** `openai-codex/gpt-6.1-terra` (thinking: `medium`)
   - **Explore & Verify:** `deepseek/deepseek-flash`
   - **Judges:** Judge A: DeepSeek Flash | Fix: Terra | Judge B: Claude Opus 5.5 (`high`)
   - **Perfil de Coste:** Bajo.

5. **`sol-deepseek-economy`** *(El caballo de batalla sin modelos flagship)*
   - **Orchestrator:** `openai-codex/gpt-6.2-sol` (thinking: `medium`)
   - **Worker:** `openai-codex/gpt-6.2-sol` (thinking: `medium`)
   - **Explore, Verify & Lentes:** `deepseek/deepseek-flash`
   - **Judges:** DeepSeek Flash (A) / Sol (Fix) / DeepSeek Flash (B)
   - **Perfil de Coste:** Ultrabajo.

---

### Bloque B: Sin DeepSeek (Ecosistemas Puros o Híbridos Clásicos)

6. **`opus-sonnet-balanced`** *(Puro Anthropic de Gama Alta)*
   - **Orchestrator:** `claude-bridge/claude-opus-5-5`
   - **Worker:** `claude-bridge/claude-sonnet-5-5`
   - **Explore:** `claude-bridge/claude-haiku-5-5`
   - **Verify:** `claude-bridge/claude-sonnet-5-5`
   - **Judges:** Sonnet 5.5 (A y Fix) / Opus 5.5 (B).

7. **`opus-terra-economy`** *(Opus al mando + Subagentes OpenAI Baratos)*
   - **Orchestrator:** `claude-bridge/claude-opus-5-5`
   - **Worker:** `openai-codex/gpt-6.1-terra`
   - **Explore:** `deepseek/deepseek-flash` (`high`)
   - **Verify & Lentes:** `openai-codex/gpt-6.2-sol`
   - **Judges:** Sol (A) / Terra (Fix) / Opus 5.5 (B).

8. **`opus-sol-cross`** *(Tanque Pesado Multimodelo)*
   - **Orchestrator:** `claude-bridge/claude-opus-5-5`
   - **Worker:** `openai-codex/gpt-6.2-sol`
   - **Explore:** `openai-codex/gpt-6-luna`
   - **Verify:** `claude-bridge/claude-sonnet-5-5`
   - **Judges:** Sol (A y Fix) / Opus 5.5 (B).

9. **`astra-terra-balanced`** *(Puro OpenAI de Gama Alta)*
   - **Orchestrator:** `openai-codex/gpt-6-astra`
   - **Worker:** `openai-codex/gpt-6.1-terra`
   - **Explore:** `openai-codex/gpt-6-luna`
   - **Verify:** `openai-codex/gpt-6.1-sol`
   - **Judges:** Sol (A) / Terra (Fix) / Astra (B).

10. **`codex-only-balanced`** *(Rutina habitual OpenAI)*
    - **Orchestrator:** `openai-codex/gpt-6.2-sol`
    - **Worker:** `openai-codex/gpt-6.1-terra`
    - **Explore:** `openai-codex/gpt-6-luna`
    - **Verify:** `openai-codex/gpt-6.2-sol`.

11. **`claude-only-balanced`** *(Rutina habitual Anthropic)*
    - **Orchestrator:** `claude-bridge/claude-sonnet-5-5`
    - **Worker:** `claude-bridge/claude-sonnet-5-5`
    - **Explore:** `claude-bridge/claude-haiku-5-5`.

12. **`deepseek-only`** *(Puro DeepSeek Flash para todo)*
    - Todos los roles en `deepseek/deepseek-flash` con reasoning calibrado.

13. **`openai-anthropic-latest`** *(Flagship Multi-Proveedor: Lo último de OpenAI + Anthropic)*
    - **Orchestrator:** `claude-bridge/claude-opus-5-5` (thinking: `high`)
    - **Worker:** `openai-codex/gpt-6.2-sol` (thinking: `medium`)
    - **Explore:** `claude-bridge/claude-haiku-5-5` (thinking: `low`)
    - **Verify:** `openai-codex/gpt-6.2-astra` (thinking: `high`)
    - **Lentes RDD:** Risk (`gpt-6.2-astra`), Refuter (`gpt-6.2-astra`), Resilience (`sonnet-5-5`), Readability (`haiku-5-5`), Reliability (`gpt-6.2-sol`), Validator (`sonnet-5-5`)
    - **Judges:** Judge A: `gpt-6.2-sol` | Fix: `sonnet-5-5` | Judge B: `opus-5-5` (`high`)

---

### Bloque C: Perfiles Integrados con Antigravity Gemini (`antigravity-bridge`)

AETHER incluye de serie cuatro perfiles integrados alineados con `profiles.json` de Gentle Shell que combinan proveedores con los modelos Gemini servidos por `@estebanforge/pi-antigravity-bridge` (`antigravity/*`). Se recuerdan automáticamente en `radar_memory.db` (`gentle_profiles`) y aceptan tanto el nombre canónico de Gentle Shell como los alias pedidos por el usuario:

14. **`gemini-anthropic-mix`** *(alias: `claude+gemini`, `claude-gemini`)*
    - **Orchestrator:** `antigravity/gemini-4-neon` (thinking: `high`)
    - **Worker:** `claude-bridge/claude-sonnet-5-5` (thinking: `medium`)
    - **Explore:** `antigravity/gemini-3-8-flash` (thinking: `low`)
    - **Verify:** `antigravity/gemini-4-neon` (thinking: `high`)
    - **Judges:** Judge A: `antigravity/gemini-4-argon` (`medium`) | Fix: `claude-bridge/claude-sonnet-5-5` (`medium`) | Judge B: `claude-bridge/claude-opus-5-5` (`high`)

15. **`gemini-openai-mix`** *(alias: `openai+gemini`, `openai-gemini`, `codex+gemini`)*
    - **Orchestrator:** `antigravity/gemini-4-neon` (thinking: `high`)
    - **Worker:** `openai-codex/gpt-6.2-sol` (thinking: `medium`)
    - **Explore:** `antigravity/gemini-3-8-flash` (thinking: `low`)
    - **Verify:** `antigravity/gemini-4-neon` (thinking: `high`)
    - **Judges:** Judge A: `openai-codex/gpt-6.2-sol` (`medium`) | Fix: `openai-codex/gpt-6.2-sol` (`medium`) | Judge B: `antigravity/gemini-4-neon` (`high`)

16. **`gemini-deepseek-mix`** *(alias: `deepseek+gemini`, `deepseek-gemini`)*
    - **Orchestrator:** `antigravity/gemini-4-neon` (thinking: `high`)
    - **Worker:** `antigravity/gemini-4-hydrogen` (thinking: `medium`)
    - **Explore:** `deepseek/deepseek-flash` (thinking: `low`)
    - **Verify:** `deepseek/deepseek-flash` (thinking: `max`)
    - **Judges:** Judge A: `deepseek/deepseek-flash` (`high`) | Fix: `antigravity/gemini-4-hydrogen` (`medium`) | Judge B: `antigravity/gemini-4-neon` (`high`)

17. **`gemini-only`** *(alias: `solo gemini`, `solo-gemini`)*
    - **Orchestrator:** `antigravity/gemini-4-neon` (thinking: `high`)
    - **Worker:** `antigravity/gemini-4-hydrogen` (thinking: `medium`)
    - **Explore:** `antigravity/gemini-3-8-flash` (thinking: `low`)
    - **Verify:** `antigravity/gemini-4-neon` (thinking: `high`)
    - **Judges:** Judge A: `antigravity/gemini-4-argon` (`medium`) | Fix: `antigravity/gemini-4-hydrogen` (`medium`) | Judge B: `antigravity/gemini-4-neon` (`high`)

### Derivación por Cuota Restante

Cuando `recommend_agent` evalúa `gentle-shell`, cruza los proveedores de cada perfil (`claude`, `codex`, `agy`, `deepseek`) con la cuota restante (`quota::remaining_from_brief`, umbral de cuota baja `< 15%`):
- Si un proveedor tiene cuota baja o agotada, AETHER penaliza los perfiles que dependen de él y deriva automáticamente a los perfiles cuyos proveedores conservan cuota holgada (`gemini-anthropic-mix` → `gemini-openai-mix` → `gemini-deepseek-mix` → `gemini-only`).
- Una ventana o proveedor `"sin datos"` nunca se trata como `0%`.

---

## 3. Integración Técnica en el Sistema

El selector de inicio del chat de la TUI muestra para Gentle Shell el catálogo integrado de modelos de `antigravity-bridge` (`antigravity/gemini-4-neon`, `antigravity/gemini-4-neon-xhigh`, `antigravity/gemini-4-argon`, `antigravity/gemini-4-hydrogen`, `antigravity/gemini-4-hydrogen-xhigh`, `antigravity/gemini-3-8-flash`, `antigravity/gemini-pro-orchestrator-neon`, `antigravity/gemini-pro-orchestrator-g1-pro`) junto con los modelos de `claude-bridge`, `openai-codex` y `deepseek`. Radar no ejecuta `gentle-shell --list-models` porque ese flag arranca servicios antes de listar. Aether normaliza cualquier prefijo `antigravity-bridge/<modelo>` al ID de proveedor real `antigravity/<modelo>`. Esc cancela sin abrir nada.

### Ubicación de los Archivos de Configuración
- **Archivo maestro:** `C:\Users\diego\AppData\Local\gentle-shell\config\gentle-ai\profiles.json`
- **Settings del Orquestador:** `C:\Users\diego\.gentle-shell\agent\settings.json` (`defaultProvider`, `defaultModel`, `defaultThinkingLevel`).
- **Subagentes y Jueces:** `C:\Users\diego\.gentle-shell\agent\subagents.json` (`model_profiles`).

### Cómo AETHER activa un perfil
AETHER lanza Gentle Shell con un perfil **solo para esa terminal** y sin escribir ningún archivo global de Gentle Shell (ni `active` de `profiles.json`, ni `settings.json`, ni `subagents.json`, ni pins de repositorio). Lo hace en dos capas:

1. **Orquestador (flags de pi).** Lee `profiles.json` (solo lectura), toma el `orchestrator` del perfil y arranca `gentle-shell.cmd -- --session-id <id> -e <extensión> --model <modelo> --thinking <nivel>`. Un `model`/`effort` explícito en el mismo lanzamiento tiene prioridad sobre el del perfil. Estos flags son solo el respaldo para versiones antiguas: desde Gentle Shell 4.9.0 no bastan (ver «El orquestador aprobado se repone al arrancar», más abajo).
2. **Perfil completo, subagentes incluidos (extensión por lanzamiento).** No existe un `/gentle:profiles use <nombre>`; la vía equivalente a «Use in this session» es el registro de sesión documentado `gentle-pi.session-profile/v1` con `{"kind":"bind","origin":"user","name":<perfil>,"modelProfiles":<enrutamiento del perfil>}`. AETHER lo escribe así:
   - El binario lleva embebida la extensión `src-tauri/src/terminal/gentle_extension/aether-profile.ts` y la copia (solo si cambió) a `%LOCALAPPDATA%agent-radargentle-shellaether-profile.ts`. Se carga con `-e` solo en ese lanzamiento; no se instala en la configuración de Gentle Shell.
   - Justo antes de arrancar, el host deja un *handoff* de un solo uso `%LOCALAPPDATA%agent-radarlaunch<session-id>.json` = `{"profile":"<nombre>","createdMs":<n>}` (escritura atómica, nombres validados, solo en ese directorio).
   - En `session_start` la extensión calcula el id de sesión, lee y **borra** el handoff (por eso las sesiones hijas de los subagentes, con otro id, nunca se enlazan), ignora uno de más de 5 min (Gentle Shell tarda entre 9 y 48 s en llegar a `session_start` y más con la máquina cargada; 60 s descartaba lanzamientos reales), relee `profiles.json` (solo lectura), valida nombre y rutas (un registro inválido bloquearía los lanzamientos de subagentes, así que jamás se escribe uno) y añade el registro `bind` con `pi.appendEntry`. Ante cualquier discrepancia no enlaza nada y avisa con una línea.
   - Si no se puede preparar la extensión o el handoff (ruta con metacaracteres de `cmd`, disco), el lanzamiento se **rechaza** (`extension_unavailable`) en lugar de arrancar con subagentes en otro modelo.

### El orquestador aprobado se repone al arrancar

**Qué pasaba.** Desde gentle-pi 4.9.0 (instalado aquí el 2026-11-19), una sesión nueva cambia su orquestador al del perfil por defecto en su propio arranque (`extensions/gentle-ai.ts`, `switchLiveOrchestrator`). El perfil por defecto es el fijado en el repo, si lo hay, y si no el `active` de `profiles.json`. Ese cambio pisa `--model/--thinking`. Resultado observado: lanzamientos aprobados con `antigravity/gemini-4-neon`, `claude-opus-5-5` o `gpt-6-astra` corrieron todos en `claude-bridge/claude-sonnet-5-5` (orquestador de `claude-only-balanced`, el perfil activo). La extensión no estaba rota: enlazaba el perfil para los subagentes, pero nunca fijó el orquestador.

**Qué hace AETHER ahora.**

- El handoff lleva también el orquestador aprobado: `"orchestrator": {"model": "<proveedor>/<id>", "thinking": "<nivel>"}`. Es el modelo elegido en el lanzamiento o, si no se eligió ninguno, el del perfil.
- Un lanzamiento con modelo y **sin** perfil también carga la extensión y deja handoff (antes solo llevaba `--model`). Sin modelo ni perfil no se carga nada: valen los valores por defecto de Gentle Shell.
- En `session_start`, después de enlazar el perfil, la extensión repone el modelo con `pi.setModel` y el nivel con `pi.setThinkingLevel`. Las extensiones corren en orden de carga y `-e` va la última, así que esto ocurre después del cambio de Gentle Shell (en las sesiones reales, el cambio a sonnet queda registrado entre 1 y 2 s antes que nuestro registro `bind`).
- El acuse `<session-id>.ack.json` añade `"orchestrator": {"state": "applied" | "failed", "reason": <código>, "model": ..., "thinking": ...}` con lo que la sesión corre de verdad tras el intento. Para un lanzamiento sin perfil, el `state` del acuse es `no_profile`.
- Si el modelo no se puede aplicar, la sesión se queda como estaba, la extensión avisa en la terminal y el acuse lleva un código fijo: `unknown_model` (no está en el catálogo), `no_auth` (proveedor sin credenciales), `registry_unavailable`, `switch_failed`, `thinking_failed` o `bad_orchestrator`.
- El modelo solo no retiene la tarea inicial: lo que la retiene sigue siendo el enlace del perfil. La diferencia entre lo aprobado y lo efectivo se informa (ver `docs/aether-dispatch.md`).

**Verificado (ejecutando código real de Pi y gentle-pi 4.8.0, sin red ni credenciales, en directorios temporales):**
- `-e` acepta un `.ts` plano: Pi lo carga con jiti (documentado en `docs/extensions.md`; la sonda lo cargó con jiti).
- Con el `SessionManager` real de Pi y el lector de autoridad real de gentle-pi (`readSessionProfileAuthority`, `resolveSessionProfile`): tras el registro, el enrutamiento que ven los lanzamientos de subagentes es el del perfil (`explicit`, roles `gentle-ai-*`).
- Pruebas: `node --test scripts/aether-profile-extension.test.cjs` (extensión con un `pi` falso) y `cargo test --lib terminal::`.

**Inferido (leyendo el código, no probado de extremo a extremo):**
- Pi **no escribe el archivo de sesión hasta el primer mensaje del usuario**; un registro añadido en `session_start` solo está en memoria y gentle-pi no lo acepta sin corroboración en disco. La sonda lo mostró: antes del primer mensaje la autoridad figura *no disponible*; tras el primer mensaje (Pi vuelca todas las entradas) queda enlazada. Como los subagentes se lanzan durante un turno, ya después de ese volcado, debería bastar. No hay que re-añadir el registro en otro evento. *Corregido el 2026-11-24: bastaba para los subagentes, no para la barra de estado, que seguía mostrando el perfil por defecto; ver la sección siguiente.*
- El lector de gentle-pi es «independiente del orden de carga» y se relee en cada lanzamiento, por lo que el `session_start` de Gentle Shell no pisa nuestro registro `bind`.

**Corregido el 2026-11-23:** aquí se suponía que `-e` se cargaba antes que los paquetes. Las sesiones reales muestran lo contrario: el `session_start` de Gentle Shell corre antes que el de la extensión.

### El perfil se ve y rige desde el arranque, y el host de terminales es siempre el de esta compilación (2026-11-24)

**Qué pasaba.** Lanzamientos aprobados con un perfil y un modelo (por ejemplo `solo-gemini` + `antigravity/gemini-4-neon`) arrancaban mostrando el perfil por defecto (`claude-only-balanced`) y corrían en `claude-bridge/claude-sonnet-5-5`; el perfil solo aparecía al abrir `/profile`. El registro de la sesión real `00f0870b…` lo muestra: `model_change antigravity/gemini-4-neon` (los flags), 230 ms después `model_change claude-bridge/claude-sonnet-5-5` (el cambio propio de Gentle Shell), luego nuestro `bind solo-gemini`, y ningún cambio de vuelta: los mensajes siguientes son de Sonnet. Dos causas:

1. **Host de terminales viejo.** El host es un proceso aparte que sobrevive a Radar y a las recompilaciones. El que corría había arrancado el 2026-11-23 a las 18:44, antes del arreglo «El orquestador aprobado se repone al arrancar» (23:34), y es el host quien escribe la extensión y el handoff: seguía instalando su extensión antigua (sin reponer el orquestador) y un handoff sin `orchestrator`. El cliente reutilizaba cualquier host con el mismo `PROTOCOL_VERSION`.
2. **El registro solo no llega a la vista de gentle-pi.** gentle-pi 5 guarda el perfil de la sesión en un almacén en memoria; su barra de estado lo lee cada 2 s y sus lanzamientos solo creen un registro cuando el archivo de sesión ya lo contiene (Pi escribe ese archivo con la primera respuesta). El registro que añadía `pi.appendEntry` no tocaba ese almacén: hasta que algo lo releía (abrir `/gentle:profiles` lo hace) la barra mostraba el perfil por defecto, y antes de la primera respuesta los subagentes quedaban bloqueados.

**Qué hace AETHER ahora.**

- `build.rs` exporta `AETHER_TERMINAL_BUILD_ID`, el digest de `src/terminal` (lo que el host ejecuta), y el host lo devuelve en `hello` (`build`). Antes de un `spawn_launch`, un cliente que ve otra compilación (o ninguna, un host anterior a esto) le pide `shutdown`: si no tiene terminales vivas se cierra y el cliente arranca uno de esta compilación. Si tiene terminales vivas, un lanzamiento de Gentle Shell con perfil o modelo se **rechaza** (`host_stale`: «cierra esas terminales para que AETHER inicie un host nuevo») en vez de arrancar con la extensión antigua; los demás programas reciben la elección por línea de órdenes y siguen usando ese host.
- La extensión busca el adjunto de perfiles de gentle-pi de esa sesión (registro `Symbol.for('gentle-pi.session-profile.lifecycle')`, versión 1) y enlaza a través de él, como hace «Use in this session»; gentle-pi añade el registro y lo mantiene vigente antes de que exista el archivo de sesión. Luego publica el enlace en su almacén (`Symbol.for('gentle-pi:session-profile-bindings')`) y avisa a sus observadores. El acuse lleva `"published": true`. Si gentle-pi escribe el registro pero no lo adopta, el acuse falla con `not_adopted` y no se toca el modelo. Sin ese adjunto (otra versión del registro, o ninguno) se añade el registro como antes y `published` es `false`.

**Verificado (2026-11-24, con los módulos reales de gentle-pi 5.0.0 instalados, cargados con jiti en un directorio temporal, sin red):** con el perfil activo `claude-only-balanced` y un handoff `solo-gemini`, la extensión anterior deja la etiqueta de estado en `claude-only-balanced` y la autoridad de lanzamiento en *bloqueada* hasta volcar el archivo de sesión; la nueva da `solo-gemini (session)` y la autoridad `solo-gemini` desde el arranque, y siguen así tras el volcado. Pruebas: `node --test scripts/aether-profile-extension.test.cjs` (adjunto de gentle-pi simulado), `cargo test --lib terminal::client` (host falso de otra compilación) y `cargo test --test terminal_host an_idle_host_of_another_build` (host real que reemplaza al viejo).

**No verificado:**
- Un arranque real de `gentle-shell.cmd` con `-e` (hacerlo exige un modelo/credenciales, así que no se probó). La ventana del handoff es de 5 min: en arranques observados, Gentle Shell tardó entre 9 y 48 s en llegar a `session_start` tras crearse el archivo de sesión; con el perfil `codex-only` (2026-11-17), la terminal se quedó quieta a los 4 s y el acuse `bound` llegó a los 44 s. Por eso la tarea inicial espera el acuse en vez de descartarse, y el acuse a tiempo vale para una escritura posterior (`docs/aether-dispatch.md`).
- Que un subagente real use los modelos del perfil. **La prueba final es una sesión real con un subagente real** (lanzar desde AETHER con un perfil, pedir una delegación y comprobar el modelo del subagente).

**Riesgo de acoplamiento con las actualizaciones:** el formato `gentle-pi.session-profile/v1` y su lectura son internos de gentle-pi (documentados en su `docs/session-profile-format.md`, pero no una API para terceros). Una versión nueva que cambie el formato o la corroboración haría que el registro se ignore o se marque inválido (bloquea lanzamientos de subagentes hasta elegir un perfil o `/gentle:profiles clear`). Tras actualizar Gentle Shell, repetir la prueba final.

Para cambiar el perfil activo de forma **global** (fuera de AETHER, o desde un script automatizado; AETHER nunca lo hace):
1. Modificar el campo `"active": "<nombre-perfil>"` en `profiles.json`.
2. Actualizar `settings.json` con los datos de `orchestrator`.
3. Actualizar `subagents.json` con el mapeo de `model_profiles` correspondiente al perfil.
4. En sesiones interactivas de Gentle Shell, el usuario puede cambiar en caliente con el comando:
   ```text
   /gentle:profiles
   ```
