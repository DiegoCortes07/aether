# Frameworks, SDKs y runtimes para sistemas multiagente (estado: noviembre 2026)

> Alcance: frameworks y runtimes para **construir** agentes, más protocolos de interoperabilidad. Se separa explícitamente de **productos para usar** agentes (apps de escritorio, control planes de agentes CLI), que se tratan en la última sección. Contexto de comparación: Aether (Rust + Tauri, bucle propio con modelo del mundo, historial, catálogo cerrado de herramientas, 6 pasos / 3 llamadas por paso, confirmaciones en Rust, auditoría y políticas de peligro).

---

## 1. ¿Qué frameworks/SDKs existen y cuál es su modelo de ejecución, persistencia, HITL, permisos, observabilidad, subagentes, streaming, multi-proveedor, lenguaje, madurez y licencia?

### Takeaway

El mercado de 2026 se consolidó en torno a **cuatro paradigmas**: grafo/estado explícito (LangGraph, ADK 2.0, workflows de Microsoft Agent Framework), **handoffs/agents-as-tools** (OpenAI Agents SDK), **roles/equipos** (CrewAI, Agno) y **harness opinionado sobre un runtime** (Deep Agents, Pydantic AI Harness, Claude Agent SDK, Harness Agent de Microsoft). Casi todos son Python/TypeScript, casi todos MIT o Apache-2.0, y casi todos han convergido en las mismas tres piezas: checkpoints durables, interrupciones para aprobación humana y trazas OpenTelemetry.

### Cited Findings

