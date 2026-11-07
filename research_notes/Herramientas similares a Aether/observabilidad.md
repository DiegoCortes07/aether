# Observabilidad, monitorización y analítica para agentes de IA (y agentes de código)

> Estado: noviembre de 2026. Precios verificados en las fuentes citadas (octubre–noviembre de 2026) y en USD salvo que se indique. Donde el precio no es público se dice explícitamente.

---

## 1. Plataformas de observabilidad/evals: qué trazan, dónde corren, cuánto cuestan y si sirven para agentes de código

### Takeaway
El mercado está maduro y consolidado en dos capas: (a) plataformas de *tracing/eval* para apps LLM instrumentadas por SDK/OTel (LangSmith, Langfuse, Braintrust, Arize, Opik, Laminar, Weave), y (b) una capa emergente de observabilidad **nativa de agentes de código** que lee ficheros de sesión sin SDK (ClawMetry es el caso extremo, 32 runtimes). Casi todas trazan llamadas a modelo, herramientas, tokens/coste, latencia y errores; el linaje de subagentes y el *issue discovery* automático son ya tabla stakes en 2026; el control real (parar/relanzar) sigue siendo minoritario.

### Cited Findings

**Panorama y precios (comparativa independiente de octubre de 2026, datos de docs/pricing/licencias de cada vendor):**

