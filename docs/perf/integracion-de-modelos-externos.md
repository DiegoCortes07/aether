# Integración de modelos y agentes externos en AETHER

Informe de investigación (2026-12-07). Solo lectura: no cambia código, configuración ni dependencias. Rama
`aether/investigar-modelos-integrables-51d829`, base `97b6ca5`.

**Cómo leer las marcas de evidencia**

| Marca | Significado |
| --- | --- |
| `ruta:línea` | Lo leí en el repositorio en esta rama. |
| **[F]** | Página oficial abierta y leída. |
| **[S]** | Fragmento de búsqueda de un dominio oficial; no abrí la página completa. Tómalo como probable, no como comprobado. |
| **[2ª]** | Fuente secundaria (espejo, blog o guía de terceros). |
| **NO VERIFICADO** | No pude confirmarlo. No lo uses para decidir sin comprobarlo antes. |
| *(inferencia)* | Conclusión mía a partir de lo anterior, no un dato. |

No se envió ninguna credencial, no se llamó a ninguna API de pago y no se ejecutó ningún agente externo. Las cifras de
precios y cuotas cambian a menudo: todas deben revisarse antes de usarlas.

---

## 1. Resumen

**La integración es cerrada por las listas de motores, no por el transporte.** El runner nativo de las APIs ya acepta cualquier
URL. `ApiNativeRunner::new(wire, key, url, model, effort)` (`src-tauri/src/assistant/native_api.rs:76`) solo distingue tres
formatos de cable (`enum Wire { Anthropic, OpenAi, Deepseek }`, `native_api.rs:39`). Lo que cierra el sistema es esto:

- Cada proveedor fija su endpoint en una constante (`assistant_openai_api.rs:9`, `assistant_anthropic_api.rs:10`).
- DeepSeek solo acepta su base exacta (`deepseek_balance.rs:186-188`, `allowed()`).
- Los identificadores de motor están escritos a mano en muchos `match` y listas. `"openai-api"` aparece en 26 archivos de
  `src-tauri/src`, 13 de ellos fuera de pruebas: motor, modelos, precios, configuración, TUI, cuotas, evaluación y turno nativo.

Añadir un motor hoy cuesta lo mismo que costó `openai-api`. Fueron 607 líneas de proveedor (`5b83ec6`) más 221 líneas de cableado
en 8 archivos (`a85a05f`), además de la UI y la documentación.

**Recomendación, en tres capas, de menor a mayor riesgo:**

1. **Fase 0. Registro único de motores.** Sustituir las listas dispersas por una tabla de descriptores (id, cable, endpoint, cuenta
   de clave, catálogo, precio, límite de entrada, si tiene runner nativo). No añade ningún modelo, pero convierte cada motor
   siguiente en una fila más en lugar de un parche en 13 archivos.
2. **Fase 1. Motores de API compatibles con OpenAI o Anthropic**, con endpoints de una lista cerrada de preajustes, más servidores
   locales en loopback. Primeros candidatos: **OpenRouter** (un acceso a cientos de modelos, con nivel gratuito [S]), **Gemini API**
   por su endpoint compatible con OpenAI [S], **Ollama / LM Studio** en local (sin clave, sin coste por token) y **Kimi** por su
   endpoint compatible con Anthropic [F]. Dificultad **baja**: reutilizan `Wire::OpenAi` o `Wire::Anthropic`, y todas sus
   herramientas siguen pasando por el puente MCP y `Aether::dispatch_call`.
3. **Fase 2. Agentes CLI por ACP**, empezando por Gemini CLI y OpenCode, que ya están instalados en esta máquina. Dificultad
   **alta**. El cliente ACP existe, pero es privado de AGY (`assistant_agy.rs:226-231`), y cada agente trae herramientas propias que
   saltarían la puerta única si no se pueden desactivar. No está verificado para ninguno.

**Descartados por ahora:** GitHub Models (retirado el 30 de julio de 2026 [S]), Aider (no tiene MCP ni ACP [S]) y AWS Bedrock (firma
SigV4 en lugar de una clave Bearer; lo dejo para cuando haya una necesidad concreta).

**Fuera del alcance de este informe:** dar herramientas a AGY. Hoy `session/new` le envía `"mcpServers": []`
(`assistant_agy.rs:350`). Es el cambio más barato, pero pertenece a la otra misión en curso, que cambia el turno nativo de Claude,
AGY y el resto. Aquí solo se registra como dependencia.

---

## 2. Tabla de candidatos

Columna «Herramientas»: si el proveedor admite llamadas a funciones. Es lo que AETHER necesita para servir su catálogo por el puente
MCP. En todas las filas «baja» el plan mantiene la puerta única: el modelo solo ve las herramientas que lista el puente, y cada
llamada entra por `Aether::dispatch_call`.

### 2.1 APIs remotas

