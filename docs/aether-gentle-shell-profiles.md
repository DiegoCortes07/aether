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

    QuotaOpenAI -->|Alta (Astra)| P3["🪐 astra-deepseek-hybrid\n(GPT-6 Astra + Terra + DeepSeek)"]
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
   - **Judges:** Judge A: DeepSeek Flash | Fix: Terra | Judge B: Astra (`high`)
   - **Perfil de Coste:** Bajo.

5. **`sol-deepseek-economy`** *(El caballo de batalla sin modelos flagship)*
   - **Orchestrator:** `openai-codex/gpt-6.1-sol` (thinking: `medium`)
   - **Worker:** `openai-codex/gpt-6.1-sol` (thinking: `medium`)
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
   - **Explore:** `openai-codex/gpt-6-luna`
   - **Verify & Lentes:** `openai-codex/gpt-6.1-sol`
   - **Judges:** Sol (A) / Terra (Fix) / Opus 5.5 (B).

8. **`opus-sol-cross`** *(Tanque Pesado Multimodelo)*
   - **Orchestrator:** `claude-bridge/claude-opus-5-5`
   - **Worker:** `openai-codex/gpt-6.1-sol`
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
    - **Orchestrator:** `openai-codex/gpt-6.1-sol`
    - **Worker:** `openai-codex/gpt-6.1-terra`
    - **Explore:** `openai-codex/gpt-6-luna`
    - **Verify:** `openai-codex/gpt-6.1-sol`.

11. **`claude-only-balanced`** *(Rutina habitual Anthropic)*
    - **Orchestrator:** `claude-bridge/claude-sonnet-5-5`
    - **Worker:** `claude-bridge/claude-sonnet-5-5`
    - **Explore:** `claude-bridge/claude-haiku-5-5`.

12. **`deepseek-only`** *(Puro DeepSeek Flash para todo)*
    - Todos los roles en `deepseek/deepseek-flash` con reasoning calibrado.

---

## 3. Integración Técnica en el Sistema

### Ubicación de los Archivos de Configuración
- **Archivo maestro:** `C:\Users\diego\AppData\Local\gentle-shell\config\gentle-ai\profiles.json`
- **Settings del Orquestador:** `C:\Users\diego\.gentle-shell\agent\settings.json` (`defaultProvider`, `defaultModel`, `defaultThinkingLevel`).
- **Subagentes y Jueces:** `C:\Users\diego\.gentle-shell\agent\subagents.json` (`model_profiles`).

### Cómo AETHER activa un perfil
AETHER lanza Gentle Shell con un perfil **solo para esa terminal**: lee `profiles.json` (solo lectura, nunca lo escribe), toma el `orchestrator` del perfil elegido y arranca `gentle-shell.cmd -- --session-id <id> --model <modelo> --thinking <nivel>` (flags de pi). Un `model`/`effort` explícito en el mismo lanzamiento tiene prioridad sobre el del perfil. No se escribe ningún archivo global de Gentle Shell, así que el perfil activo del usuario no cambia.

**Limitación:** el enrutamiento de subagentes del perfil (workers y jueces) **no** se aplica con este lanzamiento. Esos modelos los resuelve Gentle Shell con su propio perfil activo (`subagents.json`), que puede diferir del elegido. Solo el orquestador de esa terminal usa el modelo del perfil.

Para cambiar el perfil activo de forma global (fuera de AETHER, o desde un script automatizado):
1. Modificar el campo `"active": "<nombre-perfil>"` en `profiles.json`.
2. Actualizar `settings.json` con los datos de `orchestrator`.
3. Actualizar `subagents.json` con el mapeo de `model_profiles` correspondiente al perfil.
4. En sesiones interactivas de Gentle Shell, el usuario puede cambiar en caliente con el comando:
   ```text
   /gentle:profiles
   ```
