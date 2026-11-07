# Competidores directos e indirectos de Aether: el "centro de mando" de agentes de código (estado a noviembre de 2026)

Nota de alcance: este documento cubre productos de escritorio, web o terminal que **reúnen varias sesiones de agentes de código en una sola interfaz**, más los agentes/IDEs que compiten por ser ese lugar único. No cubre frameworks de orquestación programática (LangGraph, CrewAI, AutoGen, SDKs de agentes) salvo mención puntual. Las cifras de estrellas y precios son las que publicaban las fuentes en el momento de la consulta (noviembre de 2026) y deben tratarse como foto fija, no como verdad permanente.

---

## ¿Qué productos existen hoy que unifican varias sesiones de agentes de código en un solo panel, y qué hace exactamente cada uno?

### Takeaway

El mercado se partió en cuatro capas: (1) **cockpits especializados multi-agente** (Conductor, Paradev/Superset, Vibe Kanban, Maestro, Agent Deck, Claude Squad, cmux, Happy, Command Center); (2) **apps nativas de los dueños de modelos** (Codex app, Claude Code desktop + agent view, Cursor, Antigravity, Devin Desktop/Windsurf, Factory); (3) **plataformas/control planes** (OpenHands Agent Canvas, GitHub Agent HQ, Omnara ya reposicionada); (4) **utilidades de acceso remoto** (VibeTunnel, Happy, cmux iOS) que no orquestan pero resuelven "ver y escribir desde el móvil". La mayoría solo observa las sesiones **que ella misma lanza**; muy pocas leen sesiones nativas ajenas, y casi todas son macOS-first.

### Cited Findings

**Cockpits especializados**