| Candidato | Tipo de acceso | Herramientas | Autenticación y cuota | Dificultad | Riesgos | Veredicto |
| --- | --- | --- | --- | --- | --- | --- |
| **OpenRouter** | Compatible con OpenAI, `https://openrouter.ai/api/v1/chat/completions` [S] | Sí [S] | Clave Bearer. Modelos `:free`: 20 peticiones/min y 50/día, 1000/día con créditos comprados [S] | **Baja**: `Wire::OpenAi` con otra URL, más una fila de registro | La calidad de las herramientas depende del modelo elegido. El precio por modelo varía y no se puede tabular estáticamente *(inferencia)*. Los datos pasan por un intermediario | **Fase 1**: un solo motor da acceso a muchos modelos |
| **Google Gemini API** | Compatible con OpenAI, base `https://generativelanguage.googleapis.com/v1beta/openai/` [S]; además API nativa | Sí [S] | Clave Bearer [S]. Cuota y precio: NO VERIFICADO | **Baja** | Las diferencias de la capa compatible (streaming de herramientas, `usage`) no están verificadas | **Fase 1** |
| **Kimi (Moonshot)** | Compatible con OpenAI **y** con Anthropic Messages [F] (`platform.kimi.ai/docs/guide/agent-support`) | Sí [F] | Clave. Precio: NO VERIFICADO. URL exacta `api.moonshot.ai/anthropic` solo en [2ª] | **Baja**: `Wire::Anthropic` | URL de base sin fuente oficial abierta | **Fase 1**, una vez confirmada la URL |
| **xAI Grok** | Compatible con OpenAI, `https://api.x.ai/v1` [S] | Sí [S] | Clave. `grok-4.7` a 2 USD / 6 USD por millón de tokens de entrada / salida [S] | **Baja** | Compatibilidad con Anthropic: NO VERIFICADO | Fase 1 opcional |
| **Groq** | Compatible con OpenAI, `https://api.groq.com/openai/v1` [S] | Sí [S] | Clave. Límites RPM/RPD/TPM/TPD [S]; cifras del nivel gratuito: NO VERIFICADO | **Baja** | Los límites del nivel gratuito pueden cortar turnos largos *(inferencia)* | Fase 1 opcional |
| **Z.ai GLM** | Compatible con Anthropic según [2ª] (`https://api.z.ai/api/anthropic`) | Sí [2ª] | Clave. Precio: NO VERIFICADO | **Baja** si se confirma | Sin fuente oficial | Pendiente de verificación |
| **MiniMax** | Compatible con Anthropic según [2ª] (`https://api.minimax.io/anthropic`) | Sí; `tool_choice` solo `auto` [2ª] | `x-api-key`. Precio: NO VERIFICADO | **Baja** si se confirma | Sin fuente oficial; `tool_choice` limitado | Pendiente de verificación |
| **Qwen (DashScope / Model Studio)** | Compatible con OpenAI [S] | NO VERIFICADO | Clave; base por región: NO VERIFICADO | **Baja / media** | Endpoint distinto por región | Pendiente de verificación |
| **Mistral La Plateforme** | API REST propia con llamadas a funciones [S]; compatibilidad con OpenAI: NO VERIFICADO | Sí [S] | Clave. Precio y base: NO VERIFICADO | **Media** si su formato no es compatible | Puede necesitar un `Wire` nuevo | Más adelante |
| **Together / Fireworks / Cerebras** | NO VERIFICADO (no investigados) | NO VERIFICADO | NO VERIFICADO | NO VERIFICADO | — | Revisar si OpenRouter no basta |
| **Azure OpenAI / AI Foundry** | NO VERIFICADO (no investigado) | NO VERIFICADO | Azure AD o clave por recurso: NO VERIFICADO | **Media** *(inferencia: endpoint por recurso y versión de API)* | Endpoint por cliente, no fijo | Solo con una necesidad concreta |
| **AWS Bedrock** | Converse API [S] | Sí, `toolUse` / `toolResult` [S] | IAM con firma SigV4 *(inferencia)*. Precio: NO VERIFICADO | **Alta**: firma, región y credenciales AWS | Nuevo tipo de credencial que custodiar | Descartado por ahora |
| **GitHub Models** | — | — | Retirado el 30 de julio de 2026 [S] | — | — | **Descartado** |

### 2.2 Servidores locales y pasarelas

| Candidato | Tipo de acceso | Herramientas | Autenticación y cuota | Dificultad | Riesgos | Veredicto |
| --- | --- | --- | --- | --- | --- | --- |
| **Ollama** | Compatible con OpenAI **y** con Anthropic `/v1/messages` (v0.14.0 o posterior) [S] | Sí, con streaming [S] | Sin clave en local; `OLLAMA_API_KEY` para su nube [S]. Sin coste por token en local | **Baja** | La calidad de las herramientas depende del modelo local. No está instalado en esta máquina (comprobado: `command -v ollama` falla) | **Fase 1**, primer motor local |
| **LM Studio** | Compatible con OpenAI [S] | Uso de herramientas documentado [S] | Local, sin clave | **Baja** | Compatibilidad con Anthropic: NO VERIFICADO | Fase 1, mismo preajuste local |
| **llama.cpp server / vLLM** | Compatibles con OpenAI *(inferencia, NO VERIFICADO)* | NO VERIFICADO | Local | **Baja** si se confirma | — | Cubiertos por el preajuste «local personalizado» |
| **LiteLLM proxy** | `/chat/completions` y `/v1/messages` [S] | Hereda las del backend [S] | Clave del propio proxy | **Baja** | Otro servicio que mantener; el dueño decide sus backends | Alternativa a OpenRouter para quien ya lo use |