**LangGraph (LangChain)**
- Se define como "low-level orchestration framework and runtime for long-running, stateful agents": grafos de estado compartido con nodos y aristas, mezclando pasos deterministas y pasos guiados por LLM; no prescribe prompts ni arquitectura — [docs.langchain.com](https://docs.langchain.com/oss/python/langgraph/overview).
- Capacidades declaradas: persistencia con checkpoints y reanudación, human-in-the-loop (pausar, inspeccionar/editar estado, continuar), memoria de corto y largo plazo, streaming de tokens y de actualizaciones de estado — [docs.langchain.com](https://docs.langchain.com/oss/python/langgraph/overview).
- 1.0 GA: release `1.0.0` publicada el 2025-10-17 — [GitHub release](https://github.com/langchain-ai/langgraph/releases/tag/1.0.0); la línea 1.2.x seguía publicando parches en octubre de 2026 (1.2.19, 30-oct-2026) — [releasealert.dev](https://releasealert.dev/github/langchain-ai/langgraph).
- Licencia MIT en la librería; el despliegue gestionado es un producto comercial aparte (LangSmith Deployment) — [Firecrawl, tabla comparativa](https://www.firecrawl.dev/blog/best-ai-agent-frameworks); [docs LangGraph](https://docs.langchain.com/oss/python/langgraph/overview).
- La propia documentación separa capas: Deep Agents (harness con planning, subagentes, filesystem y gestión de contexto) sobre LangGraph, LangChain como framework de agentes, LangGraph como runtime y LangSmith como observabilidad — [docs.langchain.com](https://docs.langchain.com/oss/python/langgraph/overview).
- `create_react_agent` quedó deprecado en v1 a favor de `create_agent` de LangChain — [docs.langchain.com](https://docs.langchain.com/oss/python/releases/langgraph-v1/index.html).

**Microsoft Agent Framework (MAF)**
- Es el **sucesor directo** de Semantic Kernel y AutoGen, "created by the same teams"; combina las abstracciones de AutoGen con estado por sesión, tipado, middleware y telemetría de Semantic Kernel — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/).
- Cuatro áreas: Agents (con herramientas y servidores MCP), **Harness Agent** ("opinionated agent with batteries-included capabilities for long, multi-step tasks — planning and todo tracking, context compaction, file access and memory, don't-ask-again tool approval, and observability"), Workflows (funcionales y **graph-based**, con rutas de ejecución explícitas) e Integrations — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/).
- Lenguajes: .NET, Python y Go; **Go está en public preview** (Go 1.26+) y no implementa agentes declarativos, CodeAct ni workflows funcionales — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/).
- Proveedores: Microsoft Foundry, Anthropic, Azure OpenAI, OpenAI, Ollama y otros — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/).
- Licencia MIT — [Firecrawl, tabla comparativa](https://www.firecrawl.dev/blog/best-ai-agent-frameworks).
- Un análisis secundario sitúa su 1.0 GA el 3 de abril de 2026 (dato de tercero, no confirmado en la página oficial de overview) — [The AI Rankings](https://theairankings.com/best-ai-agent-frameworks).
- La documentación advierte explícitamente que el framework **no** implementa mitigaciones de IA responsable por ti: hay que añadir metaprompts, filtros y sistemas de seguridad propios — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/).

**OpenAI Agents SDK**
- Primitivas mínimas: Agents (LLM + instrucciones + tools), **handoffs** y **agents-as-tools**, guardrails; bucle integrado que continúa hasta completar la tarea — [openai.github.io](https://openai.github.io/openai-agents-python/).
- Incluye sesiones (capa de memoria persistente), human-in-the-loop, tracing integrado, MCP, sandbox agents (especialistas en workspaces aislados con sesiones reanudables), realtime y voice — [openai.github.io](https://openai.github.io/openai-agents-python/).
- Distingue explícitamente "usar la Responses API y ser dueño del bucle" frente a "dejar que el runtime gestione turnos, ejecución de tools, guardrails y sesiones" — [openai.github.io](https://openai.github.io/openai-agents-python/).
- Python-first y TypeScript; licencia MIT — [Firecrawl, tabla comparativa](https://www.firecrawl.dev/blog/best-ai-agent-frameworks).

**Google ADK (Agent Development Kit)**
- Framework open-source code-first; Python, TypeScript, Go, Java y Kotlin; **Apache-2.0**; 22.1k estrellas y 5.147 commits en el repo Python — [github.com/google/adk-python](https://github.com/google/adk-python).
- ADK 2.0 añade **Workflow Runtime** graph-based con routing, fan-out/fan-in, bucles, retry, gestión de estado, nodos dinámicos, human-in-the-loop y workflows anidados, más un **Task API** para delegación agente-a-agente multi-turno — [github.com/google/adk-python](https://github.com/google/adk-python).
- Tool confirmation flow (HITL) para bloquear la ejecución de una tool hasta confirmación explícita; despliegue a Cloud Run o Vertex AI Agent Engine; cadencia de release ~quincenal — [github.com/google/adk-python](https://github.com/google/adk-python).
- ADK TypeScript 2.0 está GA con graph workflows — [adk.dev](https://google.github.io/adk-docs/).
- Origen de A2A y con integración AG-UI de primera parte — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).

**CrewAI**
- Modelo de ejecución por **equipos con roles**: proceso `sequential` (por defecto) o `hierarchical` con `manager_llm`/`manager_agent` que delega y valida resultados — [docs.crewai.com](https://docs.crewai.com/en/concepts/crews).
- Persistencia: **checkpointing** automático con backends JSON o SQLite, disparadores por evento (`task_completed`), retención configurable y `Crew.from_checkpoint()` para reanudar; además replay desde una task concreta por CLI — [docs.crewai.com](https://docs.crewai.com/en/concepts/crews).
- Memoria corta/larga/entidad, cache de tools, `max_rpm`, callbacks por paso y por task, streaming (`stream=True`) — [docs.crewai.com](https://docs.crewai.com/en/concepts/crews).
- Solo Python (SDK); MIT — [Firecrawl, tabla comparativa](https://www.firecrawl.dev/blog/best-ai-agent-frameworks).
- El nivel enterprise añade capa de gobernanza con privilegios por rol, audit trails y checkpoints HITL (afirmación de un proveedor de comparativas, no de la doc oficial) — [Firecrawl](https://www.firecrawl.dev/blog/best-ai-agent-frameworks).

**Mastra**
- Framework TypeScript para agentes y aplicaciones; tools con Zod (`createTool` con `inputSchema`/`outputSchema`), agentes con `model` en formato `provider/model`, `Mastra` como registro, Studio como UI interactiva — [mastra.ai/docs](https://mastra.ai/docs).
- Model router multi-proveedor por variables de entorno (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GOOGLE_API_KEY`) — [mastra.ai/docs](https://mastra.ai/docs).
- Integración AG-UI de primera parte — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- Promociona "Mastra Factory" para coordinar agentes de coding de issue a PR — [mastra.ai/docs](https://mastra.ai/docs).
- **No verifiqué su licencia en fuente primaria** (ver Gaps).

**Vercel AI SDK**
- Toolkit TypeScript para apps y agentes (React, Next.js, Vue, Svelte, Node); superficie Core (texto, objetos estructurados, tool calls, agentes) + UI (hooks de chat y UI generativa) — [ai-sdk.dev](https://ai-sdk.dev/docs/introduction).
- Novedad relevante para Aether: **AI SDK Harnesses**, una abstracción (`HarnessAgent`) para ejecutar harnesses ya existentes como **Claude Code, Codex y Pi**, desacoplados del proveedor de modelo y consumibles por la UI del SDK — [ai-sdk.dev](https://ai-sdk.dev/docs/introduction).

**Claude Agent SDK (Anthropic)**
- Es una **librería que ejecuta el binario de Claude Code** dentro de tu proceso Python/TypeScript: mismas tools integradas, bucle de agente y gestión de contexto que Claude Code — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview).
- Capacidades: tools de lectura/escritura/edición, ejecución de comandos y búsqueda web; **hooks** en el ciclo de vida; **subagentes**; MCP; **permissions** (qué tools corren solas y cuáles requieren aprobación); sesiones con resume/fork; skills, comandos y memoria cargados desde `.claude/`; plugins — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview).
- Para otros lenguajes: ejecutar el CLI como subproceso con `-p` y `--output-format json` — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview).
- No es open source: se rige por los **Commercial Terms** de Anthropic, incluso al empaquetarlo en productos para terceros; tampoco permite ofrecer login de claude.ai/rate limits de terceros sin aprobación — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview).
- Distingue Agent SDK (tú operas el proceso) de **Managed Agents** (Anthropic hostea el harness) y de Client SDK (API directa) — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview).

**Pydantic AI**
- SDK Python tipado de extremo a extremo, con todos los proveedores intercambiables por string y fallback de modelo; salida estructurada validada — [pydantic.dev](https://ai.pydantic.dev/).
- **Harness** por "capabilities" componibles: memoria, guardrails, **sub-agents**, planning, compactación de contexto, persistencia y un `Coder` completo (filesystem, shell allowlisted, repo context) — [pydantic.dev](https://ai.pydantic.dev/).
- **Durable execution** sobre ocho motores: Temporal, DBOS, Prefect, Restate, AWS Lambda, Airflow, Absurd y pgtask; `StepPersistence` para snapshot/reanudación sin motor — [pydantic.dev](https://ai.pydantic.dev/).
- Instrumentación **OpenTelemetry nativa** (cualquier backend OTLP), evals de trayectorias de tool calls, y salidas a **AG-UI, Vercel AI, ACP** y CLI — [pydantic.dev](https://ai.pydantic.dev/).
- Licencia MIT — [The AI Rankings](https://theairankings.com/best-ai-agent-frameworks) (fuente secundaria; el repo declara licencia en su badge, no verificada aquí en primaria).

**Smolagents (Hugging Face)**
- Librería "barebones": la lógica del agente cabe en ~1.000 líneas; **CodeAgent** escribe las acciones como código Python en vez de JSON de tool calls, lo que según HF reduce ~30% los pasos — [github.com/huggingface/smolagents](https://github.com/huggingface/smolagents).
- Sandbox: E2B, Blaxel, Modal o Docker; advierte que `LocalPythonExecutor` **no es una frontera de seguridad** — [github.com/huggingface/smolagents](https://github.com/huggingface/smolagents).
- Model-agnostic (transformers, Ollama, LiteLLM, OpenAI, Anthropic), tool-agnostic (MCP, LangChain, Hub Spaces), multi-agent hierarchies; Apache-2.0; 30.2k estrellas — [github.com/huggingface/smolagents](https://github.com/huggingface/smolagents).

**AutoGen / AG2 / Semantic Kernel**
- AutoGen y Semantic Kernel quedaron **superseded**: Microsoft dirige proyectos nuevos a Agent Framework y publica guías de migración desde ambos — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/); [devblogs Microsoft](https://devblogs.microsoft.com/agent-framework/semantic-kernel-and-microsoft-agent-framework/).
- AG2 se presenta como proyecto propio (ag2.ai) y figura como framework soportado por AG-UI — [docs.ag-ui.com](https://docs.ag-ui.com/introduction); [ag2.ai](https://ag2.ai/). No obtuve documentación técnica verificable de su modelo de ejecución (ver Gaps).

**Runtimes de durabilidad y sandbox (no son frameworks de agente)**
- **Temporal**: durabilidad por *replay* del código del workflow; **Inngest**: durabilidad por *replay de resultados de pasos guardados*, sin workers ni cluster propios — [The AI Engineer](https://theaiengineer.substack.com/p/inngest-vs-temporal-vs-dbos-vs-langgraph); [Inngest](https://www.inngest.com/compare-to-temporal).
- **Dagger**: motor de contenedores con sandbox, scheduler, cache y tracing unificados; se posiciona como runtime/verificador para "agentic CI" y afirma explícitamente que **"Dagger does not replace the agent harness"** — [dagger.io](https://dagger.io/learn/agentic-software-factory); [dagger.io](https://dagger.io/learn/sandbox-ai-coding-agent).
- **Dagger container-use**: servidor MCP open-source que da a cada agente un contenedor propio en su propia rama git, con historial de comandos, intervención directa en la terminal del agente y merge/descarte; compatible con Claude Code, Cursor y cualquier agente MCP; el repo se declara en desarrollo temprano — [github.com/dagger/container-use](https://github.com/dagger/container-use).
- **Rig (Rust)**: librería Rust para agentes con API unificada sobre 20+ proveedores, tools type-safe y salida estructurada; 9k+ estrellas, 4.0M+ descargas, 231+ contribuidores, licencia MIT; integra el SDK MCP oficial de Rust — [rig.rs](https://rig.rs/).

### Inferences

- Para Aether, el "estado del arte" no está en el bucle ReAct sino en las capas de alrededor: **checkpointing, interrupciones tipadas, middleware y trazas**. Aether ya tiene equivalentes funcionales (historial, confirmaciones, auditoría) pero no un modelo de checkpoint/replay.
- La convergencia de todos los frameworks hacia "harness + runtime + protocolos" (Deep Agents, Pydantic Harness, MAF Harness Agent, AI SDK Harnesses) indica que en 2026 el valor se desplazó del bucle al **harness** (planificación, compactación, permisos, subagentes).
- Casi todo el ecosistema asume **Python o TypeScript**. Para un core Rust/Tauri, la reutilización realista es por protocolo (MCP/ACP/AG-UI/OTel), no por librería embebida.

### Gaps

- No verifiqué en fuente primaria la licencia de Mastra ni de Vercel AI SDK.
- No encontré documentación técnica actualizada y citable de AG2 (modelo de ejecución, persistencia, licencia); su web devuelve solo una SPA sin contenido.
- Los benchmarks de "tasas de finalización" (LangGraph ~62%, AutoGen ~58%, CrewAI ~54%, atribuidos a DataCamp) solo aparecen en agregadores; no localicé el estudio original y no los uso como evidencia.
- No verifiqué fecha de GA de MAF ni de ADK 2.0 en fuente oficial (solo la release de LangGraph 1.0 está confirmada en GitHub).

---

## 2. Protocolos: MCP, A2A, AG-UI, OpenTelemetry GenAI (y ACP). ¿Qué resuelven y qué no?

### Takeaway

Los protocolos resuelven **transporte y contrato**, no **política ni ejecución**. MCP estandariza tools/datos, A2A estandariza delegación entre agentes opacos, AG-UI estandariza el stream agente↔UI (incluidos interrupts y subagentes), ACP estandariza agentes CLI dentro de editores, y OTel GenAI estandariza la forma de las trazas. Ninguno define presupuestos de pasos, políticas de peligro, aprobación humana obligatoria ni auditoría con garantías: eso sigue siendo del runtime.

### Cited Findings

**MCP (Model Context Protocol)**
- "Open-source standard for connecting AI applications to external systems": datos (archivos locales, bases de datos), tools (buscadores, calculadoras) y workflows (prompts especializados) — [modelcontextprotocol.io](https://modelcontextprotocol.io/docs/getting-started/intro).
- Soporte amplio y de primera parte en Claude, ChatGPT, VS Code, Cursor y otros; la revisión de docs vigente es `2026-07-28` y existe una extensión **MCP Apps** para UI interactiva dentro de clientes — [modelcontextprotocol.io](https://modelcontextprotocol.io/docs/getting-started/intro).
- La propia doc remite a una página de **Security / best practices**, lo que confirma que el modelo de amenazas (servidores no confiables, prompt injection vía tool output) es responsabilidad del cliente — [modelcontextprotocol.io](https://modelcontextprotocol.io/docs/getting-started/intro).

**A2A (Agent2Agent)**
- Protocolo abierto para comunicación e interoperabilidad entre **aplicaciones agénticas opacas** — [github.com/a2aproject/a2a](https://github.com/a2aproject/a2a).
- Donado a la Linux Foundation en junio de 2025; en abril de 2026 la fundación reporta **150+ organizaciones**, adopción en plataformas cloud y uso en producción empresarial en su primer año — [Linux Foundation](https://www.linuxfoundation.org/press/a2a-protocol-surpasses-150-organizations-lands-in-major-cloud-platforms-and-sees-enterprise-production-use-in-first-year).
- AG-UI lo lista como la capa "Agent ↔ Agent" del stack, frente a MCP (Agent ↔ Tools) y AG-UI (Agent ↔ User) — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).

**AG-UI**
- Protocolo abierto, ligero y **basado en eventos** que estandariza cómo los agentes se conectan a aplicaciones de usuario; se apoya en HTTP/WebSockets — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- Bloques que cubre: streaming de tokens y eventos con cancel/resume, adjuntos multimodales, UI generativa estática y declarativa, **estado compartido** con diffs event-sourced y resolución de conflictos, "thinking steps" (trazas y eventos de tool, sin chain-of-thought crudo), **frontend tool calls**, render de outputs de tools, **interrupts (HITL: aprobar, editar, reintentar, escalar sin perder estado)**, **sub-agentes con estado, tracing y cancelación scopeados**, steering en tiempo real, streaming de logs de tools y eventos custom — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- Integraciones de primera parte con MAF, ADK (Python y JS), Mastra, Pydantic AI, Agno, LlamaIndex, AG2, AWS Strands; **Claude Agent SDK** y **Claude Managed Agents** figuran como integraciones de comunidad — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- Existe **SDK de Rust en la carpeta community** (`sdks/community/rust/crates/ag-ui-client`) — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- AG-UI 1.0 se anunció como spec estable — [CopilotKit blog](https://www.copilotkit.ai/blog/ag-ui-1.0).
- La doc aclara que AG-UI describe un **stream de eventos, no un target de render**: una terminal o una app móvil pueden ser clientes — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).

**ACP (Agent Client Protocol) — no estaba en la lista, pero es el más relevante para Aether**
- Protocolo de Zed para conectar agentes de coding con editores; licencia Apache, creado en agosto de 2025 con Gemini CLI como referencia — [zed.dev](https://zed.dev/blog/bring-your-own-agent-to-zed).
- JetBrains co-desarrolla ACP y lo integra en su suite; en enero de 2026 Zed y JetBrains lanzan el **ACP Registry** (registro único, instalación en un clic) — [zed.dev](https://zed.dev/blog/acp-registry); [zed.dev](https://zed.dev/blog/jetbrains-on-acp).
- Crate de Rust `agent-client-protocol` en **1.0 desde el 25 de junio de 2026**; SDK TypeScript `@agentclientprotocol/sdk` también 1.0 — [agentinterface.app](https://agentinterface.app/guides/acp-one-year-in-the-lsp-for-coding-agents).
- El registry oficial listaba **42 agentes** (Claude Agent, Codex, Gemini CLI, Copilot, Cursor, goose…) y **19 clientes/IDEs** en octubre de 2026; `copilot --acp` habla ACP por stdio y `--port` por TCP — [danilchenko.dev](https://www.danilchenko.dev/posts/agent-client-protocol).
- ACP v2 está en draft (rework de sesiones, `session/resume` con `replayFrom`), con v1 wire-stable — [agentinterface.app](https://agentinterface.app/guides/acp-one-year-in-the-lsp-for-coding-agents); [agentclientprotocol.com](https://agentclientprotocol.com/rfds/updates).
- Detalle técnico relevante: en la integración de Codex, el agente ejecuta comandos en **su propio proceso** y streamea los bytes de esa terminal al cliente; históricamente era al revés (el agente pedía al cliente ejecutar) — [zed.dev](https://zed.dev/blog/codex-is-live-in-zed).

**OpenTelemetry GenAI**
- Las convenciones semánticas GenAI se movieron a un repositorio propio (`semantic-conventions-genai`) y cubren spans, métricas y eventos para clientes GenAI, **MCP** y convenciones por proveedor (OpenAI, Anthropic, Bedrock, Azure) — [github.com/open-telemetry/semantic-conventions-genai](https://github.com/open-telemetry/semantic-conventions-genai).
- El `schema_url` del repo sigue como **TODO**, señal de que la convención aún no está congelada — [README del repo](https://github.com/open-telemetry/semantic-conventions-genai).
- ACP tiene un RFD de "Agent Telemetry Export" que apunta a configuración por variables de entorno del SDK de OpenTelemetry — [agentclientprotocol.com](https://agentclientprotocol.com/rfds/updates).

### Inferences

- Para Aether, **AG-UI es el contrato natural entre el core Rust y la UI**: ya contempla interrupts con aprobación, estado compartido y subagentes con cancelación, que es exactamente el vocabulario de Aether (confirmaciones, mundo, agentes hijos).
- **ACP es el contrato natural para "lanzar terminales y escribir en agentes"**: convierte a Claude Code/Codex/Gemini CLI en plugins en vez de integraciones ad hoc, y ya tiene crate Rust 1.0.
- **MCP es el contrato para el catálogo de herramientas**: permitiría que el catálogo cerrado de Aether se componga de servidores MCP sin perder el control de permisos (el cliente decide qué se expone).
- Ninguno resuelve el **modelo del mundo local**, el **presupuesto de pasos**, la **política de peligro** ni la **auditoría con garantías**. A2A resuelve descubrimiento/delegación entre agentes remotos, pero no aporta nada a la orquestación intra-proceso de terminales.
- OTel GenAI es adoptable ya como **forma de las trazas** (spans de modelo/tool/MCP), asumiendo inestabilidad de nombres de atributos.

### Gaps

- No verifiqué el texto normativo de la spec MCP 2026-07-28 (solo la página introductoria y la ruta de versión).
- No encontré datos duros de adopción de AG-UI (número de empresas/clientes) más allá de la lista de integraciones.
- No confirmé si ACP v2 salió de draft a noviembre de 2026.
- No hay fuente que mida overhead de ACP/AG-UI en escritorio (latencia por evento), relevante para el caso Tauri.

---

## 3. ¿Qué ofrece un framework que Aether está reinventando?

### Takeaway

Aether reinventa, sobre todo, **durabilidad, interrupciones y observabilidad**. Eso es exactamente lo que LangGraph, MAF, ADK, CrewAI y Pydantic AI ya dan empaquetado. Lo que Aether **no** reinventa de forma redundante es el bucle en sí: su bucle es deliberadamente más restrictivo (6 pasos, 3 llamadas, catálogo cerrado) que el de cualquier framework, que por diseño son abiertos y "agentic".

### Cited Findings

- **Persistencia/reanudación**: LangGraph ofrece checkpoints y reanudación tras fallo o pausa — [docs.langchain.com](https://docs.langchain.com/oss/python/langgraph/overview). CrewAI ofrece checkpointing con JSON/SQLite y `from_checkpoint()` — [docs.crewai.com](https://docs.crewai.com/en/concepts/crews). Pydantic AI ofrece persistencia por paso y durable execution en ocho motores — [pydantic.dev](https://ai.pydantic.dev/).
- **HITL**: LangGraph `interrupt()` pausa el grafo con el estado ya checkpointeado y se reanuda con `Command(resume=...)` — [promptquorum](https://www.promptquorum.com/power-local-llm/langgraph-review) (fuente secundaria; la primitiva está documentada en [docs.langchain.com](https://docs.langchain.com/oss/python/langgraph/overview)). ADK tiene "tool confirmation flow" — [github.com/google/adk-python](https://github.com/google/adk-python). AG-UI define interrupts como capacidad de protocolo — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- **Observabilidad**: OpenAI Agents SDK trae tracing integrado — [openai.github.io](https://openai.github.io/openai-agents-python/); MAF hereda telemetría de Semantic Kernel y usa OpenTelemetry nativo — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/); Pydantic AI emite spans OTel estándar — [pydantic.dev](https://ai.pydantic.dev/).
- **Políticas/guardrails**: OpenAI ofrece guardrails de input/output en paralelo a la ejecución con fail-fast — [openai.github.io](https://openai.github.io/openai-agents-python/); Claude Agent SDK ofrece `permissions` (auto vs aprobación) y `hooks` — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview); MAF ofrece middleware para interceptar acciones del agente — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/).
- **Subagentes**: Claude Agent SDK los soporta nativamente — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview); Pydantic Harness los da como capability — [pydantic.dev](https://ai.pydantic.dev/); AG-UI los contempla a nivel de protocolo con estado/tracing/cancelación scopeados — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- **Multi-proveedor**: Rig cubre 20+ proveedores en Rust — [rig.rs](https://rig.rs/); Pydantic AI cubre "virtualmente todos" con fallback — [pydantic.dev](https://ai.pydantic.dev/); MAF cubre Foundry/Anthropic/Azure OpenAI/OpenAI/Ollama — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/).
- **Streaming**: LangGraph streamea tokens, updates de estado y eventos — [docs.langchain.com](https://docs.langchain.com/oss/python/langgraph/overview); CrewAI soporta `stream=True` — [docs.crewai.com](https://docs.crewai.com/en/concepts/crews); AG-UI estandariza el stream hacia la UI — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).

### Inferences

- El "delta reinventado" de Aether es real pero **acotado**: checkpoints + interrupt + traza + middleware. Son cuatro piezas, no un framework entero; se pueden adoptar selectivamente sin migrar el bucle.
- Aether tiene una ventaja que ningún framework replica: **presupuesto duro y catálogo cerrado**. Todos los frameworks asumen que el agente decide cuándo parar; Aether decide por política. Eso no es deuda técnica, es el producto.
- La parte más costosa de mantener no es el bucle: es el **ecosistema de tools y proveedores**. Ahí sí hay reinvención cara (adaptadores por proveedor, parsing de tool calls, reintentos, costes).

### Gaps

- No pude inspeccionar el código de Aether en esta máquina (no hay checkout local), así que la comparación se basa en la descripción del encargo, no en medición de líneas/duplicación.
- No encontré ningún framework que ofrezca presupuestos de pasos/llamadas por paso como primitiva de primera clase; solo límites de iteración genéricos. No puedo afirmar que no exista.

---

## 4. ¿Dónde Aether necesita algo que ningún framework da?

### Takeaway

Ningún framework cubre el **sistema operativo**: PTY/ConPTY, ventanas, foco, permisos del SO, ciclo de vida de procesos hijos, ni un modelo del mundo compartido entre agentes y UI. Tampoco cubren "dirigir agentes CLI nativos" como ciudadanos de primera clase (salvo ACP y los harnesses de AI SDK/Claude Agent SDK, que son lo más cercano). La UI de escritorio y la política en Rust son territorio propio.

### Cited Findings

- **Terminales y procesos**: el caso Codex/ACP muestra que el agente puede ejecutar comandos en su propio proceso y streamear bytes de terminal al cliente; el cliente sigue necesitando renderizar y gestionar esa terminal — [zed.dev](https://zed.dev/blog/codex-is-live-in-zed). Container-use demuestra el patrón complementario: aislar cada agente en un contenedor con su rama git y permitir "drop into any agent's terminal" — [github.com/dagger/container-use](https://github.com/dagger/container-use).
- **Sandbox de SO**: Dagger resuelve aislamiento por contenedor/microVM y cache de builds, pero declara que **no reemplaza el harness** — [dagger.io](https://dagger.io/learn/agentic-software-factory). Smolagents advierte que su ejecutor local no es frontera de seguridad — [github.com/huggingface/smolagents](https://github.com/huggingface/smolagents). Ninguno de los dos resuelve permisos de escritorio (notificaciones, diálogos nativos, accesibilidad).
- **UI de escritorio**: AG-UI cubre el stream de eventos y admite clientes no-web (terminal, móvil, Slack), pero no define ventanas, layout, foco ni render nativo — [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- **Modelo del mundo local**: ningún framework de la lista declara un modelo del mundo persistente y consultable como primitiva; lo más cercano son "context providers"/memoria (MAF) y "shared state" (AG-UI), que son stores, no un modelo con inferencias — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/); [docs.ag-ui.com](https://docs.ag-ui.com/introduction).
- **Auditoría con garantías**: los frameworks ofrecen tracing (OpenAI, MAF, Pydantic) y audit trails en su tier enterprise (CrewAI, según tercero) — [openai.github.io](https://openai.github.io/openai-agents-python/); [Firecrawl](https://www.firecrawl.dev/blog/best-ai-agent-frameworks). Ninguno ofrece un log append-only verificable como parte del runtime open source.
- **Agentes CLI como ciudadanos**: los enfoques existentes son ACP (protocolo), Claude Agent SDK (librería que envuelve el binario), AI SDK Harnesses (`HarnessAgent` para Claude Code/Codex/Pi) y `codex exec` headless — [agentclientprotocol.com](https://agentclientprotocol.com/); [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview); [ai-sdk.dev](https://ai-sdk.dev/docs/introduction).

### Inferences

- Aether debería **externalizar lo genérico** (protocolos, trazas, transporte de eventos) y **internalizar lo específico** (ConPTY, política, modelo del mundo, auditoría). La frontera razonable: todo lo que cruza el proceso va por protocolo; todo lo que decide peligro se queda en Rust.
- El modelo del mundo es el activo más defendible: es lo que permite que un agente CLI "sepa" qué hay en la máquina sin releer el filesystem, y ningún framework lo tendrá porque requiere estar dentro del escritorio.

### Gaps

- No hay documentación pública sobre cómo Aether implementa ConPTY ni su modelo del mundo; no puedo evaluar si ya existen librerías Rust que cubran parte (p. ej. `portable-pty`, `conpty`).
- No encontré benchmarks de latencia de confirmaciones en apps Tauri vs frameworks server-side.

---

## 5. ¿Migrar el bucle de Aether a un framework, o mantenerlo propio y usar el framework solo para piezas?

### Takeaway

**Mantener el bucle propio** y adoptar frameworks/protocolos solo en los bordes. Migrar el core a LangGraph/MAF/ADK obligaría a introducir un runtime Python/TS dentro de una app Tauri, mover decisiones de seguridad fuera de Rust y renunciar al presupuesto duro de pasos. El coste/beneficio solo se justifica si Aether necesitara workflows de larga duración multiusuario en servidor, cosa que un escritorio local no necesita.

### Cited Findings

- **Coste de cruzar lenguajes**: Claude Agent SDK y OpenAI Agents SDK son Python/TypeScript; para otros lenguajes el camino es ejecutar un CLI como subproceso con `-p` y `--output-format json` — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview). Es exactamente el patrón que Aether ya usa con agentes CLI, pero no sirve para el bucle interno.
- **Churn de APIs**: LangGraph deprecó `create_react_agent` en v1 — [docs.langchain.com](https://docs.langchain.com/oss/python/releases/langgraph-v1/index.html); AutoGen y Semantic Kernel fueron reemplazados por MAF con guías de migración — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/). Adoptar un framework como core ata el roadmap de Aether al de un tercero.
- **Durabilidad sin framework**: Pydantic AI demuestra que la durabilidad se puede externalizar a un motor (Temporal, DBOS, Prefect, Restate…) manteniendo el agente como objeto propio — [pydantic.dev](https://ai.pydantic.dev/). Es el patrón "piezas, no framework".
- **Sandbox sin framework**: Dagger/container-use ofrecen aislamiento por contenedor y ramas git sin imponer modelo de agente — [dagger.io](https://dagger.io/learn/sandbox-ai-coding-agent); [github.com/dagger/container-use](https://github.com/dagger/container-use).
- **El harness no es reemplazable por el sandbox**: Dagger lo dice explícitamente ("Dagger does not replace the agent harness") — [dagger.io](https://dagger.io/learn/agentic-software-factory). Simétricamente, el harness no reemplaza el sandbox.
- **Gobernanza de seguridad**: MAF declara que las mitigaciones de IA responsable son responsabilidad del desarrollador — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/). Delegar confirmaciones a un framework debilita la garantía de que Rust decide.
- **Madurez y licencia**: LangGraph MIT con 1.0 desde octubre 2025 y releases casi diarios — [GitHub release](https://github.com/langchain-ai/langgraph/releases/tag/1.0.0); [releasealert.dev](https://releasealert.dev/github/langchain-ai/langgraph). MAF MIT, multi-lenguaje pero Go en preview — [Microsoft Learn](https://learn.microsoft.com/en-us/agent-framework/overview/). Claude Agent SDK no es open source y tiene restricciones de marca y de login — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview).
- **Alternativa Rust nativa**: Rig ofrece 20+ proveedores, tools type-safe y MCP en Rust con licencia MIT y 9k estrellas — [rig.rs](https://rig.rs/). Es la única vía creíble para "reutilizar framework" sin salir de Rust, y aun así no aporta UI, PTY ni política.
- **Protocolos con SDK Rust**: ACP tiene crate 1.0 desde junio 2026 — [agentinterface.app](https://agentinterface.app/guides/acp-one-year-in-the-lsp-for-coding-agents); AG-UI tiene SDK Rust community — [docs.ag-ui.com](https://docs.ag-ui.com/introduction); el SDK MCP oficial de Rust existe y Rig lo integra — [rig.rs](https://rig.rs/).

### Inferences

Trade-offs concretos:

| Opción | Gana | Pierde |
|---|---|---|
| **Migrar el bucle a LangGraph/MAF/ADK** | Checkpoints, HITL, tracing, ecosistema de tools, subagentes "gratis" | Runtime Python/TS embebido (+50–150 MB, arranque, IPC), decisiones de peligro fuera de Rust, presupuesto duro imposible de expresar, churn de APIs (create_react_agent, AutoGen→MAF), superficie de ataque nueva |
| **Mantener bucle + ACP/MCP/AG-UI/OTel** | Cero runtime extra, política y auditoría siguen en Rust, interoperabilidad real con agentes CLI y tools | Hay que implementar serialización de eventos y adaptadores; ACP v2 aún en draft; OTel GenAI inestable |
| **Bucle propio + Rig para proveedores** | Multi-proveedor y tool schemas en Rust, MIT, sin FFI | Rig no da grafo/checkpoint/HITL: sigue habiendo que construir persistencia y trazas |
| **Sidecar Python solo para workflows concretos** (evals, batch, research) | Se usa el ecosistema sin contaminar el core | Dos runtimes que empaquetar y versionar; frontera de confianza extra |

- Recomendación: **core propio + ACP cliente + MCP cliente + AG-UI como contrato de eventos + OTel GenAI para spans + Rig (o adaptadores propios) para proveedores**. Migrar solo si aparece un requisito de workflows multi-día/multiusuario en la nube.
- Señal de alerta para migrar: si Aether acaba necesitando **replay determinista** de runs largos con intervención humana repetida, LangGraph/Temporal lo tienen resuelto y reimplementarlo bien es caro.

### Gaps

- No hay medición del coste real de embeber Python en Tauri (tamaño de bundle, arranque en frío en Windows). Las cifras del cuadro son estimaciones, no medidas.
- No evalué el estado de `rig` en cuanto a estabilidad de API (semver) ni su soporte de streaming de tool calls.
- No verifiqué si existe algún runtime de agentes en Rust con checkpoints (p. ej. `neuron`, `adk-rust`) con madurez suficiente; solo aparecen en listados secundarios — [zylos.ai](https://zylos.ai/research/2026-04-01-rust-native-ai-agent-frameworks-ecosystem-2026/); [users.rust-lang.org](https://users.rust-lang.org/t/rust-for-ai-agents/136946).

---

## 6. ¿Hay frameworks específicamente para orquestar agentes CLI (Claude Code, Codex, etc.)?

### Takeaway

No hay un "framework" consolidado; hay **tres capas**: (a) protocolos/adaptadores (ACP), (b) librerías que envuelven un harness CLI (Claude Agent SDK, AI SDK `HarnessAgent`), y (c) **productos/control planes** de escritorio o TUI que lanzan muchos agentes CLI en paralelo (Claude Squad, JetBrains Air, Nimbalyst, VS Code, container-use). Aether compite con (c) y debería apoyarse en (a) y (b).

### Cited Findings

**Capa protocolo/adaptador**
- ACP: registry con 42 agentes y 19 clientes; adaptadores oficiales/comunitarios para Claude Agent y Codex; crate Rust 1.0 — [danilchenko.dev](https://www.danilchenko.dev/posts/agent-client-protocol); [agentinterface.app](https://agentinterface.app/guides/acp-one-year-in-the-lsp-for-coding-agents).
- El adaptador `@agentclientprotocol/claude-agent-acp` implementa ACP **usando el Claude Agent SDK** y soporta @-mentions, imágenes, tool calls con permission requests, edit review, TODO lists, terminales interactivas y en background, slash commands y MCP del cliente — [npmjs.com](https://www.npmjs.com/package/@zed-industries/claude-code-acp).
- GitHub Copilot CLI habla ACP desde enero de 2026 (`copilot --acp`, stdio o TCP) — [github.blog](https://github.blog/changelog/2026-01-28-acp-support-in-copilot-cli-is-now-in-public-preview/) (citado vía [danilchenko.dev](https://www.danilchenko.dev/posts/agent-client-protocol)).

**Capa librería**
- Claude Agent SDK: ejecuta el binario de Claude Code en tu proceso con tools, hooks, subagentes, permisos y sesiones — [platform.claude.com](https://platform.claude.com/docs/en/agent-sdk/overview).
- Vercel AI SDK Harnesses: `HarnessAgent` para Claude Code, Codex y Pi, con streams compatibles con la UI del SDK — [ai-sdk.dev](https://ai-sdk.dev/docs/introduction).
- Claude Managed Agents: harness hosteado por Anthropic (beta), con sesiones stateful, sandbox cloud o self-hosted, SSE y steering/interrupt — [platform.claude.com](https://platform.claude.com/docs/en/managed-agents/overview).

**Capa producto (para usar, no para construir)**
- **Claude Squad**: TUI open source (AGPL), 5.800 estrellas, soporta Claude Code, Codex, Aider, OpenCode y Amp, un git worktree por agente, gestión por tmux — [Nimbalyst](https://nimbalyst.com/blog/best-multi-agent-desktop-apps-claude-code-codex-2026/) (fuente de un competidor; cifras no verificadas en GitHub).
- **JetBrains Air**: app de escritorio standalone para orquestar Codex, Claude Code, Gemini CLI y Junie, con aislamiento por Docker/worktree; en preview solo macOS — [Nimbalyst](https://nimbalyst.com/blog/best-multi-agent-desktop-apps-claude-code-codex-2026/).
- **VS Code multi-agent mode**: Claude Code, Codex y Copilot en una vista de sesiones desde enero de 2026; sin aislamiento automático por worktree — [Nimbalyst](https://nimbalyst.com/blog/best-multi-agent-desktop-apps-claude-code-codex-2026/); [code.visualstudio.com](https://code.visualstudio.com/blogs/2026/02/05/multi-agent-development).
- **Nimbalyst**: workspace visual con planificación, kanban de sesiones, worktrees y app iOS; MIT según su propia comparativa — [Nimbalyst](https://nimbalyst.com/blog/best-multi-agent-desktop-apps-claude-code-codex-2026/).
- **container-use (Dagger)**: MCP server que da a cada agente un contenedor y una rama; `container-use diff/checkout/merge`, intervención en la terminal del agente — [github.com/dagger/container-use](https://github.com/dagger/container-use).
- **Claude Code desktop** rediseñado con sidebar de sesiones paralelas y creación automática de worktrees — [eigent.ai](https://www.eigent.ai/blog/claude-code-desktop-redesign) (fuente secundaria).
- **Patrones comunitarios**: orquestar Claude Code como orquestador y Codex como worker vía skills/CLI headless — [github.com/p3nchan/cc-orchestrator](https://github.com/p3nchan/cc-orchestrator); [mcpmarket.com](https://mcpmarket.com/tools/skills/codex-cli-orchestration).

### Inferences

- La categoría "orquestar agentes CLI" está **más cerca de Aether que cualquier framework**: los competidores reales son apps de escritorio con worktrees y sesiones, no LangGraph.
- La diferenciación de Aether frente a esas apps no puede ser "lanzar Claude Code y Codex": eso ya lo hacen VS Code, JetBrains Air, Claude Squad y Nimbalyst. Tiene que ser **modelo del mundo + política de peligro + auditoría + presupuesto de pasos**, es decir, gobernanza, no multiplexación.
- Adoptar ACP como cliente convertiría a Aether en "editor/control plane" de pleno derecho (42 agentes disponibles sin integraciones una a una) y reduciría el mantenimiento de adaptadores.
- El riesgo estratégico: Anthropic (Managed Agents), Vercel (HarnessAgent), Zed/JetBrains (ACP) y Microsoft están absorbiendo la capa de "ejecutar agentes CLI". La capa que queda libre es la de **confianza y contexto local**.

### Gaps

- Las cifras de estrellas y features de Claude Squad, JetBrains Air y Nimbalyst provienen de un blog de un competidor (Nimbalyst); no las contrasté con GitHub ni con documentación oficial.
- No verifiqué el estado de `codex exec` (headless) en la documentación oficial de OpenAI para noviembre de 2026.
- No hay datos públicos de cuota de mercado de estas apps de escritorio.
- No encontré un framework open source que trate "agente CLI" como primitiva de primera clase con permisos, presupuestos y auditoría; ACP es lo más cercano y es solo transporte.