- **Conductor** (Melty Labs) es una app de macOS que lanza agentes Claude Code, Codex y Cursor en paralelo, cada uno en un workspace/worktree aislado, con vista de estado, revisión y merge. Nació de la frustración de gestionar varias instancias de Claude Code a mano y se presenta como "the first agent orchestration Mac app" — [conductor.build](https://conductor.build/), [entrevista con su creador](https://www.youtube.com/watch?v=tSoHkOzI4To), [review de The New Stack](https://thenewstack.io/a-hands-on-review-of-conductor-an-ai-parallel-runner-app/).
- Precios de Conductor: **Free $0** (local, trae tus suscripciones/keys), **Pro $50/mes** (Conductor Cloud, multiplayer hasta 5 usuarios Pro, API, app móvil), **Teams $60/usuario/mes**, Enterprise a medida. Los cloud workspaces son sandboxes de Vercel (8 vCPU/16 GB, Amazon Linux 2023, tmux preinstalado) y **siguen corriendo al cerrar la app**; SOC 2 Type II — [conductor.build/pricing](https://conductor.build/pricing).
- **Crystal** fue el pionero open source (MIT, ~3.1k estrellas): múltiples sesiones de Claude Code/Codex en worktrees paralelos dentro de una app Electron. **Está discontinuado desde febrero de 2026** y reemplazado por **Nimbalyst**, un workspace "AI-native" con kanban, worktrees, diffs inline, Monaco y Excalidraw — [github.com/stravu/crystal](https://github.com/stravu/crystal), [nimbalyst.com/crystal](https://nimbalyst.com/crystal/). Advertencia de seguridad documentada: por defecto Crystal lanzaba las sesiones con permisos saltados — [greenlitbooks](https://greenlitbooks.com/field-notes/should-you-still-use-crystal).
- **Vibe Kanban** (Bloop AI, ~28.6k estrellas) organiza el trabajo como issues en un tablero kanban y lanza agentes en workspaces con worktree por tarea, con revisión de diffs, comentarios y browser integrado; soporta Claude Code, Codex, OpenCode, Cursor, Gemini, Amp, Copilot, Windsurf y Aider. **Está en sunset** ("Vibe Kanban is sunsetting. The project will continue as open source and community maintained"), con ~30.000 usuarios activos declarados y 100.000 PRs creados — [vibekanban.com](https://www.vibekanban.com/), [repositorio](https://github.com/BloopAI/vibe-kanban).
- **Claude Squad** (~8.7k estrellas, AGPL-3.0, Go) es una TUI que gestiona Claude Code, Codex, Gemini, Aider, OpenCode y Amp en sesiones tmux separadas con worktree propio; permite crear/matar sesiones, attach para repromptear, commit+push, checkout y resume — [github.com/smtg-ai/claude-squad](https://github.com/smtg-ai/claude-squad).
- **Agent Deck** (~1.2k estrellas, MIT, Go) se autodefine "mission control for your AI coding agents": TUI con grupos, búsqueda, fork de sesiones, worktrees, coste por sesión, MCP Manager, Skills Manager, detección de estado (running/waiting/idle/error), web UI local y un **"conductor"** que supervisa al resto y escala preguntas a Telegram/Slack/Discord/Mattermost. Corre en macOS, Linux y **Windows solo vía WSL** — [github.com/asheshgoplani/agent-deck](https://github.com/asheshgoplani/agent-deck).
- **Superset** se renombró a **Paradev** (seed de $11.5M) y es el competidor más amplio en variedad de agentes: Claude Code, Codex, OpenCode, Cursor Agent, Gemini, Mistral Vibe, Kimi Code, Grok CLI, Hermes, Muse, Devin, fx, **Antigravity** y Kiro. Añade worktrees, "automations" por schedule/evento, hosts remotos por SSH, CLI/SDK/MCP, app móvil y modo local-first; ~15.9k estrellas y licencia **Elastic License 2.0 (source-available, no OSI)** — [paradev.com](https://paradev.com/), [anuncio del rename](https://paradev.com/blog/superset-is-now-paradev), [HN](https://news.ycombinator.com/item?id=46368739).
- **Maestro** (RunMaestro, ~3.5k estrellas, AGPL-3.0) es una app de escritorio cross-platform (macOS/Windows/Linux) con Claude Code, Codex, OpenCode, Factory Droid, Copilot-CLI, Qwen3 Coder y Oh My Pi. Tiene worktrees, "Auto Run/Playbooks", group chat entre agentes, menciones cruzadas, **descubrimiento e importación de sesiones existentes de todos los proveedores**, coste por sesión, dashboard de uso, CLI headless y **control remoto por web con QR y túnel Cloudflare** — [github.com/RunMaestro/Maestro](https://github.com/RunMaestro/Maestro).
- **cmux** (Manaflow, GPL, macOS nativo sobre libghostty, ~gratis) no es un orquestador sino un **terminal pensado para multitarea de agentes**: tabs verticales con rama/puertos, anillos de notificación cuando un agente pide atención, paneles partidos, browser scriptable, API CLI + socket Unix, restauración de sesiones tras reiniciar el equipo, SSH + tmux remoto, integración con Claude Code teams y oh-my-opencode, y **app iOS en beta** — [cmux.com](https://cmux.com/), [github.com/manaflow-ai/cmux](https://github.com/manaflow-ai/cmux).
- **Happy** (antes Happy Coder; Happy Engineering, MIT, ~24k estrellas) unifica Claude, Codex, Grok y Gemini en una app de escritorio (macOS/Windows/Linux) + móvil (iOS/Android), con sesiones compartidas de equipo, cifrado extremo a extremo y emparejamiento por QR; usa las suscripciones que ya pagas y es gratis — [happy.engineering](https://happy.engineering/), [github.com/slopus/happy](https://github.com/slopus/happy).
- **Command Center** (cc.dev) es una app de escritorio (Electron; también corre en navegador local) centrada en **entender y limpiar cambios grandes**: workspace único para Claude Code, Codex, OpenCode y Cursor, "walkthroughs" de diffs por concepto, agente de refactor y agentes de feedback. Free tier, Starter $9/mes, Pro $19/mes; corre local — [cc.dev](https://www.cc.dev/).
- **VibeTunnel** (amantus-ai) convierte cualquier navegador en tu terminal: app macOS en Swift/SwiftUI, servidor npm para Linux/headless, cifrado E2E, multi-dispositivo. Es acceso remoto, no orquestación — [github.com/amantus-ai/vibetunnel](https://github.com/amantus-ai/vibetunnel), [docs](https://docs.vibetunnel.sh/docs/introduction).
- **Terragon Labs** era orquestación cloud de agentes Claude Code en sandboxes remotos; **cerró el 9 de febrero de 2026** y dejó un snapshot open source "as-is" — [terragonlabs.com](https://www.terragonlabs.com/), [terragon-labs/terragon-oss](https://github.com/terragon-labs/terragon-oss).

**Apps nativas de los dueños de modelos**

- **Codex app** (OpenAI): se anunció el **2 de febrero de 2026** para macOS como "a command center for agents" — hilos por proyecto, agentes en paralelo, worktrees integrados, historial del CLI/IDE, skills y Automations programadas. **Windows llegó el 4 de marzo de 2026**. Precio incluido en ChatGPT Plus/Pro/Business/Enterprise/Edu — [openai.com/index/introducing-the-codex-app](https://openai.com/index/introducing-the-codex-app/). Estado actual: OpenAI anunció que la app de Codex **se fusiona con la nueva app de escritorio de ChatGPT**, manteniendo Codex como agente de código — [openai.com](https://openai.com/index/chatgpt-for-your-most-ambitious-work/).
- **Claude Code / Claude Desktop**: la app de escritorio añadió en **octubre de 2026** un "sessions hub" para arrancar, seguir y responder varias sesiones concurrentes — [daily.dev](https://daily.dev/posts/claude-code-desktop-app-adds-a-sessions-hub-for-running-multiple-sessions-dly8akk9k). Además existe **agent view** (`claude agents`), en research preview: una pantalla con todas las sesiones en background, estado (working/needs input/completed/failed), peek + reply, attach, worktrees, estado de PR y dictado por voz; un **proceso supervisor** las mantiene vivas sin terminal — [code.claude.com/docs/en/agent-view](https://code.claude.com/docs/en/agent-view). Los **agent teams** (lead + teammates con task list compartida) existen en CLI, **no en Desktop** — [docs desktop](https://code.claude.com/docs/en/desktop), [agent teams](https://code.claude.com/docs/en/agent-teams).
- **Cursor 2.0** (octubre 2025) introdujo hasta **8 agentes en paralelo** sobre el mismo problema, cada uno en su worktree o máquina remota, para comparar y elegir el mejor resultado — [guía](https://medium.com/towards-data-engineering/parallel-ai-agents-in-cursor-2-0-a-practical-guide-e808f89cffb9), [hilo oficial](https://forum.cursor.com/t/cursor-2-0-x-what-are-parallel-agents-doing/138911).
- **Google Antigravity** (preview público el **18 de noviembre de 2025**, gratis): además del Editor (IDE con Gemini 3, Claude Sonnet 4.5 y GPT-OSS) tiene un **Agent Manager** descrito literalmente como "a mission control for spawning, orchestrating, and observing multiple agents across multiple workspaces in parallel", con Artifacts verificables (planes, walkthroughs, screenshots, grabaciones) y base de conocimiento — [antigravity.google/blog/introducing-google-antigravity](https://antigravity.google/blog/introducing-google-antigravity/). En 2026 evolucionó a **Antigravity 2.0** con "Teamwork", un framework de orquestación multi-agente, más CLI, SDK y extensiones — [blog de Google Cloud](https://cloud.google.com/blog/topics/developers-practitioners/agent-factory-recap-100x-engineering-with-ai-agents-in-google-antigravity-20), [Teamwork](https://antigravity.google/blog/teamwork-when-ai-becomes-a-research-partner/), [producto](https://antigravity.google/product/antigravity-2).
- **Windsurf → Devin Desktop** (Cognition): Windsurf Wave 13 añadió **Cascade multi-agente en paralelo** con worktrees y vista multi-pane para monitorizar todas las sesiones — [devin.ai/blog/windsurf-wave-13](https://devin.ai/blog/windsurf-wave-13). En 2026 Windsurf fue rebautizado **Devin Desktop** y su pricing se reestructuró (Free/$20 Pro/$200 Max; Teams $80 + $40/asiento) — [devin.ai/desktop](https://devin.ai/desktop), [devin.ai/pricing](https://devin.ai/pricing).
- **Devin** (Cognition): agente autónomo en cloud, con handoff "plan in Windsurf → implement in Devin" — [cognition.com/blog/devin-in-windsurf](https://cognition.com/blog/devin-in-windsurf).
- **Factory**: "Droid" es un agente que corre en terminal, IDE, navegador, Slack y una **app de escritorio nativa**; "Droid Computers" da a cada Droid una máquina persistente y un agente coordinador reparte trabajo entre droids especializados (código, review, docs, test) — [factory.com](https://factory.com/), [Factory Desktop](https://factory.com/news/factory-desktop), [review](https://www.digitalapplied.com/blog/factory-ai-multi-agent-coding-platform-review).
- **OpenHands** (MIT): su **Agent Canvas** es un "control center" self-hosted que ejecuta OpenHands, Claude Code, Codex, Gemini, Pi, OpenCode o **cualquier agente compatible con ACP**, en local, remoto o cloud, con runs always-on, automations y, en Enterprise, RBAC/SSO/auditoría — [github.com/OpenHands/OpenHands](https://github.com/OpenHands/OpenHands), [openhands.dev](https://www.openhands.dev/).
- **GitHub Agent HQ**: "mission control" anunciado en GitHub Universe (28-oct-2025) para asignar, dirigir y seguir tareas de múltiples agentes desde GitHub, VS Code, móvil y CLI — [github.blog](https://github.blog/news-insights/company-news/welcome-home-agents/), [changelog](https://github.blog/changelog/2025-10-28-a-mission-control-to-assign-steer-and-track-copilot-coding-agent-tasks/).

**Agentes de un solo agente que compiten por la superficie (no son cockpits de flota)**

- **Goose** (creado en Block, donado en diciembre de 2025 a la Agentic AI Foundation de la Linux Foundation; repo `aaif-goose/goose`): app de escritorio + CLI + API, open source, multi-modelo y con extensiones/MCP — [goose-docs.ai](https://goose-docs.ai/), [github.com/aaif-goose/goose](https://github.com/aaif-goose/goose).
- **Cline** (Apache-2.0, ~60k estrellas): VS Code + CLI + Desktop beta + cloud sessions + subagentes; un tablero kanban de worktrees sigue en research preview — [comparativa Kilo vs Cline](https://kilo.ai/kilo-code/vs/cline), [frontman.sh](https://frontman.sh/blog/best-open-source-ai-coding-tools-2026/).
- **Kilo Code** (MIT): VS Code, JetBrains, CLI, Cloud Agents y **Kilo Desktop (beta)** con agentes lado a lado y un **Agent Manager** para sesiones paralelas en worktrees — [kilo.ai](https://kilo.ai/), [kilo.ai/kilo-code/vs/cline](https://kilo.ai/kilo-code/vs/cline).
- **Roo Code**: **archivado el 15 de mayo de 2026**; el equipo pivotó a un producto cloud llamado Roomote y Kilo Code absorbió su modelo de modos — [frontman.sh](https://frontman.sh/blog/best-open-source-ai-coding-tools-2026/), [ai.dosa.dev](https://ai.dosa.dev/blog/cline-vs-roo-code-vs-kilo-code).

**Herramientas de terminal y nicho (misma necesidad, menos producto)**

- **Agent of Empires**: TUI + dashboard web sobre tmux, sesiones que sobreviven al cierre, worktrees — [agent-of-empires.com](https://agent-of-empires.com/).
- **ccmux**: gestión de agentes entre máquinas con tmux + Tailscale + Mosh y app iOS — [blog.skz.dev](https://blog.skz.dev/ccmux-tmux-manager-for-ai-coding-agents).
- **Agent-Manager**, **agenmux**, **Tmux-Orchestrator**, **tmux-agent-teams**: capas finas sobre tmux para agrupar/estado/inject prompts — [developersdigest](https://www.developersdigest.tech/blog/agent-manager-tmux-tui-claude-code-codex-opencode), [reddit](https://www.reddit.com/r/PiCodingAgent/comments/1w64ezi/agenmux_monitor_and_navigate_ai_coding_agents/), [Tmux-Orchestrator](https://github.com/absmartly/Tmux-Orchestrator).
- **Omnara** (YC S25) nació como "the first command center for AI agents: terminal, web and mobile" con notificaciones push — [Y Combinator launch](https://www.ycombinator.com/launches/OCT-omnara-the-first-command-center-for-ai-agents-terminal-web-and-mobile) — pero **cambió de posicionamiento** a "open-source alternative to Claude Managed Agents": API/control plane para agentes, Apache-2.0, $0 de plataforma, modelos y máquinas propios, event log durable y aprobaciones — [omnara.com](https://www.omnara.com/). Es decir: ya no compite frontalmente como cockpit de Claude Code.

### Inferences

- El patrón dominante es **"workspace por tarea + git worktree + panel de estado"**, no la observación pasiva. Casi todos *crean* el entorno donde corre el agente; el agente que ya estaba corriendo en otra terminal suele ser invisible.
- La consolidación es fuerte y rápida: Crystal → Nimbalyst, Superset → Paradev, Vibe Kanban → comunidad, Windsurf → Devin Desktop, Codex app → ChatGPT desktop, Omnara → infraestructura, Terragon → cerrado, Roo Code → archivado. Cualquier mapa de competidores de hace seis meses está obsoleto.
- Las apps de los dueños de modelos (Codex, Claude, Antigravity, Cursor, Devin) están absorbiendo la función de "panel multi-sesión" y regalándola con la suscripción; el espacio que queda a los independientes es **multi-proveedor + control fino + revisión**.

### Gaps

- No verifiqué precios actuales de Nimbalyst, Paradev, Factory, OpenHands Cloud ni Kilo Desktop; sus páginas de pricing no se consultaron en esta pasada.
- No hay cifra pública fiable de usuarios/instalaciones de Conductor, Paradev o Maestro; solo Vibe Kanban declara 30.000 activos y Codex "más de un millón de desarrolladores" (dato de febrero de 2026, no específico de la app).
- Estrellas de GitHub y fechas de última release son snapshots; no se auditó actividad commit por commit.

---

## Matriz de capacidades: ¿observa sesiones nativas, tiene terminal persistente, permite lanzar/parar/escribir, crea repos/workspaces, control remoto y asistente global?

### Takeaway

Ningún producto combina las seis columnas. Los que **observan sesiones nativas ajenas** son minoría (Maestro declara importar sesiones previas; Agent Deck y OpenHands leen/hospedan agentes de varios proveedores; el resto solo ve lo que lanza). El **terminal persistente real** (que sobrevive al cierre de la app o reinicio) lo tienen Conductor Cloud, cmux, Claude Code agent view y Agent Deck/tmux; los cockpits Electron suelen depender del proceso vivo. El **asistente que conoce el estado global** es la columna más vacía: solo Agent Deck (conductor), Maestro (group chat) y los asistentes monolíticos de Anthropic/OpenAI se acercan.

### Cited Findings

| Producto | Plataforma | Open source / licencia | Precio | Observa sesiones nativas ajenas | Terminal persistente | Lanzar / parar / escribir agentes | Crea repos o workspaces | Remoto / móvil | Asistente con estado global |
|---|---|---|---|---|---|---|---|---|---|
| **Conductor** | macOS + iOS; cloud | No (propietario) | Free; Pro $50/mes; Teams $60/usuario | No: solo las que lanza ([pricing](https://conductor.build/pricing)) | Sí en cloud (sandbox sigue al cerrar la app); local no | Sí (prompt, review, merge) | Sí: worktrees + workspaces | Sí: app móvil y cloud (Pro) | No documentado |
| **Nimbalyst** (ex-Crystal) | Desktop (Electron) | El repo Crystal era MIT; Nimbalyst no verificado | No verificado | No: sesiones que lanza | No documentado | Sí | Sí: worktrees + kanban | No documentado | No documentado |
| **Vibe Kanban** | Desktop/web local (`npx`) | Sí (repo público) | Gratis (sunset) | No | Limitado al proceso | Sí, vía issues | Sí: worktree por tarea | No | No |
| **Claude Squad** | Terminal (macOS/Linux) | AGPL-3.0 | Gratis | No | tmux (persiste mientras viva la sesión tmux) | Sí: crear, matar, attach, commit/push | Sí: worktree por tarea | No | No |
| **Agent Deck** | TUI macOS/Linux/WSL + web | MIT | Gratis | Parcial: descubre/importa y gestiona sesiones de varios CLIs; "remote decks" | Sí: tmux + daemon | Sí: send/queue/fork/restart | Sí: worktrees + setup scripts | Sí: web + Telegram/Slack/Discord | **Sí**: "conductor" que supervisa y escala |
| **Paradev** (ex-Superset) | macOS + móvil + hosts SSH | Source-available, ELv2 | Free tier; planes no verificados | No: workspaces propios | Sí: hosts remotos siguen al dormir el portátil | Sí: CLI/SDK/MCP | Sí: worktrees + automations | Sí: SSH + app móvil | No documentado (MCP permite agentes externos) |
| **Maestro** | Desktop macOS/Win/Linux | AGPL-3.0 | Gratis | **Sí**: importa sesiones existentes de todos los proveedores | Parcial (sesiones propias + resume) | Sí: mensajes, fork, CLI headless | Sí: worktrees + playbooks | **Sí**: web server + QR + Cloudflare | **Parcial**: group chat con moderador |
| **cmux** | macOS (+ iOS beta) | GPL | Gratis; Pro para iOS/cloud | Solo lo que corre en sus terminales | **Sí**: restaura panes y sesiones tras reinicio | Sí: CLI/socket, send input, leer pantalla | No crea repos; sí workspaces | Sí: iOS beta, SSH, tmux remoto | No |
| **Happy** | Desktop + iOS/Android | MIT | Gratis | Solo sesiones emparejadas | Parcial (relay E2E) | Sí: escribir/continuar | No | **Sí**: móvil E2E | No |
| **Command Center** | Desktop + navegador local | No verificado | Free; $9; $19/mes | No | No | Sí | No documentado | Solo navegador local | No (walkthroughs/refactor agents) |
| **Codex app** | macOS (feb-2026), Windows (mar-2026); luego ChatGPT desktop | No (CLI sí es OSS) | Incluido en ChatGPT | Parcial: hereda historial del CLI/IDE | Sesiones gestionadas por la app | Sí | Sí: worktrees | Limitado (ChatGPT desktop) | Parcial (Automatizaciones, skills) |
| **Claude Code desktop / agent view** | macOS/Windows; CLI | No | Incluido en planes Claude | **Parcial**: ve sesiones en background, no terminales ajenas | **Sí**: supervisor process | Sí: dispatch/peek/reply/stop | Sí: worktrees | Limitado | Parcial (resúmenes Haiku por sesión) |
| **Cursor 2.0** | macOS/Win/Linux | No | Free/$20/$40 | No | No | Sí | Sí: worktrees | Sí: cloud agents | No |
| **Antigravity** | macOS/Win/Linux | No | Gratis en preview | No | No documentado | Sí | Sí: workspaces | Remote Control (2026) | Parcial: knowledge base + Artifacts |
| **Devin Desktop (Windsurf)** | macOS/Win/Linux | No | Free/$20/$200 | No | No | Sí | Sí: worktrees | Devin cloud | Cascade (por repo) |
| **Factory** | Desktop + CLI/IDE/Slack | No | Desde $20/mes | No | "Droid Computers" persistentes | Sí | Sí | Slack/navegador | Coordinador de droids |
| **OpenHands Agent Canvas** | Web/self-hosted | **MIT** | Gratis self-host; Cloud/Enterprise | **Sí**: ejecuta agentes ACP de varios proveedores | Sí si el backend es always-on | Sí | Sí: repos + sandboxes | Cloud/remoto | No (control plane, no asistente) |
| **GitHub Agent HQ** | GitHub/VS Code/móvil/CLI | No | Incluido en Copilot | Solo agentes conectados a GitHub | En cloud (Actions) | Sí: asignar/dirigir | Sí: repos/PRs | Sí: móvil | No |
| **Goose** | Desktop + CLI + API | Sí (AAIF) | Gratis | No | No | Sí (un agente) | Sí | No | No |
| **Kilo Code** | Desktop beta + IDE + CLI + cloud | MIT (cliente) | Free + uso | No | Cloud agents | Sí | Sí: worktrees/Agent Manager | Cloud | No |
| **Cline** | VS Code/CLI/Desktop beta/cloud | Apache-2.0 | Free + inferencia | No | Cloud sessions | Sí | Sí: branches/PRs | Cloud | No |

- La persistencia real de Conductor Cloud está documentada: "even if you close the Conductor app, work continues", con sandbox Vercel de 8 cores/16 GB — [conductor.build/pricing](https://conductor.build/pricing).
- cmux restaura "windows, workspaces, panes, working directories, and scrollback" tras reiniciar el ordenador, incluidos Claude Code/Codex/OpenCode — [cmux.com FAQ](https://cmux.com/).
- Claude Code agent view mantiene las sesiones sin terminal mediante un supervisor y las preserva al dormir la máquina — [code.claude.com/docs/en/agent-view](https://code.claude.com/docs/en/agent-view).
- Agent Deck detecta estado por polling ("running / waiting / idle / error") y permite enviar mensajes encolados sin interrumpir — [github.com/asheshgoplani/agent-deck](https://github.com/asheshgoplani/agent-deck).
- Maestro declara "Session Discovery: automatically discovers and imports existing sessions from all supported providers, including conversations from before Maestro was installed" — [github.com/RunMaestro/Maestro](https://github.com/RunMaestro/Maestro).
- OpenHands Agent Canvas se define como frontend/control center que corre "OpenHands, Claude Code, Codex, Gemini, Pi, OpenCode, or any ACP-compatible agent across local, remote, and cloud backends" — [github.com/OpenHands/OpenHands](https://github.com/OpenHands/OpenHands).
- El "conductor" de Agent Deck "supervises" las demás sesiones, responde lo rutinario y escala lo interesante al teléfono — [docs/conductor](https://github.com/asheshgoplani/agent-deck/tree/main/docs/conductor).

### Inferences

- **Observar sesiones nativas es el diferenciador más raro y el más difícil**: exige leer transcripts/estado de cada harness (Claude `~/.claude`, Codex, OpenCode, Antigravity) y sobrevivir a cambios de formato. Solo Maestro lo declara explícitamente para importación; Agent Deck y OpenHands lo hacen para agentes que ellos hospedan.
- **Windows es el hueco estructural**: Conductor, cmux, Crystal/Nimbalyst y Codex app (hasta marzo 2026) son/eran macOS-first; Agent Deck en Windows exige WSL; Paradev y Maestro son cross-platform; muy pocos ofrecen terminal nativo Windows (ConPTY). Esto posiciona a Aether en un nicho poco disputado.
- **"Asistente que conoce el estado global"** casi no existe como producto: lo más cercano es el conductor de Agent Deck (texto/Telegram), el group chat de Maestro (por consulta) y los resúmenes por sesión de Claude Code (Haiku). Nadie tiene un modelo del mundo persistente que razone sobre toda la flota y actúe.

### Gaps

- No pude verificar si Nimbalyst conserva la observación de sesiones o solo lanza las suyas; su documentación no se revisó.
- Se desconoce si Paradev tiene asistente conversacional además de MCP/CLI.
- No hay fuente pública sobre latencia/cobertura exacta del "session discovery" de Maestro (¿lee JSONL nativo o solo metadatos?).
- Precios de Paradev, Nimbalyst, Factory y Kilo Desktop no confirmados en esta pasada.

---

## ¿Existe un proyecto open source que sea directamente un "agent radar", "agent observatory", "AI agent command center" o un Jarvis para agentes de código?

### Takeaway

**No existe un proyecto open source llamado "agent radar"/"agent observatory" que sea el equivalente directo de Aether.** Lo más cercano, vivo y con tracción es **Maestro** (command center de escritorio, AGPL, multi-proveedor, importa sesiones, control remoto) y **Agent Deck** (mission control TUI con conductor y telefonía). Hay además varios proyectos pequeños y de nicho, y un paper académico ("Workstream") que describe exactamente un "local-first developer command center". Los proyectos que la gente citaría de memoria —Crystal, Vibe Kanban, Terragon, Roo Code— están discontinuados, en sunset o archivados.

### Cited Findings

- **Maestro** es el match más literal: se define "Agent Orchestration Command Center", es AGPL-3.0, tiene 8.510 commits, 3.5k estrellas y releases activas; incluye descubrimiento de sesiones, worktrees, playbooks, group chat, CLI, dashboard de uso y control remoto por QR — [github.com/RunMaestro/Maestro](https://github.com/RunMaestro/Maestro).
- **Agent Deck** se define "Your AI agent command center"/"mission control", MIT, 4.502 commits, 1.2k estrellas, con conductor, watchers, MCP/Skills managers y web UI — [github.com/asheshgoplani/agent-deck](https://github.com/asheshgoplani/agent-deck).
- **OpenHands Agent Canvas** es el "control center" open source (MIT) más ambicioso en cuanto a correr agentes heterogéneos (ACP) en local/remoto/cloud — [github.com/OpenHands/OpenHands](https://github.com/OpenHands/OpenHands).
- **Workstream** (arXiv 2604.17055) se presenta como "an open-source, local-first developer command center" para el flujo de ingeniería aumentado por IA — [arxiv.org/html/2604.17055v1](https://arxiv.org/html/2604.17055v1). Es investigación, no un producto con comunidad verificable.
- **mission-control** (MeisnerDan) es un "open-source command center for solo entrepreneurs who delegate work to AI agents", basado en Next.js + JSON + daemon `claude -p`; es gestión de tareas/agentes de negocio, no observación de sesiones de coding — [github.com/MeisnerDan/mission-control](https://github.com/MeisnerDan/mission-control).
- **pandaprobe** y el topic `agent-observability` (~550 repos) cubren **observabilidad/tracing de LLMs** (CrewAI, LangGraph, Claude Agent SDK), no cockpits de sesiones de coding — [github.com/topics/agent-observability](https://github.com/topics/agent-observability).
- **awesome-agent-orchestrators** mantiene una lista curada de orquestadores CLI y de escritorio, útil como mapa vivo — [github.com/andyrewlee/awesome-agent-orchestrators](https://github.com/andyrewlee/awesome-agent-orchestrators).
- **Estado de los "de memoria"**: Crystal discontinuado feb-2026 ([repo](https://github.com/stravu/crystal)); Vibe Kanban en sunset ([web](https://www.vibekanban.com/)); Terragon cerrado 9-feb-2026 ([web](https://www.terragonlabs.com/)); Roo Code archivado 15-may-2026 ([frontman](https://frontman.sh/blog/best-open-source-ai-coding-tools-2026/)).
- **GitHub Agent HQ** es la versión propietaria y a escala de plataforma del "command center": mission control multi-agente a través de GitHub, VS Code, móvil y CLI — [github.blog](https://github.blog/news-insights/company-news/welcome-home-agents/).

### Inferences

- La categoría existe y está nombrada ("command center", "mission control"), pero **nadie usa "radar" u "observatorio"**: el vocabulario de Aether (galaxia, órbitas, radar) es diferenciador de marca, no una categoría que otros reclamen.
- Lo que falta sistemáticamente en el open source es la combinación **observación pasiva multi-harness + terminal persistente + asistente accionable**. Maestro y Agent Deck cubren partes; OpenHands cubre ejecución; ninguno cubre las tres con la misma filosofía.
- Los proyectos de "agent observability" (pandaprobe, Langfuse, etc.) son adyacentes pero resuelven otro problema (trazas, coste, evaluación), y confundirlos con competidores sería un error de categoría.

### Gaps

- No hay forma de saber cuántos usuarios reales tienen Maestro o Agent Deck más allá de estrellas/forks; no publican DAU.
- No verifiqué si existe algún repo privado o de nicho llamado literalmente "agent-radar" con tracción; las búsquedas devolvieron sobre todo listas y observabilidad LLM.
- Workstream no tiene release público verificable en la búsqueda; podría ser solo paper.

---

## ¿Cuál es el líder de categoría y por qué? ¿Qué hace la gente hoy en su lugar?

### Takeaway

Hay **dos líderes distintos**: el líder *de categoría* (producto independiente que definió el género) es **Conductor**, por antigüedad, narrativa, distribución Mac, pricing claro, cloud + móvil y SOC 2; el líder *de facto por uso* es la **app nativa del proveedor** —Claude Code desktop/agent view y Codex app/ChatGPT desktop— porque viene incluida en la suscripción y elimina el coste de adopción. Antes de adoptar un cockpit, la mayoría sigue usando **tmux + git worktrees + varias terminales/ventanas de VS Code**, o simplemente varias pestañas de Claude Code.

### Cited Findings

- Conductor se presenta y es reseñado como "the first agent orchestration Mac app" y "a Mac app that lets you run a bunch of Claude Codes in parallel" — [YouTube/entrevista](https://www.youtube.com/watch?v=tSoHkOzI4To), [Reddit r/ClaudeAI](https://www.reddit.com/r/ClaudeAI/comments/1m8fq16/conductor_a_mac_app_that_lets_you_run_a_bunch_of/), [The New Stack](https://thenewstack.io/a-hands-on-review-of-conductor-an-ai-parallel-runner-app/).
- Conductor tiene el modelo comercial más completo de los independientes: free local, Pro $50 con cloud/API/móvil, Teams $60, Enterprise con SAML/SCIM, SOC 2 Type II y sandboxes Vercel — [conductor.build/pricing](https://conductor.build/pricing).
- El propio ecosistema lo usa como referencia de comparación: Paradev, Command Center, Augment e incluso blogs de terceros tienen páginas "vs Conductor" — [cc.dev/compare/conductor](https://www.cc.dev/compare/conductor), [augmentcode](https://www.augmentcode.com/tools/intent-vs-conductor-macos-agent-orchestrators), [codeagentswarm](https://www.codeagentswarm.com/en/guides/conductor-vs-codeagentswarm).
- OpenAI afirma que "más de un millón de desarrolladores" usaron Codex en el mes previo a febrero de 2026 y que la app es "a command center for agents"; el producto se incluye en ChatGPT Plus/Pro/Business/Enterprise/Edu — [openai.com](https://openai.com/index/introducing-the-codex-app/).
- Anthropic añadió sessions hub a Claude Code desktop en octubre de 2026 y agent view en research preview, ambos incluidos en los planes Claude — [daily.dev](https://daily.dev/posts/claude-code-desktop-app-adds-a-sessions-hub-for-running-multiple-sessions-dly8akk9k), [code.claude.com](https://code.claude.com/docs/en/agent-view).
- Antigravity se lanzó gratis en preview con "generous rate limits" y Agent Manager; Google lo posiciona como "home base for software development in the era of agents" — [antigravity.google](https://antigravity.google/blog/introducing-google-antigravity/).
- La práctica por defecto sigue siendo tmux + worktrees: guías de 2026 explican montar paneles tmux por agente, `send-keys` para despachar y un fichero compartido como canal — [crystl.dev](https://crystl.dev/blog/agent-team-in-tmux/), [ksingh7](https://ksingh7.medium.com/watch-claude-code-agents-work-side-by-side-a-tmux-setup-guide-1ef3ba1531c4), [tmux.app](https://tmux.app/doc/claude-code-tmux/). Claude Squad, Agent Deck y Agent of Empires existen precisamente para envolver ese flujo — [claude-squad](https://github.com/smtg-ai/claude-squad), [agent-deck](https://github.com/asheshgoplani/agent-deck), [agent-of-empires](https://agent-of-empires.com/).
- El discurso de Product Hunt/HN/Reddit de 2026 gira en torno a "ya no puedo seguir 5 terminales": hilos como "How are you orchestrating your AI agents?" y "I built a terminal that doesn't kill your coding agents when you close it" son evidencia de la necesidad — [reddit/vibecoding](https://www.reddit.com/r/vibecoding/comments/1treg0v/how_are_you_orchestrating_your_ai_agents/), [reddit](https://www.reddit.com/r/vibecoding/comments/1qk8wef/i_built_a_terminal_that_doesnt_kill_your_coding/).

### Inferences

- "Líder" depende de la métrica: por **definición de categoría y marca**, Conductor; por **volumen real de uso**, las apps nativas (Claude/Codex), que además tienen ventaja de distribución y de acceso al estado interno del agente. Un independiente no puede competir en "profundidad de integración" con el dueño del harness, solo en **anchura multi-proveedor**.
- La barrera de adopción de los cockpits es el **doble coste**: pagas el cockpit además de las suscripciones, y encima tienes que migrar tu forma de trabajar (workspaces, worktrees, ramas). Eso explica que la gente se quede en tmux hasta que el dolor es alto.
- La ventana de oportunidad para un producto nuevo no es "otro tablero de worktrees" (saturado y commoditizado por los nativos), sino **observar lo que ya corre** y **actuar sobre ello** sin obligar a migrar.

### Gaps

- No hay datos públicos de cuota de mercado ni de ingresos de Conductor, Paradev ni Maestro; "líder" se argumenta por antigüedad, narrativa y superficie de producto, no por revenue verificado.
- No encontré encuestas representativas de "qué usa la gente en su lugar"; la evidencia es cualitativa (hilos, guías, reviews).

---

## ¿Qué combinación de capacidades de Aether no cubre ninguno de ellos?

### Takeaway

La combinación defendible de Aether es: **observación pasiva en tiempo real de sesiones nativas ya existentes, de cinco harness heterogéneos, en Windows nativo, con terminales ConPTY persistentes, más un asistente residente con modelo del mundo que puede actuar sobre la flota y una capa espacial (galaxia pixel-art) que hace legible el estado de un vistazo**. Ningún producto reúne esas cinco cosas; cada una existe por separado en algún competidor.

### Cited Findings

- **Observación pasiva multi-harness**: el único que declara importar sesiones previas de varios proveedores es Maestro ("discovers and imports existing sessions from all supported providers, including conversations from before Maestro was installed") — [RunMaestro](https://github.com/RunMaestro/Maestro). Agent Deck y OpenHands gestionan varios agentes, pero como sesiones que ellos hospedan — [agent-deck](https://github.com/asheshgoplani/agent-deck), [OpenHands](https://github.com/OpenHands/OpenHands). Conductor, Paradev, Vibe Kanban, Claude Squad y cmux solo ven lo que lanzan o lo que corre en sus terminales — [conductor.build](https://conductor.build/), [paradev.com](https://paradev.com/), [claude-squad](https://github.com/smtg-ai/claude-squad), [cmux](https://cmux.com/).
- **Windows nativo con terminal persistente**: Agent Deck corre en Windows solo vía WSL — [agent-deck](https://github.com/asheshgoplani/agent-deck); Conductor, cmux y Crystal/Nimbalyst son macOS; Codex app llegó a Windows en marzo de 2026 — [OpenAI](https://openai.com/index/introducing-the-codex-app/). No encontré ningún competidor que declare ConPTY ni terminal nativo Windows persistente.
- **Asistente residente que actúa**: el "conductor" de Agent Deck supervisa y escala, pero vive en Telegram/Slack/Discord y opera por mensajes — [docs/conductor](https://github.com/asheshgoplani/agent-deck/tree/main/docs/conductor). El group chat de Maestro consulta agentes, pero no gobierna la flota — [Maestro](https://github.com/RunMaestro/Maestro). Claude Code tiene resúmenes por sesión (Haiku) y voz push-to-talk en agent view, pero solo para sus propias sesiones — [agent-view](https://code.claude.com/docs/en/agent-view). Antigravity tiene knowledge base y Artifacts, no un asistente de flota — [Antigravity](https://antigravity.google/blog/introducing-google-antigravity/).
- **Voz push-to-talk**: Claude Code agent view soporta dictado en hold mode dentro del input de dispatch y del peek — [agent-view](https://code.claude.com/docs/en/agent-view). No encontré otro cockpit con voz push-to-talk integrada.
- **Visualización espacial/ambiental**: nadie usa una metáfora espacial de flota. Antigravity usa un Manager con inbox y panel lateral — [Antigravity](https://antigravity.google/blog/introducing-google-antigravity/); Maestro tiene un "Document Graph" de markdown, no de agentes — [Maestro](https://github.com/RunMaestro/Maestro); Agent Deck usa lista con iconos de estado — [agent-deck](https://github.com/asheshgoplani/agent-deck). La "galaxia" es territorio libre.
- **Crear proyectos y repos desde el asistente**: Paradev tiene CLI/SDK/MCP y automatizaciones que abren PRs — [paradev.com](https://paradev.com/); Codex Automations crea PRs y corre en schedule — [OpenAI](https://openai.com/index/introducing-the-codex-app/); GitHub Agent HQ asigna tareas y sigue PRs — [github.blog](https://github.blog/news-insights/company-news/welcome-home-agents/). Pero ninguno lo expone como una **herramienta conversacional del asistente residente** ("créame el repo y arranca dos agentes").

### Inferences

- La ventaja de Aether no es una feature aislada sino el **bucle cerrado**: ver (radar) → entender (modelo del mundo) → hablar (voz/chat) → actuar (escribir/parar/iniciar/crear repo) → volver a ver. Los competidores tienen aristas: Conductor ve y lanza pero no asiste; Agent Deck asiste pero en terminal y por chat externo; Claude/Codex asisten pero solo con su proveedor; Antigravity visualiza tareas pero no sesiones ajenas.
- El riesgo principal es de **mantenimiento de integraciones**: observar sesiones nativas de cinco harness es frágil (cambios de formato, permisos, sandboxes). Ese es también el foso: quien lo haga bien tiene un dato propietario (estado agregado de la flota) que ningún nativo tendrá.
- La galaxia pixel-art y la voz son **diferenciadores de adopción/afecto**, no de productividad medible; sirven para que el producto se recuerde y se muestre, pero la retención dependerá de que el asistente acierte al actuar.

### Gaps

- No hay validación de usuario de que la metáfora espacial mejore la toma de decisiones frente a una lista; es una hipótesis de diseño, no un hecho medido.
- No se verificó si Antigravity 2.0/Teamwork expone sesiones de terceros o solo las suyas; la documentación consultada es de producto, no de arquitectura.
- Queda abierto si el "modelo del mundo reconstruido cada turno" de Aether escala en coste/latencia con decenas de sesiones; ningún competidor publica una arquitectura comparable para benchmark.