### 2.3 Agentes CLI (ACP u otros)

La pregunta clave en todos es la misma: ¿puede correr sin interfaz, con **solo** el servidor MCP de AETHER y sus herramientas
propias desactivadas? Si no puede, sus herramientas actuarían fuera de `Aether::dispatch_call`, y eso rompe la puerta única. Para
ninguno de ellos está verificado.

| Candidato | Tipo de acceso | Herramientas | Autenticación y cuota | Dificultad | Riesgos | Veredicto |
| --- | --- | --- | --- | --- | --- | --- |
| **Gemini CLI** | ACP, `gemini --acp` [S] | MCP sí. Configuración `tools.core` (lista blanca) y `tools.exclude` [S]; que ACP la respete: NO VERIFICADO | Sesión de Google o clave | **Alta** | Herramientas propias si `tools.core` no se aplica. Instalado aquí (`command -v gemini`) | **Fase 2**, primer piloto |
| **OpenCode** | ACP, `opencode acp` [S]; ya responde turnos de AETHER como respaldo por `opencode run` (`assistant_opencode.rs:106-121`) | MCP configurable [S]; desactivar las propias: NO VERIFICADO | Según su configuración y proveedor | **Media / alta** | Hoy solo es respaldo por entorno (`AGENT_RADAR_ASSISTANT_FALLBACK=opencode`, `assistant_opencode.rs:41-47`) y deniega todas las acciones (`:12-24`). Instalado aquí | **Fase 2**, segundo piloto |
| **GitHub Copilot CLI** | ACP, `copilot --acp` (vista previa) [S] | NO VERIFICADO | Sesión de Copilot | **Alta** | Modo en vista previa. Instalado aquí | Fase 2, tras los pilotos |
| **Qwen Code** | ACP, `qwen --acp` [S] | NO VERIFICADO | Según configuración | **Alta** | Derivado de Gemini CLI *(inferencia)* | Fase 2 opcional |
| **Goose** | ACP, `goose acp` [S] | MCP por extensiones *(inferencia)* | Según el proveedor elegido | **Alta** | Puede usar Claude Code o Codex como proveedor y duplicar lo que AETHER ya tiene [S] | Más adelante |
| **Kimi CLI** | ACP, `kimi acp` [S] | NO VERIFICADO | Sesión de Kimi | **Alta** | `--acp` está obsoleto en favor del subcomando [S] | Más adelante; mejor su API (2.1) |
| **Mistral Vibe** | ACP, `vibe-acp` [S] | NO VERIFICADO | Clave de Mistral | **Alta** | — | Más adelante |
| **Cline CLI** | ACP, `cline --acp` [S] | Sí [S]; `--auto-approve` configurable [S] | Proveedor de Cline o clave | **Alta** | La autoaprobación no debe sustituir las confirmaciones de AETHER | Más adelante |
| **Cursor CLI** | `agent -p` [S]; `agent acp` solo en una guía [2ª] | Sí; `--force` ejecuta todo [2ª] | Sesión o `CURSOR_API_KEY`. Precio: NO VERIFICADO | **Alta** | `--force` va contra las confirmaciones escritas | Más adelante |
| **Factory Droid** | `droid exec` [S]; ACP: NO VERIFICADO | `--only-tools` y `--add-tools MCP:<s>` [S] | Según cuenta | **Alta** | Restringirlo a MCP parece posible [S], pero sin ACP necesita un parser propio | Más adelante |
| **Crush** | CLI con MCP stdio/http/sse y listas allow/deny [S] | MCP [S] | Según proveedor | **Alta** | Modo sin interfaz: NO VERIFICADO | Más adelante |
| **Aider** | CLI `--message` [S] | No tiene MCP ni ACP [S] | Clave del proveedor | — | No puede usar las herramientas de AETHER | **Descartado** |

### 2.4 Protocolo ACP (Agent Client Protocol)

- `session/new` recibe `cwd` y `mcpServers`. Cada servidor lleva `type`, `name`, `command`, `args` y `env` [F]
  (`agentclientprotocol.com/protocol/v1/session-setup`). En v1 el campo es obligatorio y en v2 opcional [S].
- Antes de una herramienta que lo requiera, el agente pide permiso con `session/request_permission` (opciones con `optionId`, por
  ejemplo `allow-once`). El cliente responde `selected` o `cancelled` [S].
- Adaptadores oficiales de ACP para Claude Code y Codex: NO VERIFICADO. AETHER ya integra esos dos motores directamente, así que no
  los necesita.
- MCP por HTTP/SSE dentro de ACP: NO VERIFICADO (solo confirmé stdio, que es lo que usa el puente de AETHER).

---

## 3. Lectura del código actual

### 3.1 Contrato de un motor