| Producto | Tipo / licencia | Self-host | Precio publicado | Fuerte en |
|---|---|---|---|---|
| **Laminar** | OSS Apache-2.0 | Sí (Docker/Helm), gratis | Free 1 GB/7 d; Starter $30/mes (3 GB, luego $2/GB); Pro $150/mes (10 GB, luego $1,50/GB) — sin asientos | agentes largos, *Signals* + clustering, SQL, MCP server — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms) |
| **Langfuse** | MIT (salvo `ee/`) | Sí, gratis | Hobby 50k units; Core $29/mes; Pro $199/mes; Enterprise desde $2.499/mes; +$8/100k units | prompt management, OTel nativo, alertas — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms), [Langfuse pricing](https://langfuse.com/compare/langsmith) |
| **LangSmith** | Cerrado (SDK MIT) | Solo Enterprise | Developer $0 (5k traces, 1 seat); Plus $39/seat/mes (10k traces); Enterprise custom | LangChain/LangGraph, Studio, Engine — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms), [LangChain pricing](https://www.langchain.com/pricing) |
| **Braintrust** | Cerrado | Enterprise (data plane híbrido) | Starter $0 (1 GB, 10k scores, 14 d); Pro $249/mes (5 GB, 50k scores); luego $3/GB | evals en CI, experimentos — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms) |
| **Arize Phoenix / AX** | ELv2 (source-available) / cerrado | Phoenix sí, gratis | Phoenix $0; AX Free 25k spans/1 GB/15 d; AX Pro $50/mes (50k spans, 10 GB) | OpenInference, Alyx + Signal — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms), [Arize Phoenix](https://arize.com/phoenix) |
| **Opik (Comet)** | Apache-2.0 | Sí, gratis | Free cloud 25k spans/60 d/10 miembros; Pro $19/mes (100k spans), luego $5/100k | OSS con evals y optimizer — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms) |
| **Datadog LLM Obs.** | Cerrado | No | Free 40k LLM spans/15 d; Pro $160/mes anual (100k spans), luego $3,50/10k | APM + agentes en un solo monitor — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms) |
| **AgentOps** | Cerrado (SDK) | Enterprise | Basic $0 (5k eventos); Pro desde $40/mes; Enterprise custom | replay, coste en 400+ LLMs — [AgentOps](https://www.agentops.ai), [Inference.net](https://inference.net/content/agentops-alternatives) |
| **Maxim AI** | Cerrado | No público | Business $49/seat/mes según su pricing | simulación + eval + observabilidad — [Augment Code](https://www.augmentcode.com/tools/best-ai-agent-observability-tools) |
| **LangWatch** | Apache-2.0 | Sí (docker compose) | Free 50k eventos/14 d; Growth €29/core-seat/mes + 200k eventos, €5/100k extra | evals + simulación multi-agente, "Langy" — [LangWatch pricing](https://langwatch.ai/pricing) |
| **W&B Weave** | Cerrado | Enterprise | Free 1 GB; Pro $60/mes; Enterprise custom | sesiones/turnos/subagentes nativos — [Mintlify](https://www.mintlify.com/library/best-ai-observability-tools), [W&B Weave](https://wandb.ai/site/weave) |
| **Fiddler** | Cerrado | Enterprise (VPC/on-prem) | Observabilidad desde $0,002/trace; free sin observabilidad; Enterprise custom | guardrails en tiempo real + compliance — [Mintlify](https://www.mintlify.com/library/best-ai-observability-tools) |
| **Splunk Agent Observability (ex-Galileo)** | Cerrado | Splunk on-prem/cloud | Desde ~$100/mes (1,2M spans/año, anual); nuevo producto solo por quote | guardrails Luna, evaluación barata a escala — [Splunk](https://www.splunk.com/en_us/blog/learn/best-agent-observability-platforms.html) |

- **Laminar** publica una tabla comparativa propia (declara el conflicto de interés) con estos precios y unidades de facturación, y advierte que las trazas de agentes con contexto reenviado cuestan muy distinto según el modelo de cobro — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms)
- **Laminar** integra explícitamente Claude Code, Codex y OpenCode además de Claude Agent SDK, OpenAI Agents SDK, etc.; su debugger permite que Claude Code/Cursor/Codex lean una ejecución vía CLI y la re-ejecuten con caché — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms)
- **Langfuse** fue adquirida por **ClickHouse en enero de 2026**; el core sigue MIT y self-hosteable, pero el self-host *soportado* de Enterprise queda ligado a un contrato de ClickHouse Cloud/BYOC/Private — [Mastra](https://mastra.ai/articles/langfuse-vs-langsmith), [TrueFoundry](https://www.truefoundry.com/blog/langfuse-vs-langsmith)
- **Langfuse** lanzó **Monitors/Alerts** el 19 de junio de 2026: umbrales sobre coste, score y latencia, notificando a Slack, webhook o GitHub Actions; disponible en Cloud y en self-hosted v4 **sin límite de alertas** en self-host — [Langfuse changelog](https://langfuse.com/changelog/2026-06-19-monitors), [Langfuse docs](https://langfuse.com/faq/all/llm-observability)
- **Langfuse** traza agentes de código: Claude Code y Codex vía *lifecycle hooks*, GitHub Copilot vía su export OTel nativo, y Cursor, Kiro, OpenCode y Augment Code vía integraciones dedicadas — [Langfuse blog](https://langfuse.com/blog/2024-07-ai-agent-observability-with-langfuse)
- **LangSmith** incluye alertas nativas configurables, *Polly* (asistente para leer trazas grandes), *Insights Agent* (patrones de uso y modos de fallo) y **Engine**, que agrupa fallos recurrentes, diagnostica causa raíz y propone el fix — [LangSmith platform](https://www.langchain.com/langsmith-platform), [Arize vs LangSmith](https://arize.com/compare/arize-vs-langsmith)
- **Arize** tiene **Alyx**, agente de ingeniería dentro del producto que investiga trazas en lenguaje natural y propone evaluadores (con confirmación humana antes de aplicar cambios), y **Signal**, que revisa producción y agrupa fallos emergentes no predefinidos; alertas a PagerDuty y Slack — [Arize vs LangSmith](https://arize.com/compare/arize-vs-langsmith)
- **Arize** expone CLI, skills y MCP servers para operar AX desde Claude, Cursor o Codex — [Dynatrace Hub](https://www.dynatrace.com/hub/detail/arize-ax-ai-observability)
- **AgentOps** sigue siendo SDK-first (`pip install agentops`): "infinite loops and recursive thought detection" figura como 🚧 (en construcción) en su README, junto a "token limit overflow flags" — [GitHub AgentOps](https://github.com/agentops-ai/agentops)
- **Galileo dejó de existir como marca**: Cisco anunció la intención de compra el 9 de abril de 2026, la cerró el 22–28 de mayo de 2026 y el producto se renombró **Splunk Agent Observability** el 7 de agosto de 2026; los precios legacy de Galileo no aplican a clientes nuevos — [Cisco](https://blogs.cisco.com/news/cisco-announces-the-intent-to-acquire-galileo), [Failproof](https://befailproof.ai/answers/galileo-cisco-acquisition), [Splunk](https://www.splunk.com/en_us/blog/leadership/splunk-observability-galileo.html)
- **Helicone** (gateway Apache-2.0, Free 10k req/mes, Pro $79/mes, Team $799/mes) fue **adquirida por Mintlify en marzo de 2026 y pasó a modo mantenimiento** (solo fixes de seguridad, bugs y modelos nuevos); el signup cloud está deshabilitado y el código sigue self-hosteable — [LangWatch blog](https://langwatch.ai/blog/top-10-llm-observability-tools-complete-guide-for-2026), [Morph](https://www.morphllm.com/comparisons/braintrust-alternatives)
  - **Conflicto**: la propia web de Helicone indicaría que ya no forma parte de Mintlify. No pude verificar la página primaria de Helicone en esta sesión; tratar el estado exacto como incierto, pero **no recomendable como apuesta nueva**.
- **Opik** es la alternativa Apache-2.0 más directa a Langfuse: self-host gratis, threads, agent graph para ADK/LangGraph, evaluación y un *Agent Optimizer* (GEPA, few-shot bayesiano, evolutivo) — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms)
- **Datadog** acepta OTLP con convenciones GenAI 1.37+ u OpenInference, pero **descarta spans sin `gen_ai.operation.name` o `gen_ai.provider.name`**, y su agrupación de fallos recurrentes ("Patterns") corre semanalmente por defecto — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms)
- **Braintrust** ofrece servidor MCP nativo para que un agente de código consulte trazas de producción — [Monte Carlo](https://montecarlo.ai/blog-agent-observability-tools)
- **W&B Weave** trata sesiones, turnos, pasos, herramientas y subagentes como conceptos de primer nivel, y dice que agentes de código como Claude Code pueden conectarse a Weave para iterar — [W&B Weave](https://wandb.ai/site/weave)
- **Prefactor** (Dev free 5k spans; Startup $49/mes; Scaleup $199/mes) y **Logfire/Raindrop/Confident AI/HoneyHive** completan la cola larga; 15 de 16 plataformas comparadas por Prefactor trazan coste por llamada o ejecución — [Prefactor](https://prefactor.tech/compare/agent-observability-evaluation-platforms)
- **Portkey** (gateway, MIT) y **LiteLLM** cubren el caso "observabilidad sin tocar el agente" a nivel de proxy: Free 10k logs/mes, Production $49/mes — [Confident AI](https://www.confident-ai.com/knowledge-base/compare/best-ai-prompt-management-tools-with-llm-observability-2026)
- **Ninguna de estas plataformas instrumenta el harness de un agente de código ajeno**: dependen de que el agente emita OTel, de hooks, o de leer sus ficheros. Langfuse advierte que las trazas pueden no mostrar el contexto completo ensamblado y que hooks desactivados localmente dejan actividad sin registrar — [Braintrust](https://www.braintrust.dev/articles/best-coding-agent-observability-tools)

### Inferences
- El eje de diferenciación ya no es "ver trazas" sino **quién interpreta las trazas por ti** (Signal/Engine/Alyx/flags de ClawMetry) y **cuánto cuesta almacenar contexto reenviado** (de ahí el pricing por GB comprimido de Laminar).
- Para un usuario individual con Claude Code/Codex el precio y el modelo de despliegue de estas plataformas son absurdos: están pensados para equipos con apps propias instrumentadas, no para "mi CLI en mi portátil".
- La consolidación (ClickHouse→Langfuse, Cisco→Galileo, Mintlify→Helicone) indica que la capa de tracing se está convirtiendo en *feature* de plataformas de datos/APM; la capa de **agente de código local** aún no está consolidada.

### Gaps
- **Keywords AI**: no encontré página de precios ni documentación primaria fiable en esta sesión. No puedo afirmar precio, licencia ni estado. Verificar directamente en keywordsai.co antes de citarlo en el informe.
- **AgentOps**: no pude confirmar si soporta agentes de código (Claude Code/Codex) o solo frameworks instrumentados; su web y README hablan de CrewAI/Agno/OpenAI Agents SDK/LangChain/Autogen, no de CLIs.
- Precios de **Maxim AI** ($49/seat) y **Fiddler** ($0,002/trace) provienen de artículos de terceros, no de las páginas de pricing primarias (no accedidas aquí).
- No hay datos públicos de cuota de mercado ni de ingresos para ninguna de estas plataformas.

---

## 2. Herramientas específicas para agentes de código: qué muestran y qué no

### Takeaway
Hay un ecosistema OSS muy activo y barato (ccusage 19,3k★, Claude-Code-Usage-Monitor 8,8k★, decenas de dashboards) que **lee ficheros locales y muestra coste/tokens/sesiones**, pero casi todo es *read-only*, retrospectivo y mono-proveedor. Solo un puñado (ClawMetry, AI Observer, agentlytics, tokscale) es multi-runtime, y solo ClawMetry añade gobernanza.

### Cited Findings

**ccusage y familia**
- **ccusage** (`npx ccusage`, MIT, **19,3k estrellas**, 907 forks, ~2.900 commits) lee datos locales y genera informes diario/semanal/mensual/sesión; soporta **18 fuentes**: Claude Code, Codex, OpenCode, Amp, Droid, Codebuff, Hermes, pi-agent, Goose, OpenClaw, Kilo, Kimi, Qwen, GitHub Copilot CLI, Gemini CLI, **Antigravity**, Grok Build CLI y ZCode — [GitHub ccusage](https://github.com/ccusage/ccusage)
- ccusage incluye `blocks` (ventanas de 5 h de Claude), `statusline` (integración con la status bar de Claude Code, beta), desglose por modelo, `--instances` por proyecto, `--offline` y overrides de pricing — [GitHub ccusage](https://github.com/ccusage/ccusage)
- Limitación documentada por sus usuarios: **el coste se calcula desde ficheros locales**, así que el total se fragmenta entre máquinas y no cuadra con la cuenta — [issue #222](https://github.com/ccusage/ccusage/issues/222)
- **Claude-Code-Usage-Monitor** (Maciek-roboblog, MIT, **8,8k★**, 461 forks): monitor de terminal en tiempo real con predicciones y avisos de límite, pensado para sesiones de 5 h — [GitHub](https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor)
- **tokscale**: soporta Claude Code, OpenCode, OpenClaw, Codex, Gemini CLI, **Cursor**, AmpCode, Factory Droid, Kimi y Pi — [Starmorph](https://blog.starmorph.com/blog/ai-token-throughput-tracking-tools)
- **agentlytics** (~359★): dashboard unificado con KPIs, heatmaps, streaks, análisis por proyecto y "Team Relay"; todo local — [Starmorph](https://blog.starmorph.com/blog/ai-token-throughput-tracking-tools)
- **toktrack** (~71★): TUI con 3 pestañas y **preserva el histórico aunque el CLI borre los ficheros de sesión** — [Starmorph](https://blog.starmorph.com/blog/ai-token-throughput-tracking-tools)
- **SessionWatcher**: app de barra de menú (macOS) / taskbar (Windows) para Claude Code y Codex, seguimiento de ventana de 5 h, **$1,99 pago único** — [SessionWatcher](https://sessionwatcher.com/guides/codex-usage-dashboard)
- **Codextime**: `npx` que sube metadatos (tokens, modelos, timestamps) a un dashboard cloud con ranking público; declara no subir prompts, respuestas ni código — [Codextime](https://codexti.me)
- **Zest**: plugin de Claude Code + dashboard de equipo por ingeniero con modelos, tokens, skills y PRs resultantes — [Zest](https://meetzest.com/for/claude-code-analytics)

**Dashboards que leen `~/.claude`**
- **claude-code-dashboard (CAST)**: 18 páginas, local-first, lee `~/.claude/cast.db` y `~/.claude/projects/`, con salud de hooks, fiabilidad de agentes y analítica de coste; "zero cloud dependency and zero telemetry" — [GitHub](https://github.com/ek33450505/claude-code-dashboard)
- **claude-code-analytics** (sujankapadia): captura y archiva conversaciones, dashboard React con sesiones activas en vivo, búsqueda híbrida FTS5 + embeddings, similitud entre sesiones e "AI-powered insights" — [GitHub](https://github.com/sujankapadia/claude-code-analytics)
- **claude-stats / claude-sessions** (dev.to): parsea JSONL de `~/.claude/projects/` con Python stdlib, sin API keys; statusline con dos pasadas (contexto actual + coste acumulado) y hooks `SessionStart`/`PreToolUse`/`PostToolUse`; comandos `/ui:session`, `/ui:cost`, `/ui:perf`, `/ui:context` — [DEV](https://dev.to/slima4/i-built-a-real-time-dashboard-for-claude-code-because-i-kept-losing-track-of-my-sessions-2m54)
- **karanb192/claude-code-hooks** (572★): hooks + marketplace instalable con safety, coste, observabilidad y productividad — [GitHub topics](https://github.com/topics/claude-code-hooks)

**Nativo del proveedor**
- **Claude Code** tiene `/usage`, statusline, sistema de hooks (`SessionStart`, `PreToolUse`, `PostToolUse`, `Notification`, `Stop`) y export **OpenTelemetry** con `CLAUDE_CODE_ENABLE_TELEMETRY=1`; los hooks `Notification` con matcher `permission_prompt` avisan cuando una aprobación lleva ~6 s esperando, e `idle_prompt` cuando han pasado ~60 s desde que terminó — [DEV](https://dev.to/gabrielanhaia/how-an-ide-knows-your-coding-agent-is-waiting-on-you-hooks-bells-and-guesses-2l79), [Last9](https://last9.io/coding-agent-observability)
- **Claude Code** (Team/Enterprise) tiene dashboard en `claude.ai/analytics/claude-code`: LOC aceptadas, tasa de aceptación, DAU, sesiones, leaderboard y export CSV; los clientes API ven spend y líneas en `platform.claude.com/claude-code`. Para tokens/coste por ingeniero, la doc remite a OTel o al spend report — [Claude Code docs](https://code.claude.com/docs/en/analytics), [Zest](https://meetzest.com/for/claude-code-analytics)
- Existe una petición abierta (issue #33978) para un comando nativo `claude usage`; la gente está usando proxies locales que interceptan cabeceras para escribir `~/.claude/usage-status.md` — [GitHub issue](https://github.com/anthropics/claude-code/issues/33978)
- **Codex CLI** exporta métricas, logs y trazas OTel; hay un dashboard de Grafana (ID 25338) que muestra sesiones, turnos, tokens (incluidos reasoning y cache hits), fiabilidad y latencia de tool calls, percentiles, TTFT, distribución de sandbox policy y resultados de aprobación — [Grafana](https://grafana.com/grafana/dashboards/25338-codex)
- **Codex Usage Tracker** (196★, MIT): herramientas MCP locales + dashboard para investigar tokens, créditos, coste, caching y patrones de hilos; "local-first", SQLite — [GitHub](https://github.com/douglasmonsky/codex-usage-tracker)
- **OpenCode** tiene soporte OTel experimental y plugins: `opencode-sentry-monitor` (Sentry), integración documentada con SigNoz (dashboard pre-construido de tokens/tool calls/sesiones) y con Last9; `opencode-token-monitor` expone tools `token_stats`, `token_history`, `token_export` — [SigNoz](https://signoz.io/docs/opencode-observability), [Sentry](https://sentry.io/cookbook/monitor-opencode-with-sentry), [GitHub](https://github.com/Ainsley0917/opencode-token-monitor)
- **opencode-stats** (`oc-stats`): TUI en Rust que lee la SQLite local o exports JSON y muestra tokens, coste estimado, distribución por modelo/proveedor y heatmap de 365 días — [lib.rs](https://lib.rs/crates/opencode-stats)
- **OpenCode** publica además rankings públicos de uso de modelos (`opencode.ai/data`), con porcentajes diarios y volúmenes de tokens — [OpenCode Data](https://opencode.ai/data)
- **Antigravity**: el CLI tiene `/usage` (alias `/quota`) con panel TUI de cuotas por modelo, `AI credits` en la statusline y aviso de cuota baja; en el IDE, los tokens aparecen al pasar el ratón sobre la tarjeta de un modelo — [Antigravity docs](https://antigravity.google/docs/cli/commands/usage), [Antigravity docs credits](https://antigravity.google/docs/cli/credits)
- La cuota de Antigravity es **opaca y motivo de fricción**: los hilos del foro piden un dashboard con usado/límite/restante/reset y se quejan de bloqueos semanales tras uso ligero; la propia doc de planes indica que el límite mide "trabajo del agente", no número de prompts — [Foro Google](https://discuss.ai.google.dev/t/feature-request-transparent-model-quota-token-usage-dashboard-pro-plan/122684), [CloudZero](https://www.cloudzero.com/blog/google-antigravity-pricing)
- **antigravity-usage** (MIT): CLI que lee cuotas, gestiona multi-cuenta, hace `doctor`/`status` y un comando `wakeup` para "no desperdiciar cuota" — [GitHub](https://github.com/skainguyen1412/antigravity-usage)
- **GitHub Copilot / VS Code** exporta telemetría GenAI, pero **retiene contenido de prompts y argumentos de herramientas por defecto**: solo modelo, tokens y duración salvo que se active la captura de contenido — [Dash0](https://www.dash0.com/knowledge/opentelemetry-genai-semantic-conventions-explained)

**Multi-runtime local (competencia directa)**
- **AI Observer** (tobilg): backend de observabilidad **self-hosted, binario único, OTel-compatible**, para Claude Code, Gemini CLI, Codex CLI, GitHub Copilot y OpenCode; dashboard en vivo por WebSocket, builder de dashboards con widgets, y **modo file-watcher** que lee ficheros de sesión sin configurar OTLP — [GitHub](https://github.com/tobilg/ai-observer)
- **ClawMetry**: 30–32 runtimes (Claude Code, Codex, Cursor, Copilot, Gemini CLI, OpenCode, Antigravity, Aider, Cline, Devin, Goose, Hermes, Kimi…), sin SDK, leyendo los session stores; timeline, replay tool-by-tool, coste, subagentes, crons, memoria — [GitHub](https://github.com/vivekchand/clawmetry), [ClawMetry](https://clawmetry.com)

### Inferences
- La "tabla de la verdad" que un usuario espera (sesiones, coste, tokens, herramientas, errores) ya está cubierta muchas veces a nivel de fichero local; el valor añadido no está ahí.
- El hueco real es **correlación**: casi todas estas herramientas miran *una* sesión o *un* runtime. Ninguna modela relaciones entre sesiones concurrentes, mismo repo, mismos ficheros.
- La fiabilidad de los datos es estructuralmente mala: sesiones borradas, hooks desactivados, `cost: 0` como placeholder, fragmentación multi-máquina, cuotas de suscripción sin factura por sesión.

### Gaps
- No encontré ninguna herramienta que calcule coste real facturado para planes de suscripción (Max/Pro/Ultra); todo es "API-equivalent" y los propios vendors lo advierten — [Braintrust](https://www.braintrust.dev/articles/best-coding-agent-observability-tools)
- Sin datos verificables de estrellas/actividad para Cursor, Windsurf o Kiro más allá de que ClawMetry/Langfuse/tokscale los soportan.
- No hay estadísticas públicas de cuántos desarrolladores usan cada uno de estos monitores.

---

## 3. ¿Quién combina observabilidad con control (parar, escribir, relanzar) y quién solo visualiza?

### Takeaway
Casi todo el mercado **solo visualiza**. El control real existe en tres nichos: (1) plataformas de gobernanza local que enganchan hooks para aprobar/denegar/matar (ClawMetry, Pushary), (2) herramientas de desarrollo que editan estado y reanudan (LangSmith Studio, debugger de Laminar), y (3) guardrails de runtime en plataformas enterprise (Fiddler, Splunk/Galileo) que bloquean inputs/outputs. La combinación "veo + paro + escribo + relanzo desde el mismo sitio, multi-agente" no está resuelta.

### Cited Findings
- **ClawMetry** es el caso más completo: *approval queue* (bloquear tool calls por política), *tool catalog policy + pre-execution gate*, límites de presupuesto con alertas, *kill switch*, y "Fix-with-AI"/"Self-Evolve findings". El gate y el kill switch están en el plan **Pro ($19/node/mes en promo, $39 de tarifa)**; la approval queue y los budget limits, en Starter — [ClawMetry pricing](https://clawmetry.com/pricing)
- ClawMetry describe su modelo como "Discover. Observe. Govern." y sitúa approvals, budgets y kill switch explícitamente en "Govern" — [ClawMetry](https://clawmetry.com)
- **Pushary** vende un *kill switch* desde el móvil: para Claude Code, Codex, Cursor y Hermes vía hooks; mientras está activo deniega incluso lo que la política auto-aprueba, y la sesión **no se reanuda sola**. Planes de agente desde **$9,99/mes** con 3 días de prueba; los clientes MCP "reciben notificaciones pero no pueden ser parados igual" — [Pushary](https://pushary.com/ai-agent-kill-switch)
- **Claude Code** permite que un hook `PreToolUse` **deniegue una llamada antes de ejecutarse**, y Cursor, Codex y GitHub Copilot ofrecen el mismo punto de enganche — [ArmorCode](https://www.armorcode.com/blog/put-the-permission-check-outside-your-ai-coding-agent)
- Los hooks `Notification` de Claude Code **solo observan**: la referencia dice que no pueden bloquear ni modificar notificaciones — [DEV](https://dev.to/gabrielanhaia/how-an-ide-knows-your-coding-agent-is-waiting-on-you-hooks-bells-and-guesses-2l79)
- **LangSmith Studio** (ex-LangGraph Studio) permite visualizar el grafo, poner breakpoints, **editar el estado y reanudar desde un checkpoint** — control real, pero de desarrollo y solo para grafos LangGraph — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms)
- **Laminar** ofrece un debugger que un agente de código (Claude Code/Cursor/Codex) maneja por CLI: lee la traza, edita el código y re-ejecuta sirviendo el prefijo desde caché — control indirecto vía *coding agent*, no un botón "parar" — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms)
- **Harness AgentTrace** se posiciona explícitamente contra "solo observar": pipeline en tres niveles (cliente para guardrails sin salto de red, agente de plataforma para presupuestos y rate limits, servidor para patrones agregados); `harness-sdk` y `harness-evals` son Apache-2.0 — [Harness](https://www.harness.io/blog/introducing-agent-trace)
- **Fiddler** y **Splunk Agent Observability (Galileo)** venden guardrails que **interceptan y bloquean** inputs/outputs antes de que lleguen al usuario o al sistema; en Galileo, "Agent Control" sustituye a "Galileo Protect" — [Fiddler](https://www.fiddler.ai/solutions/insurance), [Failproof](https://befailproof.ai/answers/galileo-cisco-acquisition)
- **Langfuse** puede disparar GitHub Actions desde una alerta, lo que permite automatizar una respuesta, pero no controla el proceso local del agente — [Langfuse changelog](https://langfuse.com/changelog/2026-06-19-monitors)
- **Nimbalyst** añade una "capa de confianza de workspace" sobre los permisos de Claude Code (allow/deny/additionalDirectories) — control de permisos, no observabilidad de sesiones — [Nimbalyst docs](https://nimbalyst.com/docs/open-safe-private-secure/permissions-and-safety)
- El resto (Langfuse, LangSmith, Braintrust, Arize, Opik, Datadog, AgentOps, Weave, LangWatch, Maxim, Laminar en su capa OSS) **no ofrece parar ni relanzar** un agente: son planos de lectura/analítica, con la excepción del Studio de LangSmith — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms), [LangSmith platform](https://www.langchain.com/langsmith-platform)

### Inferences
- "Control" en este mercado significa cosas muy distintas: matar el proceso (Pushary), denegar una tool call (hooks/políticas), bloquear un input (guardrails de proxy) o editar estado y reanudar (Studio). Nadie unifica las cuatro.
- El control *fiable* solo es posible donde ya hay un punto de intercepción: hooks del harness, proxy de API o runtime propio. Un monitor externo sin hooks solo puede matar el proceso del SO.
- La franja $9–19/mes por nodo (ClawMetry, Pushary) ya está ocupada; competir por precio contra eso es difícil, competir por **modelo de mundo** no.

### Gaps
- No pude verificar si ClawMetry puede **escribir** en la sesión (enviar un prompt correctivo) o solo aprobar/denegar/matar. Su web habla de "human-in-the-loop enforcement" y "Fix-with-AI", pero no queda claro si el fix se aplica al agente o al código.
- No encontré ninguna herramienta que **relance** una sesión de Claude Code/Codex automáticamente tras detectar un atasco, salvo el bucle de debug de Laminar (que relanza código, no la sesión del CLI).
- Sin datos de fiabilidad/uptime del kill switch de Pushary ni de ClawMetry.

---

## 4. ¿Hay un asistente/LLM que interprete los datos y responda preguntas sobre el estado del sistema?

### Takeaway
Sí, y es la principal frontera competitiva de 2026: Alyx (Arize), Polly + Insights Agent + Engine (LangSmith), Langy (LangWatch), flow-1/Signals (Laminar) y el "Fix-with-AI" de ClawMetry convierten trazas en respuestas o en acciones propuestas. Pero **casi todos operan sobre trazas de aplicaciones instrumentadas, no sobre el estado de un portátil con varios CLIs de código**.

### Cited Findings
- **Alyx** (Arize AX) responde en lenguaje natural ("¿qué se rompió en esta traza?", "¿qué experimento tuvo mejor accuracy?", "¿por qué bajó este eval?") y usa herramientas como `find_in_trace`, `get_span_data`, `jq/grep-json` y `get_trace_preview` para navegar trazas de 70 spans con cientos de miles de caracteres — [Arize blog](https://arize.com/blog/ai-agent-feedback-loop-arize-alyx), [YouTube](https://www.youtube.com/watch?v=A9jO593bUEY)
- **Alyx** también hace descubrimiento de patrones cross-trace (agrupar, categorizar errores con LLM, construir dataset, experimentar) y propone evaluadores, con confirmación humana antes de aplicar cambios — [Arize](https://arize.com/blog/ai-agent-feedback-loop-arize-alyx), [Arize vs LangSmith](https://arize.com/compare/arize-vs-langsmith)
- **LangSmith** tiene tres capas: **Polly** (asistente para entender trazas grandes), **Insights Agent** (patrones de uso y modos de fallo + resumen ejecutivo) y **Engine** (agrupa fallos, encuentra causa raíz en trazas y código, propone el fix, vigila regresiones) — [LangSmith platform](https://www.langchain.com/langsmith-platform)
- **Laminar** lanzó **flow-1**, un modelo propio de "trace intelligence": en un benchmark de 523 trazas difíciles reporta F1 0,835 frente a 0,816 de GPT-6-sol, a ~1/20 del coste por traza; alimenta *Signals* (instrucción en lenguaje natural + JSON schema → evento estructurado, con backfill histórico y clustering) — [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms)
- **LangWatch** tiene **Langy**, que ayuda a planificar tests; la gestión de prompts sigue siendo "engineering-led" — [Confident AI](https://www.confident-ai.com/knowledge-base/compare/best-ai-prompt-management-tools-with-llm-observability-2026)
- **ClawMetry** ofrece "Brain feed", "Self-Evolve findings" y "Fix-with-AI" en Pro — es lo más cercano a "pregúntale a tu sistema local qué pasó" — [ClawMetry pricing](https://clawmetry.com/pricing)
- **Braintrust** tiene "Topics" para agrupar logs y un servidor MCP para que un agente consulte trazas; **Maxim** tiene simulación de agentes vía HTTP sin modificar el código — [Arize](https://arize.com/compare/signal-vs-langsmith-engine-vs-braintrust-topics), [Augment Code](https://www.augmentcode.com/tools/best-ai-agent-observability-tools)
- Varios productos ya asumen que **el consumidor del dato es otro agente**: Arize AX se opera desde Claude/Cursor/Codex por CLI/skills/MCP, Laminar expone SQL por MCP/CLI/API, Braintrust tiene MCP nativo — [Dynatrace Hub](https://www.dynatrace.com/hub/detail/arize-ax-ai-observability), [Laminar](https://laminar.sh/article/top-6-agent-observability-platforms)
- **No encontré** ningún asistente que responda "¿qué está haciendo ahora mismo mi máquina, qué sesiones colisionan y qué permiso lleva 10 minutos esperando?" cruzando varios CLIs locales. ClawMetry es lo más próximo, pero su unidad es el runtime/sesión, no el sistema.

### Inferences
- El patrón ganador no es "chatbot sobre logs" sino **modelo + schema**: Laminar convierte una instrucción en un evento consultable; eso es más barato y repetible que preguntar a un LLM general cada vez.
- Un asistente local tiene una ventaja que ninguno explota: puede razonar sobre **estado del sistema** (procesos, ficheros, git, permisos) que nunca llega a la traza.
- El coste del LLM juez es el freno: de ahí los modelos destilados (Luna de Galileo, flow-1 de Laminar, evaluadores pequeños).

### Gaps
- Sin información pública sobre latencia/coste real de Alyx, Polly o Langy por consulta.
- No pude verificar si "Fix-with-AI" de ClawMetry aplica cambios automáticamente o solo propone.

---

## 5. Tendencias: OpenTelemetry GenAI, convenciones de tracing de agentes, A2A/MCP y por qué importa el coste por sesión

### Takeaway
OTel GenAI se ha convertido en el denominador común, pero **sigue en estado "Development" y sin release oficial**, lo que deja margen a formatos propietarios y a los lectores de ficheros locales. Los propios harness de código (Claude Code, Codex, Copilot) ya emiten OTel, lo que hace viable "observar sin SDK" — pero con contenido recortado por defecto. En paralelo, A2A y MCP se consolidan como la capa de interoperabilidad, y el coste por sesión se vuelve la métrica de gestión porque las suscripciones planas ocultan la factura real.

### Cited Findings
- Las convenciones **GenAI y MCP de OpenTelemetry se movieron a un repositorio dedicado (`semantic-conventions-genai`) en la v1.42.0, el 12 de junio de 2026**, para iterar más rápido que el core; las páginas antiguas son redirects — [Dash0](https://www.dash0.com/knowledge/opentelemetry-genai-semantic-conventions-explained)
- A 21 de agosto de 2026 el repositorio sigue marcado **Development y sin release oficial**; no hay timeline público de estabilización — [TrueFoundry](https://www.truefoundry.com/blog/opentelemetry-genai-semantic-conventions), [Greptime](https://greptime.com/blogs/2026-05-09-opentelemetry-genai-semantic-conventions)
- Aun así, los atributos de model-call y tool-call "se asentaron" a principios de 2026; los de agentes y multi-agente siguen menos estables; existe `OTEL_SEMCONV_STABILITY_OPT_IN` para doble emisión durante transiciones — [Decagon](https://decagon.ai/glossary/what-are-opentelemetry-genai-semantic-conventions), [DEV](https://dev.to/x4nent/opentelemetry-genai-semantic-conventions-the-standard-for-llm-observability-1o2a)
- **Claude Code exporta métricas y logs OTel, con soporte de trazas en beta; Codex exporta métricas y eventos de log para requests, tool calls y sesiones; VS Code Copilot exporta telemetría GenAI con contenido retenido por defecto** — [Dash0](https://www.dash0.com/knowledge/opentelemetry-genai-semantic-conventions-explained)
- Datadog fue de los primeros en soportar nativamente las convenciones GenAI v1.37+; Elastic reporta que el 85% de organizaciones usan alguna forma de GenAI para observabilidad y que el 89% de usuarios de OTel en producción consideran la compliance del vendor "crítica" o "muy importante" — [Greptime](https://greptime.com/blogs/2026-05-09-opentelemetry-genai-semantic-conventions)
- **A2A** cumplió un año en abril de 2026 con **más de 150 organizaciones**, v1.0 a principios de 2026 e integración en Google Cloud, Azure AI Foundry/Copilot Studio y AWS Bedrock AgentCore; es **complementario a MCP** (A2A = agentes entre sí; MCP = agentes a herramientas/datos), ambos bajo Linux Foundation — [Linux Foundation](https://www.linuxfoundation.org/press/a2a-protocol-surpasses-150-organizations-lands-in-major-cloud-platforms-and-sees-enterprise-production-use-in-first-year), [NiteAgent](https://niteagent.com/blog/a2a-protocol-guide-2026)
- A2A añadió Agent Cards firmadas (identidad criptográfica) y **AP2** (pagos entre agentes, 60+ organizaciones) — [NiteAgent](https://niteagent.com/blog/a2a-protocol-guide-2026)
- **Coste por sesión**: los propios observabilidad advierten que el coste "API-equivalent" de una sesión de suscripción **no representa la factura**; el dato útil es la atribución por sesión/tarea/PR, no el total — [Braintrust](https://www.braintrust.dev/articles/best-coding-agent-observability-tools)
- Modelos de cobro muy distintos hacen que la misma carga cueste órdenes de magnitud distinto: a 1M eventos, Langfuse ~$101/mes frente a LangSmith ~$2.514/mes (cálculo de un tercero, con supuestos) — [Morph](https://www.morphllm.com/comparisons/langfuse-vs-langsmith)
- Antigravity factura por "trabajo del agente", no por prompt: un mismo prompt puede consumir cuota muy distinta según planificación/thinking/ejecución, lo que rompe cualquier contabilidad ingenua por mensaje — [CloudZero](https://www.cloudzero.com/blog/google-antigravity-pricing)
- La observabilidad de agentes de código se define ya como una disciplina propia: registrar **qué hizo** (sesiones, trazas, tool calls, subagentes, reglas/skills cargadas), **qué costó** (tokens, cache hits/misses, $ o créditos) y **qué produjo** (ticket, PR, CI, retrabajo), y unirlos — [XTrace](https://xtrace.ai/blog/coding-agent-observability)
- Presión de mercado: se reporta que ~85% de despliegues GenAI corren sin observabilidad y que el mercado crece ~30% anual (dato agregado por un vendor, no primario) — [AIMultiple](https://aimultiple.com/agentops)

### Inferences
- Estandarizar por OTel es la apuesta segura de integración, pero **no resuelve el caso local**: OTel requiere que el harness exporte, y el contenido viene recortado. Leer ficheros de sesión sigue siendo la única vía 100% universal y sin cooperación del agente.
- Mientras GenAI semconv siga en Development, cualquier producto que dependa solo de OTel tendrá que mantener mapeos por vendor; un "modelo del mundo" propio puede normalizar por encima.
- El coste por sesión importa menos como factura que como **señal de atasco**: una sesión que quema tokens sin producir diff es exactamente el patrón que Aether quiere detectar.

### Gaps
- No hay cifras públicas de adopción de OTel GenAI entre usuarios individuales de agentes de código (solo entre organizaciones).
- No encontré una convención estándar para **linaje de subagentes** en OTel GenAI (los atributos de agente existen pero su semántica multi-agente sigue inestable).
- Sin datos de cuántos harness emiten trazas (no solo métricas) a noviembre de 2026: Claude Code está en beta, Codex parece métricas/logs.

---

## 6. Gap de mercado que Aether podría ocupar

### Takeaway
El hueco no es "ver sesiones" ni "matar un agente" — ambos están cubiertos. El hueco es **un modelo del mundo local que entienda relaciones entre sesiones, agentes, ficheros y permisos, y que convierta esa comprensión en alertas y acciones sin instrumentar nada**. ClawMetry es el competidor más cercano y ya ocupa "local-first + multi-runtime + gobernanza", así que Aether debe ganar en *correlación*, *permisos pendientes* y *coste cero/cloud cero*, no en número de runtimes.

### Cited Findings
- **ClawMetry ya cubre el 80% de la tesis de Aether**: 30–32 runtimes, sin SDK, lee session stores, coste/tokens, subagentes, crons, memoria, approval queue, budget limits, anomaly detection y kill switch — [GitHub](https://github.com/vivekchand/clawmetry), [ClawMetry pricing](https://clawmetry.com/pricing)
- Pero ClawMetry es **de pago por nodo** para los runtimes que importan (Starter $19 lista/$9 promo; Pro $39/$19), y su **plan Free solo cubre OpenClaw, NVIDIA NemoClaw, Goose y Qwen Code — no Claude Code, Codex ni Cursor** — [ClawMetry pricing](https://clawmetry.com/pricing)
- ClawMetry sincroniza a cloud por defecto salvo que se ejecute `clawmetry connect` o `CLAWMETRY_OFFLINE=1`; el contenido va cifrado E2E pero el **metadata operativo (hostname, modelos, tokens, coste, nombres de tools) viaja en claro** — [ClawMetry pricing](https://clawmetry.com/pricing), [ClawMetry blog](https://clawmetry.com/blog/datadog-vs-clawmetry)
- ClawMetry instala un **daemon** y su rollout multi-máquina sigue siendo "per-machine install"; no hay Helm chart — [ClawMetry](https://clawmetry.com), [ClawMetry pricing](https://clawmetry.com/pricing)
- El resto del ecosistema local es **read-only y mono-propósito**: ccusage y familia (coste), AI Observer (trazas), SessionWatcher (límites), Pushary (kill switch), Nimbalyst (permisos). Ninguno correlaciona sesiones entre sí — [ccusage](https://github.com/ccusage/ccusage), [AI Observer](https://github.com/tobilg/ai-observer), [Pushary](https://pushary.com/ai-agent-kill-switch)
- Las plataformas enterprise **no pueden observar un CLI ajeno sin cooperación**: dependen de SDK, proxy, hooks u OTel, y advierten de puntos ciegos cuando los hooks están desactivados — [Braintrust](https://www.braintrust.dev/articles/best-coding-agent-observability-tools), [Langfuse blog](https://langfuse.com/blog/2024-07-ai-agent-observability-with-langfuse)
- El dolor de permisos está documentado: hooks `permission_prompt` a los ~6 s, `idle_prompt` a los ~60 s, y un draft de especificación de estado de terminal (`idle`/`working`/`done`/`blocked`/`error`, revisión 0.4 del 10 de octubre) que aún no es universal — [DEV](https://dev.to/gabrielanhaia/how-an-ide-knows-your-coding-agent-is-waiting-on-you-hooks-bells-and-guesses-2l79)
- Los fallos de agentes de código son **silenciosos** (HTTP 200, sin excepción): "un run que hizo catorce tool calls innecesarias parece idéntico a uno limpio" — el argumento central de Harness AgentTrace, y el mismo que justifica alertas de atasco/bucle — [Harness](https://www.harness.io/blog/introducing-agent-trace)
- Existe evidencia académica a gran escala sobre desalineación desarrollador-agente en **20.574 sesiones reales**, con sesgo de selección hacia usuarios de SpecStory/Entire.io — [arXiv](https://arxiv.org/html/2605.29442v1)
- La cuota de Antigravity y los límites de suscripción son opacos incluso para usuarios de pago, con quejas de bloqueos semanales tras un solo prompt — [Foro Google](https://discuss.ai.google.dev/t/feature-request-transparent-model-quota-token-usage-dashboard-pro-plan/122684), [Soporte Google](https://support.google.com/gemini/thread/403203601/antigravity-limits-with-google-ai-ultra-at-100-for-all-models?hl=en)

### Inferences
- **Posicionamiento defendible para Aether**: "el único que entiende lo que pasa *entre* tus agentes". Colisiones de ficheros, dos sesiones en el mismo repo, un subagente esperando permiso mientras el padre cree que avanza, un bucle que no gasta tokens pero no progresa.
- **Ventajas estructurales** frente a ClawMetry: sin daemon, sin cuenta, sin cuota por nodo, sin metadata a la nube, y gratis para los runtimes que la gente usa (Claude Code/Codex/OpenCode).
- **Ventaja frente a las plataformas**: no exige instrumentar nada; funciona con el harness que sea y con el contenido completo (los ficheros de sesión no recortan prompts como Copilot).
- **Riesgo**: ClawMetry tiene 30+ runtimes, device hardware, cloud y un fundador muy visible; competir en amplitud es perder. Competir en profundidad de correlación y en experiencia de escritorio sí es viable.
- **Otra oportunidad**: el "asistente que responde sobre el estado del sistema" aplicado a lo local (no a trazas de producción) no lo tiene nadie; combinar Señales tipo Laminar (instrucción → evento) con estado de máquina sería un diferenciador real.

### Gaps
- No pude verificar cuántos usuarios/instalaciones tiene ClawMetry (solo "966k+ installs, 136+ países, 436★ en GitHub, #5 Product Hunt" según su propia web, no auditado) — [ClawMetry](https://clawmetry.com/runtimes/codex)
- No hay datos públicos del tamaño de mercado de "observabilidad local para agentes de código"; todo lo disponible es gasto agregado en herramientas de IA.
- Sin evidencia de que los usuarios individuales paguen por observabilidad local: el ecosistema dominante es gratis (ccusage, SessionWatcher a $1,99). El precio de ClawMetry ($9–19/nodo) es el único comparable y no es público su ARR.