| Pieza | Dónde | Qué fija |
| --- | --- | --- |
| Trait `Provider` | `src-tauri/src/assistant.rs:1184-1212` | `name`, `model`, `readiness`, `with_model`, `effort`, `with_effort`, `native_runner()` (`:1200`, por defecto `None`), `meter_native_turn` (`:1204`), `run`, `run_streaming` |
| Trait `NativeRunner` | `src-tauri/src/aether/native_turn.rs` (`run_native`) | Corre el modelo con las herramientas del puente que describe `NativeRequest.mcp_config` |
| Elección del runner nativo | `native_turn.rs`, `Aether::native_engine` | `match` cerrado: `claude`, `openai`, `anthropic-api`, `openai-api`, `deepseek`; cualquier otro (incluidos `agy` y `auto`) usa el sobre JSON |
| Etiqueta de uso | `native_turn.rs`, `engine_label` | Lista literal; un id desconocido queda como `"unknown"` |
| Límite de llamadas | `native_turn.rs`, `calls_budget` | Solo Codex (`engine == "openai"`) |
| Runner nativo de API | `assistant/native_api.rs:39`, `:76` | `Wire { Anthropic, OpenAi, Deepseek }`; recibe la URL como parámetro |
| Endpoints | `assistant_openai_api.rs:9`, `assistant_anthropic_api.rs:10` y `:38-40`, `deepseek_balance.rs:15` y `:186-188` | Constantes fijas. El override de URL solo existe en pruebas (loopback) |
| Claves | `assistant/api.rs:14-32`, `deepseek_balance.rs:16-17`, `deepseek_balance/secret_service.rs:33` | Almacén de credenciales de Windows `aether-radar` / `<motor>-api-key`, con variable de entorno como respaldo |

### 3.2 Dónde está la lista de motores

Hay que tocar todos estos puntos para añadir un id:

- `assistant/engine.rs:128-133` `table()`, `:143` (APIs directas por `api::ENGINES`), `:100-107` `auto_chain`, `:378-386`
  `provider_for`, `:394` `limits_for` (presupuesto de entrada de 256 KiB por nombre), `:402-445` `order()`, `:481-484` errores.
- `persistence.rs:316` `is_valid`: los ids que se pueden guardar.
- `assistant/models.rs:126-128` `ALIASES`, `:136` `models_for`, `:167` `family()`: catálogos estáticos por motor.
- `assistant/pricing.rs:73-81` `price()` / `is_priced()`: solo `anthropic-api` y `openai-api`.
- `setup/provider.rs:12` (`ENGINES: [&str; 7]`), `setup.rs:231`, `tui/commands.rs:56-57` (`PROVIDER_USAGE`, `API_HELP`),
  `tui/chat/usage_card.rs:771-869`, `tui/keys.rs`, `tui/provider.rs`, `tui/quota.rs`, `aether.rs:653` y `:975` (nombres
  visibles), `adapters/capabilities.rs:51` y `aether/eval_live.rs:437` (`NATIVE_EVAL_ENGINES`).

La UI web (`ui/*.js`) no enumera motores: no hay coincidencias de `anthropic-api`. Todo está en Rust.

### 3.3 Herramientas y puerta única

- `aether/mcp_bridge.rs`: cada turno abre un endpoint IPC local con una etiqueta y un token de 256 bits (`new_label`, `new_token`).
  El CLI arranca `aether-tui --mcp-bridge --pipe <etiqueta> --token <token>` (`mcp_config`). La conexión se autentica comparando el
  token en tiempo constante (`constant_time_eq`) y verificando el usuario del par.
- `native_turn.rs`, `impl mcp_rpc::ToolHost for TurnTools`, `call`: toda llamada que no sea `offer_options`, `propose_tasks` o
  `web_research_intent` pasa por `self.aether.dispatch_call(...)`. Ese método aplica el modo plan, la regla de delegación, la
  mediación, la política y la pregunta al usuario. Si devuelve `ToolOutcome::Ask`, el turno se cancela y la respuesta queda en
  manos del usuario (`ASKED_RESULT`).
- `aether/native_tools.rs:25-35` `tools_for(plan, extra)`: en modo plan solo se listan `READ_ONLY_TOOLS`. `take_list_changed`
  notifica al cliente si el modo plan cambia durante el turno.
- APIs directas: AETHER actúa como cliente MCP, lista las herramientas antes de cada petición y termina con `tool_use` si el modelo
  llama a un nombre que el puente no listó, a una herramienta del servidor o a algo que no es una función
  (`docs/aether-providers.md`, sección «Anthropic API, OpenAI API and DeepSeek»).

**Consecuencia *(inferencia)*:** un motor de API compatible hereda las tres invariantes sin código nuevo de herramientas, porque
reutiliza el mismo bucle de `native_api.rs`. Un agente CLI solo las hereda si se demuestra que únicamente puede llamar a
`mcp__aether__*`. Es lo que hacen hoy los analizadores de flujo de Claude y Codex, que fallan en cerrado ante cualquier otra cosa.

### 3.4 ACP y OpenCode hoy

- AGY corre un `agy acp` persistente con un agente restringido (`tools: []`) y abre una sesión nueva por turno
  (`assistant_agy.rs:1-8`, `:234-238`). `session/new` envía `"mcpServers": []` (`assistant_agy.rs:350`, comprobado).
- `AcpWorker` (`assistant_agy.rs:226-231`) es privado. Reutiliza `PersistentChild` de `opencode_process.rs`, que sí es genérico
  para procesos stdio.
- OpenCode implementa `Provider` (`assistant_opencode.rs:106-121`) con
  `opencode run --standalone --agent radar-summarizer --model <p/m> --format json`. Solo se activa por variables de entorno como
  respaldo y no es un motor que se pueda elegir.

---

## 4. Plan de integración por fases

Cada fase se entrega sola, con sus pruebas y su documentación. Ninguna cambia `dispatch_call`, las confirmaciones escritas ni el
modo plan.

### Fase 0. Registro único de motores (refactor sin cambio de comportamiento)

**Objetivo:** que un motor nuevo sea una fila de una tabla, no un parche en 13 archivos.

- **Archivos:** nuevo `src-tauri/src/assistant/registry.rs` con `EngineDescriptor { id, label, kind (Cli | Api(Wire) | Acp),
  endpoint, key_account, env_fallback, catalog, pricing, input_limit, native }`. Consumidores: `assistant/engine.rs` (`table`,
  `provider_for`, `limits_for`, `order`), `persistence.rs:316`, `assistant/models.rs`, `assistant/pricing.rs`,
  `setup/provider.rs`, `tui/commands.rs`, `tui/provider.rs`, `tui/chat/usage_card.rs`, `aether/native_turn.rs`
  (`native_engine`, `engine_label`) y `aether/eval_live.rs`.
- **Pruebas:** una prueba de paridad que recorre el registro y comprueba que cada id actual sale con el mismo proveedor, límite,
  catálogo, precio y runner que antes. Además, la prueba diferencial del proyecto (salida pública antes y después idéntica) y las
  pruebas existentes de `assistant/engine.rs`, `native_turn/tests.rs` y `tui`.
- **Riesgos:** ítem 3, porque toca código compartido por todos los motores. Debe ir sola en su commit, con verificación
  independiente. **Coordinación:** `native_turn.rs` lo está cambiando la otra misión. Esta fase debe esperar a que se integre, o
  limitarse a los archivos que esa misión no toca.

#### Estado de la fase 0 (2026-12-08)

Primer corte hecho en `src-tauri/src/assistant/registry.rs`: una fila `EngineInfo` por motor (`auto`, `claude`, `openai`,
`deepseek`, `agy`, `anthropic-api`, `openai-api`) con su tipo, etiqueta, catálogo de modelos, lista de precios, variable de clave,
alias de `/key`, motor de API, identidad visual, marca de gasto, nota de transporte, si tiene turno nativo (`native`), si el host
cuenta sus llamadas (`counts_calls`) y si usa el límite de entrada grande (`large_context`). Ya leen de ella:

| Sitio | Qué dejó de listar a mano |
| --- | --- |
| `assistant/models.rs` | `models_for`, `family` y los alias (ahora por catálogo) |
| `assistant/pricing.rs` | `price` e `is_priced` |
| `assistant/api.rs` | `from_id`, `from_key_target` e `id` |
| `setup/provider.rs`, `setup.rs` (`guidance`), `setup/auth.rs` (`env_name`) | La lista de motores y las variables de clave |
| `persistence.rs` (`EngineSettings::is_valid`) | Los motores que se pueden guardar |
| `assistant/engine.rs` (`turn_effort`) | El esfuerzo bajo de Haiku, por catálogo Claude |
| `tui/quota.rs`, `tui/chat/usage_card.rs`, `tui/provider.rs`, `tui/keys.rs` | Filas de gasto y su marca, etiquetas e identidad, nota de transporte, alias de `/key` |
| `aether/native_turn.rs` (`calls_budget`, `engine_label`, `native_covers`, el contador de uso de las CLI por `kind == Cli`) | Qué motores tienen turno nativo, cuáles cuentan llamadas y cuáles se miden por turno |
| `assistant/engine.rs` (`limits_for`) | Los motores con límite de entrada de 256 KiB (las API directas, solo si están configuradas) |
| `tui/chat/panel.rs` (`choose_provider`) | Los nombres que acepta `/provider` |
| `tui/commands.rs` (`PROVIDER_USAGE`, `API_HELP`) | Siguen como texto fijo, con un orden distinto al del registro. Una prueba fija su texto y comprueba que nombra cada motor |

Las pruebas de fijación de `assistant/registry/tests.rs`, `turn_effort_pins` y los módulos `registry_pins` de `usage_card.rs`,
`tui/provider.rs` y `tui/keys.rs` usan valores escritos a mano, copiados del código anterior. Pasan con el código nuevo. El agente que las escribió informó que
también pasaban con el anterior; esa ejecución no se repitió de forma independiente.
El orden de las filas de gasto se fija con una prueba de comportamiento en `tui/quota/tests.rs`.

**Pendiente, a propósito.** Estos sitios siguen con código o listas propias porque son comportamiento (construir un proveedor,
la topología de respaldo), no son motores o migrarlos cambiaría lo que se ve:

| Sitio | Motivo |
| --- | --- |
| `aether/native_turn.rs` (`native_engine`: qué runner se construye) | Construye el runner de cada motor (`detect()`, disponibilidad, `provider_for`). Un motor nuevo añade su brazo aquí |
| `assistant/engine.rs` (`table`, `auto_chain`, `provider_for`, `order`, brazos de error) | Construyen proveedores y fijan la topología de respaldo; no son listas de ids puras |
| `aether/eval_live.rs` (`NATIVE_EVAL_ENGINES` y los proveedores de la evaluación en vivo) | Arnés de evaluación en vivo: excluye `openai-api` a propósito y construye proveedores reales |
| `aether.rs` (~656 y ~978) | Mapean el enum `Agent` (incluye `codex` y `opencode`, que no son motores) a ids de fuente y nombres visibles |
| `tui/chat/usage_card.rs` (`estimate_cost` y sus tarifas) | Tiene una segunda tabla de precios que no coincide con `pricing.rs`. Unificarlas cambiaría las cifras mostradas, así que es una decisión del dueño |
| `tui/chat/usage_card.rs` (`detect_provider_key`), `assistant/actions/launch.rs:15`, `assistant/native_api.rs` (`Wire::engine`) | Mezclan claves que no son motores (`codex`, `opencode`) o asignan programas a motores |

### Fase 1. Motores de API compatibles (OpenAI / Anthropic) y locales

#### Estado de la fase 1 (2026-12-08)

Primer motor hecho: `local`, con cualquier servidor compatible con OpenAI en el propio PC y Ollama por defecto. Guía en
[`docs/aether-local-engine.md`](../aether-local-engine.md).

- **Dirección:** `AETHER_LOCAL_URL` solo admite loopback por `http`. `localhost` se traduce a `127.0.0.1` sin consultar DNS.
- **Sin clave:** no se envía ninguna clave.
- **Modelo:** libre con `/model`.
- **Uso explícito:** solo se usa si se elige, y nunca cae a un motor en la nube.
- **Privacidad:** no se guardan transcripciones y no hay fila de gasto.
- **Herramientas:** el modelo usa las de AETHER por el puente MCP, y todas pasan por `dispatch_call`.

Prueba real en un portátil con RTX 3050 Ti de 4 GB y `qwen3:4b`:

- **Contexto:** el prompt nativo de AETHER ocupa unos 16 600 tokens, así que Ollama necesita `OLLAMA_CONTEXT_LENGTH` de 20 000 o más (por defecto usa 4096 y recorta en silencio).
- **Lentitud:** con 32 768 de contexto, un turno trivial tarda unos dos minutos.
- **Herramientas:** el modelo pequeño no siempre llama a la herramienta.

**Proveedor genérico (2026-12-08).** Las API compatibles con OpenAI son ahora filas del registro (`Compat` en
`assistant/registry.rs`, `assistant_compat.rs`). `local` usa ese mismo proveedor, sin cambiar su comportamiento. **OpenRouter** es
la primera fila remota: una línea `compat_engine!`, con la dirección fija `https://openrouter.ai/api/v1/chat/completions` (comprobada
en su referencia oficial), la clave por `/key openrouter` u `OPENROUTER_API_KEY` y el modelo libre.

- Las pruebas usan un servidor falso. La prueba real existe pero está marcada `#[ignore]` y no se ejecutó, porque no hay clave.
- El gasto todavía no se estima, aunque OpenRouter informa `usage.cost`.
- Cómo añadir otra API compatible: sección «Adding another compatible API» de `docs/aether-providers.md`.

**Manías y más filas (2026-12-08).** Cada fila compatible puede declarar `Quirks`, inspiradas en el `compat` de pi-ai: el campo de
tokens máximos, si se envía el uso en el streaming y si acepta el rol `developer`. El valor por defecto es el comportamiento
anterior. Hay cuatro filas nuevas, con la dirección comprobada en la documentación oficial de cada proveedor:

- `groq`: `https://api.groq.com/openai/v1/chat/completions`.
- `kimi`: `https://api.moonshot.ai/v1/chat/completions`, también con `/key moonshot`.
- `zai`: `https://api.z.ai/api/paas/v4/chat/completions`.
- `gemini`: `https://generativelanguage.googleapis.com/v1beta/openai/chat/completions`.

Kimi Code y el *coding plan* de Z.ai son productos aparte, con direcciones y claves propias, y no están en el registro.

**Coordinación con otras ramas (2026-12-08).**

- `aether/modelos-auto-y-panel-agentes-92de9e` (descubrimiento de modelos desde las CLI y archivos de caché) cambia
  `assistant/models.rs`, igual que esta rama:
  - Su `Catalogue` no tiene `Free`. Al integrar las dos ramas, debe añadir `Free => &[]` en `seed` y en `source_of`, y mantener
    `is_free` y `has_models` de esta rama.
  - Su descubrimiento no consulta APIs por HTTP. Para que las filas compatibles muestren sus modelos reales falta una fuente
    `GET {base}/models` por fila (con su clave). Esa fuente reutilizaría su copia guardada, su refresco en segundo plano y su
    última lista conocida, sin abrir la red al mostrar el selector.
- `aether/arreglar-la-cadena-de-proveedores-y-el-611e43` es una instantánea en pausa sobre un `main` antiguo. Toca `engine.rs`,
  `assistant_openai_api.rs`, `panel.rs` y `keys.rs`. Hay que rehacerla sobre el registro, no fusionarla tal cual.

Pendiente:

- Filas compatibles con Anthropic (MiniMax, o la vía Anthropic de OpenRouter), que el proveedor genérico todavía no admite.
- El descubrimiento de modelos por HTTP.
- El gasto a partir de `usage.cost` de OpenRouter.

**Objetivo:** uno o dos ids nuevos (por ejemplo `compat-openai` y `compat-anthropic`), cada uno con preajustes de una **lista
cerrada**, más un preajuste local restringido a loopback.

| Preajuste | Cable | Endpoint | Clave |
| --- | --- | --- | --- |
| OpenRouter | `Wire::OpenAi` | `https://openrouter.ai/api/v1` [S] | `aether-radar` / `openrouter-api-key` |
| Gemini | `Wire::OpenAi` | `https://generativelanguage.googleapis.com/v1beta/openai/` [S] | `aether-radar` / `gemini-api-key` |
| Kimi | `Wire::Anthropic` | NO VERIFICADO: confirmar en la documentación oficial antes de fijarlo | `aether-radar` / `kimi-api-key` |
| Local (Ollama, LM Studio, llama.cpp, vLLM) | `Wire::OpenAi` (o `Wire::Anthropic` en Ollama) | Solo `http://127.0.0.1:<puerto>` o `http://localhost:<puerto>` | Sin clave |

- **Archivos:** `assistant/native_api.rs` (constructor con el endpoint del descriptor), un proveedor genérico nuevo
  `assistant_compat_api.rs` derivado de `assistant_openai_api.rs` y `assistant_anthropic_api.rs`, `assistant/api.rs` (cuentas de
  clave), `assistant/models.rs` (modelo escrito por el usuario; sin catálogo estático para OpenRouter o local), `assistant/pricing.rs`
  (sin precio: se registra como «sin precio», nunca como gratis, igual que hoy), `tui/commands.rs` (`/provider`, `/key`), y
  `docs/aether-providers.md` más un `docs/aether-compat-api.md`.
- **Regla de seguridad:** la clave de un preajuste solo se envía a su host fijo. Una URL personalizada remota no entra en esta fase.
  Si el dueño la quiere, debe ser una decisión aparte (ver §5).
- **Pruebas:** servidor de pruebas en loopback, el mismo patrón que `assistant_openai_api.rs`. Deben cubrir el contrato de
  `tools` / `tool_calls`, el rechazo de una herramienta no listada (`tool_use`), que el modo plan solo lista herramientas de
  lectura, que una llamada que pide confirmación termina el turno en la pregunta, que la clave nunca aparece en errores ni registros,
  que se rechaza una URL fuera del preajuste o un `localhost` que resuelve fuera de loopback, y el uso con conteos desconocidos
  tratados como `null`.
- **Riesgos:** ítem 2 (credenciales a hosts nuevos) y ítem 6 (sin prueba real contra el proveedor). Los modelos pequeños o locales
  pueden llamar mal a las herramientas. Eso degrada la respuesta, pero no salta la puerta, porque el bucle ya falla en cerrado.

### Fase 2. Cliente ACP genérico y pilotos de agentes CLI

**Objetivo:** extraer el cliente ACP de AGY y probar con Gemini CLI y OpenCode si un agente externo puede trabajar **solo** con el
servidor `aether`.

- **Archivos:** nuevo `src-tauri/src/assistant/acp.rs` (cliente `initialize`, `session/new` con `mcpServers`, `session/prompt`,
  `session/update`, `session/request_permission`, `session/cancel`), extraído de `assistant_agy.rs` sin cambiar el comportamiento de
  AGY. Nuevos `assistant_gemini_cli.rs` y `assistant_opencode_acp.rs` con su analizador fail-closed. Se suman filas en el registro
  de la fase 0 y se añade `docs/aether-acp-agents.md`.
- **Regla de seguridad:** responder `cancelled` a toda `session/request_permission` y terminar el turno con `tool_use` ante
  cualquier `tool_call` cuyo nombre no sea del servidor `aether`, como ya hacen los analizadores de Claude y Codex. Así el agente
  nunca recibe permiso propio, y las confirmaciones siguen siendo las de `dispatch_call`.
- **Pruebas:** agente ACP falso (proceso `node` de pruebas, el patrón de las pruebas actuales). Debe cubrir que `session/new` lleva
  exactamente el servidor `aether`, que se cancela ante una herramienta ajena, que se deniegan los permisos, que se respetan la
  parada y el tiempo límite, y que no se filtran las variables `ANTHROPIC_API_KEY` y `OPENAI_API_KEY`. Además, una prueba en vivo
  marcada `#[ignore]` por agente, como las de Claude y Codex.
- **Riesgos:** ítem 2. Un agente que ejecute lecturas propias sin pedir permiso lo haría antes de que AETHER vea el evento. Es el
  mismo riesgo residual aceptado para Codex (`docs/aether-providers.md`, «Residual risk (Codex)»). Si el piloto no demuestra que las
  herramientas propias se pueden desactivar, el agente queda solo para respuesta sin herramientas o se descarta.
- **Dependencia:** cualquier cambio de AGY (incluido darle `mcpServers`) lo lleva la otra misión. Esta fase solo extrae el cliente
  cuando esa misión esté integrada.

### Fase 3. Opcional: pasarela y nubes empresariales

LiteLLM como preajuste, y Azure o Bedrock solo con una necesidad concreta del dueño. Bedrock requiere firma SigV4 y credenciales
AWS: es un tipo de secreto nuevo y su dificultad es alta.

---

## 5. Decisiones que necesita el dueño

1. **¿Fase 0 antes que modelos nuevos?** Recomiendo que sí: sin ella, cada motor repite el coste de `openai-api`. La alternativa es
   añadir un preajuste suelto ahora y aceptar ese coste.
2. **Primeros preajustes de la fase 1:** OpenRouter, Gemini, Kimi y Ollama local, o un subconjunto.
3. **URL personalizada remota:** ¿se permite que el usuario escriba cualquier endpoint compatible y que su clave viaje allí? Es
   flexible, pero abre la salida de credenciales a hosts arbitrarios. Recomiendo empezar solo con preajustes y loopback.
4. **Precio de modelos sin tabla** (OpenRouter, locales): ¿basta con «sin precio» o se quiere leer el coste que informe el
   proveedor, si lo informa? (NO VERIFICADO que OpenRouter lo informe.)
5. **Agentes ACP:** ¿se acepta el mismo riesgo residual que Codex (lecturas propias antes del descarte), o se exige demostrar que
   las herramientas propias quedan desactivadas antes de habilitarlos?
6. **`auto` y respaldo:** ¿los motores nuevos entran en `auto_chain` y en el respaldo, o, como las APIs directas actuales, solo se
   usan elegidos explícitamente? Recomiendo la elección explícita: tener una clave nunca cambia el motor.

---

## 6. Incógnitas

- Precios y niveles gratuitos de casi todas las APIs: NO VERIFICADO, salvo OpenRouter `:free` y xAI `grok-4.7` [S].
- URLs de base oficiales de Kimi (Anthropic), Z.ai, MiniMax y Qwen: solo [2ª] o sin confirmar.
- Fidelidad de las capas compatibles (streaming de `tool_calls`, `usage` con `include_usage`, conteos de caché) en Gemini,
  OpenRouter y Ollama: NO VERIFICADO. Las pruebas de la fase 1 usan servidores falsos; una prueba real con clave requiere permiso
  del dueño.
- Si Gemini CLI, OpenCode, Copilot CLI o Kimi CLI permiten desactivar sus herramientas propias en modo ACP: NO VERIFICADO.
- Si `agy` ejecuta servidores MCP recibidos en `session/new`: NO VERIFICADO. Lo resuelve la otra misión.
- Together, Fireworks, Cerebras, Azure, llama.cpp y vLLM: no investigados.
- Calidad real de las herramientas en modelos locales pequeños: no medida. Podría medirse con `aether/eval_live.rs`, añadiendo el
  motor a `NATIVE_EVAL_ENGINES` en la fase 1.
- Coste exacto de añadir un motor tras la fase 0: estimación *(inferencia)*, no medida.

## Fuentes

- Agent Client Protocol, configuración de sesión: https://agentclientprotocol.com/protocol/v1/session-setup [F]
- Kimi, soporte de agentes: https://platform.kimi.ai/docs/guide/agent-support [F]
- Gemini API, compatibilidad con OpenAI: https://aistudio.google.com/docs/openai [S]
- OpenRouter, modelos gratuitos: https://openrouter.ai/collections/free-models [S]
- Groq, compatibilidad con OpenAI: https://console.groq.com/docs/openai [S]
- xAI, precios: https://docs.x.ai/developers/pricing [S]
- Mistral, llamadas a funciones: https://docs.mistral.ai/inference/conversations/function-calling [S]
- Qwen / DashScope: https://www.alibabacloud.com/help/en/model-studio/compatibility-of-openai-with-dashscope [S]
- GitHub Models: https://docs.github.com/en/github-models [S]
- AWS Bedrock, uso de herramientas: https://docs.aws.amazon.com/bedrock/latest/userguide/tool-use-client-side.html [S]
- Ollama, compatibilidad con Anthropic: https://docs.ollama.com/api/anthropic-compatibility [S]
- LM Studio, compatibilidad con OpenAI: https://lmstudio.ai/docs/developer/openai-compat [S]
- LiteLLM, API unificada de Anthropic: https://docs.litellm.ai/docs/anthropic_unified/ [S]
- Gemini CLI, modo ACP: https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/acp-mode.md [S]
- OpenCode ACP: https://opencode.ai/docs/cli/acp/ [S]
- Qwen Code: https://qwenlm.github.io/qwen-code-docs/en/users/configuration/settings/ [S]
- Goose ACP: https://goose-docs.ai/docs/gdk/acp/ [S]
- GitHub Copilot CLI ACP: https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server [S]
- Kimi CLI ACP: https://github.com/MoonshotAI/kimi-cli/blob/main/docs/en/reference/kimi-acp.md [S]
- Mistral Vibe: https://docs.mistral.ai/vibe/code/use-vibe-in-other-ides [S]
- Cursor CLI: https://cursor.com/cn/docs/cli/reference/parameters [S]
- Cline CLI: https://docs.cline.bot/cli/cli-reference [S]
- Factory Droid: https://docs.factory.com/droid-exec/overview [S]
- Crush: https://github.com/charmbracelet/crush/blob/main/docs/config/README.md [S]
- Aider: https://aider.chat/docs/scripting.html [S]
