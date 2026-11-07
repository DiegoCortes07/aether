# Terminales, multiplexores y workspaces para varios agentes (estado: noviembre de 2026)

Alcance: capa terminal/workspace exclusivamente. No se analizan aquí los productos como agentes (calidad del modelo, precios, etc.), solo cómo lanzan, aíslan, observan, aprueban y mantienen vivos agentes CLI. Baseline de comparación: el host de terminales de Aether (`docs/terminal-host.md` en este repo), con ConPTY, proceso sin ventana, sesiones que sobreviven al cierre de la UI, vínculo por marcadores del shell y escritura protegida por `expectedOwner`.

Nota de método: los datos de actividad de repositorios provienen de la API de GitHub consultada el 3 de noviembre de 2026; el resto, de documentación y README oficiales salvo que se indique lo contrario. El campo `pushed_at` de la API va en UTC, por lo que un push fechado "4 nov" corresponde a la tarde/noche del 3 en husos al oeste de UTC; no es actividad futura.

## 1. Multiplexores clásicos: tmux, zellij, screen, WezTerm, Windows Terminal, kitty, Ghostty, Warp y Tabby

### Takeaway

Los multiplexores clásicos resolvieron la persistencia y el layout, no la semántica de agentes. Entre 2025 y 2026 los terminales añadieron notificaciones, pestañas verticales y detección de estado, pero solo los que tienen un demonio/servidor propio (tmux, zellij, WezTerm con dominio Unix, Herdr, Paradev, cmux con `local-tmux`) mantienen procesos vivos al cerrar la ventana; el resto restaura layout, no procesos. En Windows nativo, zellij 0.45 y Herdr son las excepciones relevantes.

### Cited Findings

**tmux**
- tmux guarda todo el estado en un proceso servidor en segundo plano; los clientes se adjuntan por un socket en `/tmp`. Desadjuntar (`C-b d`) deja la sesión y sus programas corriendo; `attach` vuelve a ella. — [tmux wiki, Getting Started](https://github.com/tmux/tmux/wiki/Getting-Started)
- El servidor termina por defecto cuando no quedan programas en ejecución; `kill-server` lo mata entero. Es persistencia frente a desconexión del cliente, no frente a reinicio de la máquina. — [tmux wiki](https://github.com/tmux/tmux/wiki/Getting-Started)
- tmux no tiene concepto de "agente": la capa de agentes la ponen herramientas externas. Claude Squad lo usa para aislar cada sesión y Agent Deck lo usa como transporte y como barra de notificaciones. — [Claude Squad](https://github.com/smtg-ai/claude-squad); [Agent Deck](https://github.com/asheshgoplani/agent-deck)

**zellij**
- zellij 0.44 (23 de marzo de 2026) añadió soporte nativo de Windows, gestor de layouts, attach remoto por HTTPS desde la terminal, compartición de sesión de solo lectura y automatización por CLI: `list-panes`, `send-keys`, `dump-screen` y `subscribe` a cambios de viewport/scrollback. — [Zellij 0.44](https://zellij.dev/news/remote-sessions-windows-cli/)
- El cliente web existe desde 0.43; con 0.44 se puede hacer `zellij attach https://ejemplo/sesion` sin navegador. — [Zellij 0.44](https://zellij.dev/news/remote-sessions-windows-cli/); [cliente web](https://zellij.dev/tutorials/web-client/)
- La "resurrección de sesión" (desde 0.39) persiste y restaura sesiones entre reinicios; es restauración de layout/comandos, no continuidad de los procesos originales. — [Zellij 0.39](https://zellij.dev/news/session-resurrection-ui-components/)
- El gestor de sesiones (`Ctrl o` + `w`) unifica crear, adjuntar y resucitar sesiones. — [Zellij 0.44](https://zellij.dev/news/remote-sessions-windows-cli/)
- zellij 0.45 (20 de agosto de 2026; 0.45.1 el 28) añadió sesiones anidadas de primera clase (zellij dentro de zellij tras un SSH, con `Ctrl o` + `f` para controlarlas), interfaz web móvil con teclado en pantalla y PWA instalable, integración de prompts OSC 133 y consolidación de notificaciones OSC 9/99/777 al protocolo que soporte el terminal anfitrión. — [Zellij 0.45.0](https://github.com/zellij-org/zellij/releases/tag/v0.45.0); [Zellij 0.45.1](https://github.com/zellij-org/zellij/releases/tag/v0.45.1)

**GNU screen**
- Screen mantiene el mismo modelo clásico de sesión desacoplable del terminal; no ofrece detección de agentes, notificaciones semánticas ni API de control moderna. — [GNU Screen](https://www.gnu.org/software/screen/)

**WezTerm**
- WezTerm tiene "dominios de multiplexación": un servidor mux separado al que la GUI se conecta por socket Unix, SSH o TLS. Con configuración, da persistencia tipo tmux; por defecto, las pestañas locales viven hasta que se cierran. — [WezTerm, Multiplexing](https://wezterm.org/multiplexing.html)
- Los dominios SSH permiten conectar la GUI a un servidor WezTerm en una máquina remota. — [WezTerm, Multiplexing](https://wezterm.org/multiplexing.html)

**Windows Terminal**
- Windows Terminal no documenta persistencia de procesos al cerrar la aplicación; la restauración de sesión reconstruye ventanas/pestañas, no los programas que corrían dentro. Las peticiones de persistencia/restauración de instancias siguen en su tracker. — [Windows Terminal issue #766](https://github.com/microsoft/terminal/issues/766)
- Consecuencia práctica: en Windows el patrón para agentes persistentes es un multiplexor aparte (WSL + tmux, zellij nativo desde 0.44, o un host tipo Aether). — inferencia a partir de [Zellij 0.44](https://zellij.dev/news/remote-sessions-windows-cli/) y [Windows Terminal #766](https://github.com/microsoft/terminal/issues/766)

**kitty**
- kitty ofrece control remoto por `kitten @` (enviar texto, listar ventanas, cambiar títulos, etc.), útil para scripting, pero no un demonio de sesiones desacopladas. — [kitty remote control](https://sw.kovidgoyal.net/kitty/remote-control/)
- La petición de sesión persistente/headless sigue abierta; la persistencia se resuelve con tmux u otro multiplexor. — [kitty issue #9318](https://github.com/kovidgoyal/kitty/issues/9318)

**Ghostty**
- Ghostty 1.3 (marzo de 2026) añadió búsqueda de sesiones en la paleta de comandos para saltar a cualquier terminal por título o directorio; 1.4 salió el 27 de octubre de 2026. — [Ghostty 1.3.0](https://ghostty.org/docs/install/release-notes/1-3-0); [Ghostty 1.4.0](https://ghostty.org/docs/install/release-notes/1-4-0)
- No tiene multiplexor ni demonio de sesiones; las peticiones de "session manager" y restauración automática siguen en discusión. — [Ghostty discussion #3358](https://github.com/ghostty-org/ghostty/discussions/3358)
- La comunidad lo combina con tmux precisamente porque "los splits desaparecen" al cerrar. — [Samuel Lawrentz, Ghostty + tmux](https://samuellawrentz.com/blog/ghostty-tmux-productivity/)

**Warp**
- En abril de 2026 Warp lanzó soporte universal de agentes CLI: pestañas verticales con rama, worktrees y PR; centro de notificaciones unificado que recoge avisos de cualquier agente; code review inline que envía comentarios al agente; y "remote control" para publicar una sesión en la nube y manejarla desde el móvil. — [Warp, Universal Agent Support](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp)
- La restauración de sesión guarda ventanas, pestañas, paneles y "recent Blocks" en SQLite; no promete que los procesos sigan vivos. — [Warp, Session Restoration](https://docs.warp.dev/terminal/sessions/session-restoration/)
- Hay una petición específica para restaurar sesiones de agentes CLI tras reiniciar Warp, cerrada como completada en junio de 2026; el enfoque es re-ejecutar el comando de resume del agente, no conservar el proceso. — [warp issue #12505](https://github.com/warpdotdev/warp/issues/12505)

**Tabby**
- Tabby es un terminal Electron multiplataforma con plugins y una edición web autoalojable que sirve el terminal en el navegador mediante un gateway TCP separado. — [Tabby](https://tabby.sh/); [Tabby Web](https://github.com/Eugeny/tabby-web)
- No documenta detección de agentes, aprobaciones ni persistencia de procesos más allá de lo que haga el servidor web subyacente. — [Tabby Web](https://github.com/Eugeny/tabby-web)

**cmux (terminal, no workspace)**
- cmux es un terminal nativo de macOS sobre libghostty, con pestañas verticales que muestran rama, PR, cwd, puertos y última notificación; anillos azules y badges cuando un agente espera. — [cmux README](https://github.com/manaflow-ai/cmux)
- Las notificaciones llegan por secuencias OSC 9/99/777 o por CLI (`cmux notify`) y hooks de agentes; el autor critica que el cuerpo nativo de Claude Code sea siempre "Claude is waiting for your input". — [cmux README](https://github.com/manaflow-ai/cmux)
- Restaura layout, cwd, scrollback best-effort y, si hay hooks, reanuda la sesión nativa del agente; **no** hace checkpoint de procesos vivos. Para detach/reattach real ofrece `cmux local-tmux` (opt-in), que no sobrevive a logout, reinicio ni apagón. — [cmux README](https://github.com/manaflow-ai/cmux)
- Expone CLI y socket API para crear workspaces, dividir paneles, enviar teclas y leer pantalla. — [cmux README](https://github.com/manaflow-ai/cmux)

**Herdr (el competidor arquitectónico más directo)**
- Herdr es un único binario Rust (Apache-2.0) que corre en macOS, Linux y Windows; los terminales viven en `herdr-core`, un servidor en segundo plano, no en la ventana. Cerrar el cliente o perder SSH no detiene el trabajo. — [Herdr README](https://github.com/herdrdev/herdr)
- Activo y en crecimiento: 47.896 estrellas, última release v0.9.5 (14 de octubre de 2026), push el 3 de noviembre. — [GitHub API / repo](https://github.com/herdrdev/herdr)
- Tras reiniciar el servidor o la máquina, Herdr restaura el layout y puede reanudar sesiones de agentes soportadas, pero **los procesos originales no sobreviven**. — [Herdr README](https://github.com/herdrdev/herdr)
- Marca cada panel como `working`, `blocked` o `idle`; los agentes pueden manejarlo por CLI/socket para crear paneles y esperar a que otro esté bloqueado. — [Herdr README](https://github.com/herdrdev/herdr)
- En actualizaciones hace handoff de los PTY masters por socket Unix: pausa lectores, duplica FDs, arranca el servidor nuevo en modo import y el viejo sale sin matar los grupos de procesos. — [Herdr blog](https://herdr.dev/blog/live-updates-without-killing-your-terminal-processes/)
- La comparativa independiente de Nimbalyst lo describe como "runtime y multiplexor" para macOS/Windows/Linux, con reattach por SSH y Apache-2.0. — [Nimbalyst, Open Source Agent Workspaces 2026](https://nimbalyst.com/blog/open-source-agent-workspace-alternatives-2026/)

**Paseo (daemon + clientes)**
- Paseo ejecuta un servidor local ("daemon") que gestiona los agentes; la app de escritorio, la móvil, la web y la CLI son clientes de ese daemon. — [getpaseo/paseo](https://github.com/getpaseo/paseo)
- Un worktree por agente, orquestación integrada (un agente puede crear worktrees, lanzar a otros y hablar con ellos entre proveedores), editor, diffs, PRs, terminales y navegador en la misma ventana; la app móvil es la app completa, nativa en iOS y Android. — [getpaseo/paseo](https://github.com/getpaseo/paseo)
- Los plugins corren en el daemon y aparecen en todos los clientes: pantallas, comandos, ciclo de vida del agente y aprobación de permisos. — [getpaseo/paseo](https://github.com/getpaseo/paseo)
- La comparativa lo sitúa como AGPL-3.0, con worktrees, apps iOS/Android y entrada de voz. — [Nimbalyst, Open Source Agent Workspaces 2026](https://nimbalyst.com/blog/open-source-agent-workspace-alternatives-2026/)
- Activo: 22.960 estrellas, v0.15.0 publicada el 3 de noviembre de 2026, sin telemetría ni login obligatorio. — [GitHub API / repo](https://github.com/getpaseo/paseo)

**Estado vivo/abandonado (3 nov 2026)**
| Herramienta | Señal | Estado |
|---|---|---|
| tmux | 3.8 el 9 sep 2026; wiki actualizada ago 2026 | Vivo |
| zellij | 0.45.1 en ago 2026; Windows nativo, cliente web móvil, sesiones anidadas | Vivo, muy activo |
| GNU screen | Mantenido, sin features de agentes | Vivo, modo mantenimiento |
| WezTerm | Docs y releases activos | Vivo |
| Windows Terminal | Desarrollo activo, sin persistencia de procesos | Vivo |
| kitty | Desarrollo activo; persistencia no nativa | Vivo |
| Ghostty | 1.4 el 27 oct 2026 | Vivo, muy activo |
| Warp | Agentes universales abr 2026; changelog continuo | Vivo, comercial |
| Tabby | Web + plugins; actividad moderada | Vivo |
| cmux | 28.677 estrellas; push 4 nov 2026 | Vivo, muy activo; macOS only |
| Herdr | Apache-2.0; 47.896 estrellas; v0.9.5 (14 oct 2026); push 3 nov 2026 | Vivo, muy activo; Windows aún "beta" según docs |
| Paseo | AGPL; 22.960 estrellas; v0.15.0 (3 nov 2026); clientes múltiples | Vivo, muy activo |

### Inferences

- La frontera real no es "multiplexor vs terminal", sino **quién es dueño del PTY**: si el PTY vive en la GUI, cerrar la app mata al agente; si vive en un servidor/demonio, la GUI es solo una vista. tmux, zellij, WezTerm (dominio Unix), Herdr, Paradev, Paseo y Aether están en el segundo grupo; Ghostty, kitty, Windows Terminal y Tabby (salvo su web) están en el primero.
- zellij 0.45 es hoy el multiplexor clásico con mejor superficie para agentes (CLI de introspección, `subscribe`, web móvil, Windows nativo), pero sigue sin semántica de "esperando aprobación": esa capa la tiene que construir el producto que lo envuelve.
- La restauración de layout se está vendiendo como "sesiones que sobreviven", pero casi siempre significa re-ejecutar un comando de resume con un session id, no conservar memoria, procesos hijos ni estado interno del agente. La distinción importa para agentes que ejecutan tests o servidores.
- En Windows, la elección real es entre WSL+tmux, zellij 0.45 nativo o un host propio tipo Aether/Herdr; los terminales nativos (Windows Terminal, Tabby) no cubren persistencia.

### Gaps

- No encontré documentación oficial de Windows Terminal que prometa procesos vivos tras cerrar la app; solo restauración de disposición. No puedo afirmar que sea imposible por configuración, solo que no está documentado.
- No hay datos públicos comparables de consumo de memoria/CPU por sesión entre estos multiplexores.
- Ghostty podría estar desarrollando "sessions" (hay discusión y posts), pero a noviembre de 2026 no encontré documentación de release que lo confirme como persistencia de procesos.

## 2. Herramientas específicas para agentes (2025-2026): qué capa resuelve cada una

### Takeaway

Hay tres capas y conviene no confundirlas: (a) **gestores de flota TUI sobre tmux** (Claude Squad, Agent Deck), que añaden worktrees, estado y diff sin salir del terminal; (b) **workspaces de escritorio con worktree + review + PR** (Conductor, Paradev/Superset, Vibe Kanban, Nimbalyst, Orca), que convierten el ciclo del agente en una UI de tareas; y (c) **planos de control remotos/móviles** (Happy, Omnara, VibeTunnel, Paseo, cmux iOS, Conductor iOS), que separan el proceso del agente del dispositivo desde el que lo miras. El mercado se consolidó rápido: Crystal → Nimbalyst, Superset → Paradev, Vibe Kanban → comunidad, Terragon → cerrado.

### Cited Findings

**Claude Squad**
- TUI en terminal que gestiona Claude Code, Codex, Gemini, Aider y otros en "workspaces separados"; usa **tmux** para las sesiones y **git worktrees** para aislar el código. — [Claude Squad README](https://github.com/smtg-ai/claude-squad)
- Incluye modo `--autoyes` (aceptar prompts automáticamente), revisión de diff antes de aplicar, commit/push de la rama (`s`) y checkout (`c`). — [Claude Squad README](https://github.com/smtg-ai/claude-squad)
- Último push: 20 de agosto de 2026; 8.727 estrellas. Vivo pero con mantenimiento lento (no hay push en los ~2,5 meses previos a esta nota). — [GitHub API / repo](https://github.com/smtg-ai/claude-squad)

**Agent Deck**
- TUI en Go sobre tmux que muestra todas las sesiones con estado **running / waiting / idle / error**, detectado por polling inteligente del panel. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Barra de notificaciones en el status de tmux: las sesiones `waiting` aparecen como `[1] frontend [2] api`, y `Ctrl+b` + número salta a ellas. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Worktrees por sesión, con `worktree finish` (merge + remove + delete) y `worktree cleanup` para huérfanos; scripts de setup/teardown por repo. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Sandbox Docker opcional con el proyecto bind-mounteado read-write; comparte la autenticación de las tools del host, salvo el login de Claude en macOS (Keychain), que se deja aparte para no bifurcar la cadena de refresh OAuth y desloguear el host. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- "Conductor": una sesión de agente persistente que supervisa a las demás, responde lo rutinario y escala a Telegram/Slack/Discord/Mattermost; los grupos tienen `max_concurrent` para serializar o limitar paralelismo. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Los hooks de worktree (setup/destruction) son código del repo; se aprueban por hash sha256, ruta real y modo de ejecución, y la aprobación vive fuera del repo. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Activo: push el 2 de noviembre de 2026; 1.208 estrellas; macOS, Linux y Windows vía WSL. — [GitHub API / repo](https://github.com/asheshgoplani/agent-deck)

**Crystal**
- Fue una GUI temprana para correr varias sesiones de Claude Code en paralelo con worktrees, estado visual, diffs, rebase/squash y ejecución del build. — [Nimbalyst, Crystal](https://nimbalyst.com/blog/crystal-supercharge-your-development-with-multi-session-claude-code-management/)
- "Crystal ya no se desarrolla. Nimbalyst es el sucesor." El post original se actualizó el 9 de agosto de 2026. — [Nimbalyst, Crystal](https://nimbalyst.com/blog/crystal-supercharge-your-development-with-multi-session-claude-code-management/)
- Último push del repo: 26 de febrero de 2026; 3.130 estrellas; el repo no está archivado, pero el producto está discontinuado. — [GitHub API / repo](https://github.com/stravu/crystal)

**Conductor**
- App de macOS que corre Claude Code, Codex, Cursor y OpenCode en paralelo; cada tarea tiene su workspace, rama, archivos, terminal, diff y ruta de review. — [Conductor docs](https://www.conductor.build/docs)
- Modelo: proyecto → repositorio → workspace → rama → working tree; los working trees se crean con **git worktrees**. Una rama solo puede estar en un workspace a la vez. — [Conductor, Isolated workspaces](https://www.conductor.build/docs/concepts/workspaces-and-branches)
- "El aislamiento del workspace es aislamiento de desarrollo, no una frontera de seguridad. Los agentes y comandos corren en tu Mac con tus permisos de usuario." — [Conductor docs](https://www.conductor.build/docs/concepts/workspaces-and-branches)
- El sitio ofrece desktop, móvil y "cloud"; la introducción de la documentación describe ejecución en el Mac. No encontré una página que detalle qué pasa con los procesos al cerrar la app. — [Conductor](https://www.conductor.build/); [Conductor docs](https://www.conductor.build/docs)

**Vibe Kanban**
- Kanban para planificar issues y lanzar agentes en workspaces; cada workspace da al agente rama, terminal y dev server; incluye diff con comentarios inline, preview con devtools, 10+ agentes y creación/merge de PR. — [Vibe Kanban README](https://github.com/BloopAI/vibe-kanban)
- Los worktrees son **efímeros** y se limpian automáticamente al terminar el intento; hay scripts de setup y cleanup por turno. — [Vibe Kanban, Monitoring](https://vibekanban.com/docs/core-features/monitoring-task-execution)
- Las aprobaciones acción por acción existen para Codex; la doc dice que Claude Code "coming soon" (puede estar desactualizada). — [Vibe Kanban, Monitoring](https://vibekanban.com/docs/core-features/monitoring-task-execution)
- Bloop, la empresa, cerró el 10 de abril de 2026; el proyecto sigue como open source mantenido por la comunidad. Los servicios remotos (issues, comentarios, proyectos, organizaciones) se retiraron a los 30 días y la arquitectura pasa a ser totalmente local. — [Vibe Kanban, Goodbye bloop](https://www.vibekanban.com/blog/shutdown)
- **Contradicción a señalar:** el README dice "Vibe Kanban is sunsetting", pero el repo tuvo push el 3 de noviembre de 2026 y 28.582 estrellas. "Sunsetting" se refiere a la empresa y al producto cloud, no a que el código esté congelado. — [README](https://github.com/BloopAI/vibe-kanban); [GitHub API](https://github.com/BloopAI/vibe-kanban)

**Superset → Paradev**
- Renombrado: "Paradev (formerly Superset)"; el binario y el CLI siguen siendo `superset`. — [Paradev README](https://github.com/paradevai/paradev)
- Un worktree, rama y terminales por tarea; panel de cambios para revisar, commit, push y PR; navegador con puertos por workspace; estado del agente en la barra lateral; hosts remotos, apps iPhone/iPad y automatizaciones (Pro). — [Paradev README](https://github.com/paradevai/paradev)
- **Los agentes corren en un demonio de terminal en segundo plano, no en la ventana.** Cerrar la ventana, salir con ⌘Q o instalar una actualización no los detiene; al reabrir, cada terminal se reengancha con su scrollback. "Quit Paradev Completely" sí termina todas las sesiones; reiniciar/apagar el equipo también. — [Paradev, Keep Agents Running](https://docs.paradev.com/keep-agents-running)
- Para seguir alcanzable desde el móvil con la app cerrada, el CLI standalone puede correr el host: `superset auth login` y `superset start --daemon`. — [Paradev, Keep Agents Running](https://docs.paradev.com/keep-agents-running)
- Plataformas: macOS (ARM/Intel), Linux AppImage experimental; **Windows no disponible**. Licencia Elastic 2.0 (source-available, no OSI). — [Paradev README](https://github.com/paradevai/paradev)
- Activo: 15.887 estrellas, push 4 nov 2026. — [GitHub API / repo](https://github.com/paradevai/paradev)

**Nimbalyst / Orca / T3 Code**
- Nimbalyst (sucesor de Crystal) es un workspace visual con sesiones Claude Code/Codex/OpenCode, worktree opcional, tablero de sesiones y diff review; macOS, Windows, Linux e iOS. — [Nimbalyst, comparativa](https://nimbalyst.com/blog/open-source-agent-workspace-alternatives-2026/)
- Orca se define como "ADE": agentes en worktrees, design mode que manda HTML/CSS/screenshot al prompt, worktrees SSH, diff annotation, GitHub/Linear; MIT, macOS/Windows/Linux, iOS y Android. — [Nimbalyst, comparativa](https://nimbalyst.com/blog/open-source-agent-workspace-alternatives-2026/)
- T3 Code es una "superficie de control" del harness con app móvil y worktrees nativos; MIT, macOS/Windows/Linux/web/iOS/Android, muy temprano ("expect bugs"). — [Nimbalyst, comparativa](https://nimbalyst.com/blog/open-source-agent-workspace-alternatives-2026/)

**Happy**
- Happy envuelve Claude Code en la computadora (`happy`), cifra lo que ocurre y lo manda a un relay que solo ve blobs cifrados; la app móvil descifra y muestra. — [Happy, How It Works](https://happy.engineering/docs/how-it-works/)
- El relay existe para atravesar firewalls; la clave de cada sesión se cifra con la clave pública de la cuenta, así que el servidor no puede leer código ni metadatos. — [Happy, How It Works](https://happy.engineering/docs/how-it-works/)
- El CLI original está en modo mantenimiento: sigue funcionando y recibe arreglos críticos, pero las features nuevas van a la app de escritorio; la app móvil sirve para ambos. — [Happy docs](https://happy.engineering/docs/how-it-works/)
- Activo: 24.474 estrellas, push 4 nov 2026. — [GitHub API / repo](https://github.com/slopus/happy)

**Omnara**
- Nació como "run Claude Code from anywhere": un wrapper de CLI que monitoriza la entrada de la plataforma y de la CLI y continúa cuando el usuario responde desde cualquiera de los dos lados. — [HN, Show HN: Omnara](https://news.ycombinator.com/item?id=44878650)
- Hoy se presenta como "open-source managed agent platform", alternativa autoalojable a Claude Managed Agents y a la Agents API de OpenAI, con dashboard, CLI, REST y SDK. — [omnara-ai/omnara](https://github.com/omnara-ai/omnara); [Omnara](https://www.omnara.com/)
- Activo: 3.349 estrellas, push 4 nov 2026. El pivote significa que ya no compite directamente en la capa "terminal remota". — [GitHub API / repo](https://github.com/omnara-ai/omnara)

**Terragon**
- Orquestador de agentes en la nube (Claude Code, Codex, Gemini, Amp): cada tarea corre en un contenedor aislado con su copia del repo, rama propia, commits/PR generados por IA y notificaciones en el navegador. — [Terragon OSS README](https://github.com/terragon-labs/terragon-oss)
- **Cerrado.** El repositorio es un snapshot open source "at the time of shutdown", del 16 de enero de 2026, sin mantenimiento ni soporte. — [Terragon OSS README](https://github.com/terragon-labs/terragon-oss)

**VibeTunnel**
- Convierte cualquier navegador en el terminal de tu Mac: app de menú + servidor Node con `node-pty` + frontend Lit; `vt <comando>` reenvía un terminal existente a la web. — [VibeTunnel README](https://github.com/amantus-ai/vibetunnel)
- Dashboard en `http://localhost:4020`; auth del sistema, por variables, por claves SSH o sin auth; túneles Tailscale/ngrok/Cloudflare/Pinggy; grabación de sesiones en formato asciinema. — [VibeTunnel README](https://github.com/amantus-ai/vibetunnel)
- **Windows no soportado** (issue #252); macOS Apple Silicon o Linux. Último push: 5 de agosto de 2026; 4.706 estrellas. Vivo pero estancado. — [VibeTunnel README](https://github.com/amantus-ai/vibetunnel); [GitHub API](https://github.com/amantus-ai/vibetunnel)
- El riesgo de exponer un shell al navegador fue señalado en la discusión pública: "has exposed the user's local shell to all the attack surface of a web browser". — [Lobsters](https://lobste.rs/s/97dkxl/vibetunnel_access_terminal_from_browser)

**cmux y Warp como "terminal con agentes"**
- cmux: terminal, no workspace; notificaciones, tabs, browser, SSH, Claude Code Teams, CLI/socket. — [cmux README](https://github.com/manaflow-ai/cmux)
- Warp: terminal + agente propio Oz + plataforma cloud; soporte universal de agentes CLI desde abril de 2026. — [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp)

### Inferences

- La capa que cada herramienta resuelve se puede leer por su unidad central: Claude Squad/Agent Deck = **sesión tmux**; Conductor/Paradev/Vibe Kanban = **workspace con rama**; Happy/VibeTunnel/Paseo = **proceso + cliente remoto**; cmux/Warp = **terminal con notificaciones**; Omnara = **plataforma de agentes** (ya no terminal).
- El mercado premió la integración vertical (worktree + terminal + diff + PR) sobre el TUI puro: Claude Squad y Agent Deck siguen vivos, pero los productos que más crecieron añadieron review/merge y móvil.
- La consolidación no es señal de madurez: Crystal murió como producto y revivió como Nimbalyst; Superset cambió de nombre a Paradev; Vibe Kanban perdió su empresa; Terragon cerró. La capa es cara de mantener porque depende de CLIs de terceros que cambian flags y formatos.
- Omnara es el caso más claro de pivote: empezó resolviendo "aprobar/responder desde el móvil" y terminó siendo una plataforma de agentes gestionados, porque la terminal remota sola no era un negocio.

### Gaps

- No encontré documentación oficial de Conductor sobre qué ocurre con los procesos al cerrar la app o reiniciar; su modelo de workspaces es claro, su persistencia no.
- Vibe Kanban: no hay documentación de persistencia de procesos tras cerrar la app; el modelo de worktrees efímeros sugiere que no está pensado para agentes de larga duración.
- Omnara: la documentación actual ya no describe el wrapper de Claude Code original; no pude verificar si conserva control remoto de terminal además de la plataforma de agentes.
- No hay cifras públicas de cuántos usuarios activos quedan en Vibe Kanban tras el cierre de Bloop.

## 3. Cómo gestionan el caos de varias sesiones: worktrees, colas, diff/review, merges, notificaciones y concurrencia

### Takeaway

El patrón dominante es **una tarea = un worktree + una rama + una terminal**, con revisión de diff y PR como salida. Lo que diferencia a las herramientas es cuánto automatizan del ciclo (setup, cleanup, merge, cola) y cuánta semántica de estado añaden encima. Casi nadie limita la concurrencia por defecto; Agent Deck es la excepción explícita con `max_concurrent` por grupo, y Aether con un tope duro de 8 sesiones.

### Cited Findings

**Aislamiento por worktree**
- Conductor: un workspace = una rama = un working tree creado con git worktrees; una rama no puede estar en dos workspaces. — [Conductor](https://www.conductor.build/docs/concepts/workspaces-and-branches)
- Paradev: "One worktree per task", con rama y terminales propias; el README advierte que los worktrees separan archivos, **no sandboxean procesos ni evitan conflictos de merge**. — [Paradev README](https://github.com/paradevai/paradev)
- Vibe Kanban: worktree por intento, efímero y limpiado automáticamente; scripts de setup antes y cleanup después de cada turno. — [Vibe Kanban, Monitoring](https://vibekanban.com/docs/core-features/monitoring-task-execution)
- Agent Deck: worktree por sesión, `worktree finish` hace merge + remove + delete, `worktree cleanup` busca huérfanos; `.worktreeinclude` copia archivos gitignored declarados (`.env`, `.mcp.json`, `secrets/`). — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Claude Squad: cada tarea tiene su workspace git aislado; commit/push desde la TUI. — [Claude Squad README](https://github.com/smtg-ai/claude-squad)
- Crystal: worktree por sesión, rebase/squash y ejecución del build desde la app. — [Nimbalyst, Crystal](https://nimbalyst.com/blog/crystal-supercharge-your-development-with-multi-session-claude-code-management/)

**Colas, concurrencia y límites**
- Agent Deck: los grupos llevan `max_concurrent` ("serial vs. bounded parallelism"); el conductor puede lanzar hijos con `--parent` y leer la flota con `session children`. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Agent Deck: `o` envía un mensaje a una sesión ocupada y lo encola; `Shift+Q` lo encola después del turno; usa la cola nativa de Claude/OpenCode cuando existe y espera el turno en otros. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Vibe Kanban: el kanban es la cola de trabajo; cada intento se lanza contra una issue y se puede relanzar. — [Vibe Kanban README](https://github.com/BloopAI/vibe-kanban)
- Aether: límite duro de 8 sesiones en ejecución (`limit`), 16 finalizadas retenidas y poda de las más antiguas; 1 MiB de scrollback por sesión. — `docs/terminal-host.md` (repo local)
- Paradev: automatizaciones por horario/evento y workspaces en hosts remotos; no documenta un límite de concurrencia. — [Paradev README](https://github.com/paradevai/paradev)

**Diff, review y merge**
- Conductor: diff viewer, checks, PR, merge y archivo del workspace. — [Conductor docs](https://www.conductor.build/docs)
- Paradev: panel Changes para revisar, comentar, commit, push y abrir PR; panel de PR con checks, hilos de review y merge. — [Paradev README](https://github.com/paradevai/paradev)
- Vibe Kanban: diff con comentarios inline que se envían al agente; PR con descripción generada por IA y merge. — [Vibe Kanban README](https://github.com/BloopAI/vibe-kanban)
- Claude Squad: pestaña de diff, `c` checkout (commit y pausa), `s` commit y push. — [Claude Squad README](https://github.com/smtg-ai/claude-squad)
- Warp: code review inline que manda comentarios a una sesión de agente en ejecución. — [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp)

**Notificaciones y estado**
- cmux: anillos azules por panel, badges en la barra lateral, panel de notificaciones, salto al último no leído, notificaciones de macOS; fuente OSC 9/99/777 o CLI/hooks. — [cmux README](https://github.com/manaflow-ai/cmux)
- Herdr: cada panel marcado `working`/`blocked`/`idle`; lista combinada de agentes entre máquinas. — [Herdr README](https://github.com/herdrdev/herdr)
- Agent Deck: `running`/`waiting`/`idle`/`error` por polling; barra de notificaciones en tmux; daemon de transiciones que avisa al padre cuando un hijo pasa a waiting/error/idle. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Warp: centro de notificaciones unificado para todos los agentes, in-app y sistema. — [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp)
- Paradev: indicadores en la barra lateral, chimes de finalización y badges del dock. — [Paradev README](https://github.com/paradevai/paradev)
- Happy: notificaciones push al móvil; el relay guarda blobs cifrados para que el teléfono se ponga al día tras perder señal. — [Happy, How It Works](https://happy.engineering/docs/how-it-works/)
- zellij 0.45: consolida OSC 9/99/777 y solo los reenvía si el terminal anfitrión soporta el protocolo, en vez de pasar las secuencias en crudo. — [Zellij 0.45.0](https://github.com/zellij-org/zellij/releases/tag/v0.45.0)
- Ghostty 1.3: notificaciones de "comando terminado" derivadas de OSC 133, configurables por duración mínima y por foco (`notify-on-command-finish`); la misma entrega mejora la implementación de OSC 133 que ya usaba para saltar entre prompts y copiar la salida del último comando. — [Ghostty 1.3.0](https://ghostty.org/docs/install/release-notes/1-3-0)

**Aprobaciones**
- Vibe Kanban: fila de approve/deny bajo la acción que lo requiere; soportado para Codex, Claude Code "coming soon" en la doc consultada. — [Vibe Kanban, Monitoring](https://vibekanban.com/docs/core-features/monitoring-task-execution)
- Agent Deck: el conductor responde lo rutinario y escala lo interesante; existe `allow_dangerous_mode` para que el conductor no se pare en cada permiso. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Claude Squad: `--autoyes` acepta automáticamente los prompts de Claude Code y Aider (experimental). — [Claude Squad README](https://github.com/smtg-ai/claude-squad)
- Warp: revisión inline y envío de comentarios al agente, no un sistema de aprobación por herramienta. — [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp)
- Aether: `write_guarded` exige `expectedOwner` (sessionId + runId) para escrituras de tarjeta; la vista xterm conserva `write` sin guardia. La atomicidad cubre solo el estado observado por el host, no la transición del proceso ni la aceptación del texto. — `docs/terminal-host.md` (repo local)

**Móvil y control remoto**
- Happy: app iOS/Android que ve y controla Claude Code/Codex; claves en los dispositivos, relay ciego. — [Happy](https://happy.engineering/); [How It Works](https://happy.engineering/docs/how-it-works/)
- cmux: app iOS en beta que se empareja con el Mac y se adjunta a los terminales. — [cmux README](https://github.com/manaflow-ai/cmux)
- Paradev: iPhone/iPad (Pro) para cloud workspaces o para un host propio con Remote Access. — [Paradev README](https://github.com/paradevai/paradev)
- Warp: "remote control" publica una sesión CLI en la nube para monitorizarla y dirigirla desde el teléfono u otro equipo. — [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp)
- Paseo: daemon local + clientes iOS/Android/web/CLI. — [getpaseo/paseo](https://github.com/getpaseo/paseo)
- zellij 0.45: el cliente web detecta navegadores móviles y cambia a una interfaz táctil (selectores de panel y pestaña, teclado en pantalla, PWA instalable), así que el multiplexor gana cliente móvil sin app nativa. — [Zellij 0.45.0](https://github.com/zellij-org/zellij/releases/tag/v0.45.0)
- VibeTunnel: navegador en cualquier dispositivo, sin app; auth + túnel. — [VibeTunnel README](https://github.com/amantus-ai/vibetunnel)
- Omnara: dashboard/CLI/API; el wrapper original permitía responder desde la plataforma o desde la CLI. — [HN](https://news.ycombinator.com/item?id=44878650)

**Creación de repositorios**
- No encontré ninguna herramienta de esta capa que documente "crear un repositorio" como acción de primera clase. Conductor y Paradev pueden **clonar** un repo de GitHub o abrir una carpeta existente; asumen que el repo ya existe. — [Conductor](https://www.conductor.build/docs/concepts/workspaces-and-branches); [Paradev README](https://github.com/paradevai/paradev)
- Aether lo tiene diseñado: crear repo remoto con `gh`, `git remote add` y primer push, siempre con confirmación explícita y frase de permiso máximo para el push inicial; el asistente nunca ve tokens y usa la sesión de `gh` existente. — `docs/aether-design-plan.md` (repo local)

### Inferences

- El worktree se convirtió en el mecanismo universal porque es barato y compatible con cualquier agente CLI; pero ninguno de estos productos resuelve el **merge semántico** entre agentes. La revisión humana sigue siendo el cuello de botella, y por eso todos invirtieron en diff/PR.
- La concurrencia sin límite es la norma; solo Agent Deck y Aether la acotan explícitamente. En la práctica, el límite lo ponen la cuota del proveedor y la RAM, no la herramienta.
- Las notificaciones maduraron de "campana del terminal" a "estado semántico + salto al que te necesita". cmux, Herdr, Warp y Agent Deck son los mejores en eso; Conductor/Paradev lo tienen más orientado a "tarea terminada" que a "agente bloqueado".
- El móvil se resolvió de dos formas: relay cifrado con app (Happy, Paseo) o navegador/túnel (VibeTunnel, Warp). La primera es más cómoda; la segunda expone más superficie.

### Gaps

- No hay comparación pública de falsos positivos/negativos en la detección de estado (`waiting` vs `idle`) entre Agent Deck, cmux, Herdr y Warp.
- No encontré datos de cuántos agentes paralelos soportan Conductor/Paradev antes de degradarse, ni límites documentados.
- No hay documentación de merges automáticos entre worktrees de agentes; todos parecen delegar en PR + revisión humana.

## 4. Qué pasa al cerrar la app o si la UI se cae: ¿sobreviven los procesos?

### Takeaway

Sobreviven si el PTY pertenece a un proceso distinto de la UI. Ese es el mismo principio de Aether, y en 2026 ya está implementado en varias herramientas: tmux/zellij/WezTerm por diseño, Herdr y Paradev con un servidor de terminales, Paseo con un daemon, VibeTunnel/Happy con un servidor/relay. Lo que casi nadie consigue es sobrevivir a un **reinicio de la máquina** con los procesos originales: eso solo lo hacen los sandboxes cloud (Terragon, Conductor cloud) o se sustituye por "resume" del agente.

### Cited Findings

| Herramienta | Cerrar UI | Crashea UI | Reinicio de máquina | Mecanismo |
|---|---|---|---|---|
| tmux | Sí | Sí | No | Servidor tmux separado; el cliente se desconecta. — [tmux wiki](https://github.com/tmux/tmux/wiki/Getting-Started) |
| zellij | Sí | Sí | No (resurrection de layout/comandos) | Servidor por sesión + attach; `session resurrection`. — [Zellij 0.44](https://zellij.dev/news/remote-sessions-windows-cli/) |
| WezTerm | Sí, con dominio Unix/SSH/TLS | Depende del dominio | No | Servidor mux separado. — [WezTerm](https://wezterm.org/multiplexing.html) |
| Herdr | Sí | Sí | No: restaura layout y reanuda agente; procesos originales mueren | `herdr-core` en segundo plano; handoff de FDs en updates. — [Herdr README](https://github.com/herdrdev/herdr) |
| Paradev | Sí (⌘Q incluido) | Sí | No | Demonio de terminal en segundo plano; "Quit Completely" sí termina. — [Paradev](https://docs.paradev.com/keep-agents-running) |
| Paseo | Sí | Sí | No | Daemon local; clientes son vistas. — [getpaseo/paseo](https://github.com/getpaseo/paseo) |
| cmux | No para procesos; restaura layout + resume de agente | Igual | No | Estado app-owned + hooks de session id; `local-tmux` opt-in para detach real. — [cmux README](https://github.com/manaflow-ai/cmux) |
| Warp | No para procesos; restaura ventanas/tabs/paneles/Blocks | Igual | No | SQLite de session restoration; el proceso del agente no se conserva. — [Warp docs](https://docs.warp.dev/terminal/sessions/session-restoration/) |
| VibeTunnel | Sí (el servidor sigue) | Sí, si el servidor sigue | No | Servidor Node + node-pty; el navegador es un cliente. — [VibeTunnel](https://github.com/amantus-ai/vibetunnel) |
| Happy | Sí (el CLI sigue) | Sí, si el CLI sigue | No | CLI local + relay cifrado; el móvil es una vista. — [Happy](https://happy.engineering/docs/how-it-works/) |
| Claude Squad / Agent Deck | Sí (tmux sigue) | Sí | No | Sesiones tmux; la TUI es un cliente. — [Claude Squad](https://github.com/smtg-ai/claude-squad); [Agent Deck](https://github.com/asheshgoplani/agent-deck) |
| Vibe Kanban | No documentado | No documentado | No | Servidor local + worktrees efímeros. — [Vibe Kanban](https://vibekanban.com/docs/core-features/monitoring-task-execution) |
| Windows Terminal | No | No | No | Restaura disposición, no procesos. — [issue #766](https://github.com/microsoft/terminal/issues/766) |
| Aether | Sí | Sí, mientras viva el host | No: una caída del host o un reinicio termina todas las sesiones | Host separado sin ventana, ConPTY, job objects, `host.json` + token; el cliente solo se desconecta. — `docs/terminal-host.md` (repo local) |

**Detalles de mecánica**
- Aether copia su propio ejecutable a `bin\agent-radar-host-<hash>.exe`, lo lanza con `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB`, sin handles heredados ni consola, y usa un mutex con nombre para una sola instancia. Cerrar Radar solo desconecta al cliente; el host sale tras 60 s sin sesiones ni clientes. — `docs/terminal-host.md` (repo local)
- Aether asigna el árbol de cada sesión a un job object con `KILL_ON_JOB_CLOSE`; `kill` termina el job. Si el job no se puede crear/asignar, `kill` solo mata el proceso superior; los procesos lanzados entre spawn y asignación podrían escapar. — `docs/terminal-host.md` (repo local)
- Herdr hace algo poco común: en una actualización del servidor, pausa los lectores del PTY, duplica los FDs master, arranca el servidor nuevo en modo import, le pasa manifest + FDs por socket Unix y el viejo sale sin matar los grupos de procesos. — [Herdr blog](https://herdr.dev/blog/live-updates-without-killing-your-terminal-processes/)
- Paradev distingue cerrar ventana / ⌘Q / actualizar (los agentes siguen) de "Quit Paradev Completely" y reiniciar (mueren). Para seguir accesible desde el móvil con la app cerrada, el CLI standalone corre el host como daemon. — [Paradev](https://docs.paradev.com/keep-agents-running)
- cmux es explícito: "no checkpoint arbitrary live process state"; los agentes se reanudan con su session id nativo, y `cmux local-tmux` existe solo para detach/reattach local y no sobrevive a logout/reboot. — [cmux README](https://github.com/manaflow-ai/cmux)
- Herdr es igual de explícito: "after a server or machine restart, herdr restores the saved layout and can resume supported agent sessions; the original processes do not survive". — [Herdr README](https://github.com/herdrdev/herdr)
- Warp guarda la restauración en SQLite y la sobrescribe en cada salida; no es un checkpoint de procesos. — [Warp docs](https://docs.warp.dev/terminal/sessions/session-restoration/)
- Happy: el CLI arranca Claude Code, observa lo que hace, lo cifra y lo manda; el servidor guarda blobs para que el móvil vea historial y se ponga al día. Si el CLI se detiene, el agente se detiene. — [Happy](https://happy.engineering/docs/how-it-works/)
- VibeTunnel: el servidor Node es independiente del navegador; `vt` crea sesión, asigna PTY y reenvía I/O. La app de menú gestiona el ciclo de vida del servidor. — [VibeTunnel](https://github.com/amantus-ai/vibetunnel)

**Windows**
- Zellij corre nativo en Windows desde la 0.44, con el mismo modelo de sesiones y plugins que Linux/macOS; la 0.45.1 es la versión actual. — [Zellij 0.44](https://zellij.dev/news/remote-sessions-windows-cli/); [Zellij 0.45.1](https://github.com/zellij-org/zellij/releases/tag/v0.45.1)
- Herdr publica instalador PowerShell y binarios Windows; su doc marca Windows como beta con "endpoint-protected" en algunos entornos. — [Herdr README](https://github.com/herdrdev/herdr)
- Paradev no tiene build de Windows; VibeTunnel tampoco lo soporta; cmux es macOS only; Conductor es macOS. — [Paradev README](https://github.com/paradevai/paradev); [VibeTunnel](https://github.com/amantus-ai/vibetunnel); [cmux](https://github.com/manaflow-ai/cmux); [Conductor](https://www.conductor.build/docs)
- Aether es, por tanto, uno de los pocos hosts de terminales para agentes **nativo en Windows con ConPTY y proceso separado**; su hueco no es "persistencia" en abstracto, sino persistencia Windows-native con protocolo propio y guardia de escritura. — inferencia a partir de `docs/terminal-host.md` y de las limitaciones de plataforma citadas

### Inferences

- "Sobrevive al cierre de la app" se está convirtiendo en tabla stakes; "sobrevive al crash de la UI" también. La diferenciación real se mueve a **sobrevivir al crash del host** y a **reanudar el agente con su contexto**, que casi nadie resuelve sin depender del session id del CLI.
- El modelo de Aether (host separado + job objects + token + allowlist) es más cuidadoso que el de la mayoría en seguridad de canal, pero comparte la debilidad fundamental: si el host muere, mueren las sesiones. Herdr y Paradev tampoco lo resuelven; solo los sandboxes cloud.
- La restauración por "resume" es más barata y suficiente para agentes conversacionales, pero pierde procesos hijos (dev servers, tests, watchers). Para agentes que ejecutan código, el detach real sigue siendo superior.
- En Windows, la ventaja de Aether es real pero estrecha: zellij y Herdr ya ofrecen persistencia nativa; lo que Aether añade es el contrato de propiedad de escritura y el control de programas permitidos.

### Gaps

- No encontré una prueba pública de "matar el host y ver qué pasa" para Herdr, Paradev o cmux; las afirmaciones son de su documentación.
- Conductor y Vibe Kanban no documentan el comportamiento al cerrar la app; no se puede afirmar que sobrevivan.
- No hay datos de cuánto tarda la reanudación de un agente (resume) frente a un reattach real, ni de cuánto contexto pierde.

## 5. Qué hacen mejor que Aether y qué hace Aether que no cubren

### Takeaway

Ganan en **producto alrededor del agente**: worktrees automatizados, diff/review/PR, navegador, móvil, sandboxes cloud y notificaciones semánticas. Aether gana en **modelo de mundo único + asistente residente + control de propiedad de la sesión**, y es de los pocos que corre nativo en Windows con un host de terminales propio. Pero varias de sus diferencias declaradas (voz, creación de repos) están diseñadas, no construidas, y la voz ya existe en Warp, Happy y Paseo como dictado, así que no es un foso por sí sola.

### Cited Findings

**Lo que hacen mejor**
- **Worktrees y ciclo de tarea:** Conductor, Paradev, Vibe Kanban, Crystal/Nimbalyst, Agent Deck y Claude Squad crean y limpian worktrees, ejecutan setup/cleanup y ofrecen diff/PR/merge. Aether no documenta worktrees ni revisión de cambios. — [Conductor](https://www.conductor.build/docs/concepts/workspaces-and-branches); [Paradev](https://github.com/paradevai/paradev); [Vibe Kanban](https://vibekanban.com/docs/core-features/monitoring-task-execution); [Agent Deck](https://github.com/asheshgoplani/agent-deck); [Claude Squad](https://github.com/smtg-ai/claude-squad)
- **Diff/review/merge:** Paradev tiene panel de cambios y de PR con checks e hilos; Vibe Kanban tiene comentarios inline que vuelven al agente; Conductor tiene diff viewer, checks y PR; Warp manda comentarios inline a la sesión. — [Paradev README](https://github.com/paradevai/paradev); [Vibe Kanban README](https://github.com/BloopAI/vibe-kanban); [Conductor docs](https://www.conductor.build/docs); [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp)
- **Navegador y preview:** cmux tiene un browser programable por socket (snapshot de accesibilidad, click, fill, JS); Paradev tiene browser con puertos por workspace y design mode; Vibe Kanban tiene preview con devtools. — [cmux README](https://github.com/manaflow-ai/cmux); [Paradev README](https://github.com/paradevai/paradev); [Vibe Kanban README](https://github.com/BloopAI/vibe-kanban)
- **Móvil y remoto:** Happy (iOS/Android, E2E), cmux iOS beta, Paradev iPhone/iPad, Paseo iOS/Android/web/CLI, Warp remote control, VibeTunnel cualquier navegador. Aether escucha solo en `127.0.0.1` y no tiene cliente remoto. — [Happy](https://happy.engineering/); [cmux](https://github.com/manaflow-ai/cmux); [Paradev](https://github.com/paradevai/paradev); [Paseo](https://github.com/getpaseo/paseo); [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp); [VibeTunnel](https://github.com/amantus-ai/vibetunnel); `docs/terminal-host.md` (repo local)
- **Notificaciones semánticas:** cmux (OSC + hooks + panel), Herdr (`working/blocked/idle`), Warp (centro unificado), Agent Deck (waiting/idle/error + barra tmux). Aether vincula agentes por marcadores de inicio/fin, pero no expone `waiting/blocked`. — [cmux](https://github.com/manaflow-ai/cmux); [Herdr](https://github.com/herdrdev/herdr); [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp); [Agent Deck](https://github.com/asheshgoplani/agent-deck); `docs/terminal-host.md` (repo local)
- **Sandboxes y cloud:** Terragon (contenedor por tarea, rama, PR), Conductor cloud, Paradev cloud workspaces, Agent Deck Docker sandbox. Aether ejecuta en el host con los permisos del usuario. — [Terragon](https://github.com/terragon-labs/terragon-oss); [Conductor](https://www.conductor.build/); [Paradev](https://github.com/paradevai/paradev); [Agent Deck](https://github.com/asheshgoplani/agent-deck)
- **Aprobaciones desde el móvil:** Vibe Kanban approve/deny, Happy control remoto, Omnara (original) respuesta desde plataforma o CLI, Agent Deck conductor que escala. Aether no tiene approvals; tiene guardia de escritura. — [Vibe Kanban](https://vibekanban.com/docs/core-features/monitoring-task-execution); [Happy](https://happy.engineering/docs/how-it-works/); [HN Omnara](https://news.ycombinator.com/item?id=44878650); [Agent Deck](https://github.com/asheshgoplani/agent-deck); `docs/terminal-host.md` (repo local)
- **Voz:** Warp ofrece voice input en el editor rico; Happy tiene "voice coding"; Paseo tiene entrada de voz. — [Warp](https://www.warp.dev/blog/universal-agent-support-level-up-coding-agent-warp); [Happy features](https://happy.engineering/docs/features/); [Nimbalyst, comparativa](https://nimbalyst.com/blog/open-source-agent-workspace-alternatives-2026/)
- **Voz en Aether:** está diseñada como adaptador del mismo hilo de texto, con pulsar-para-hablar y salida por voces del sistema, pero explícitamente **aplazada** y sujeta a un experimento de disponibilidad en WebView2. — `docs/aether-design-plan.md` (repo local)

**Lo que Aether tiene y ellas no**
- **Modelo del mundo unificado:** Aether une sesiones, agentes, repos, actividad y asistente en un mismo estado; las herramientas de esta nota son terminales/workspaces o planos de control, no un modelo del mundo. — `docs/ARCHITECTURE.md` y `docs/terminal-host.md` (repo local); contraste con [cmux](https://github.com/manaflow-ai/cmux) ("a primitive, not a solution") y [Paradev](https://github.com/paradevai/paradev) (workspace de agentes)
- **Asistente residente con acceso al terminal:** `Assistant::set_terminal_tail` devuelve las últimas 200 líneas de la sesión alojada cuyo `linkedSessionId` coincide, elige primero una viva y nunca inicia un host. Ninguna herramienta de la competencia documenta un asistente residente que lea el tail de las sesiones; lo más cercano es el "conductor" de Agent Deck, que es otro agente en una sesión. — `docs/terminal-host.md` (repo local); [Agent Deck](https://github.com/asheshgoplani/agent-deck)
- **Creación de repos:** Aether la diseña con `gh`, `git remote add` y primer push, con confirmación explícita y frase de permiso máximo; el asistente nunca ve tokens. Las demás asumen repo existente o solo clonan. — `docs/aether-design-plan.md` (repo local); [Conductor](https://www.conductor.build/docs/concepts/workspaces-and-branches); [Paradev](https://github.com/paradevai/paradev)
- **Guardia de propiedad de escritura:** `write_guarded` exige `expectedOwner` (sessionId + runId) y el host valida bajo el bloqueo que actualiza las ejecuciones; un host viejo rechaza la petición en vez de ignorar la guardia. Lo más cercano que encontré es la "surface read-only" de Ghostty 1.3, que deja de enviar input al PTY y avisa antes de cerrar, pero es un bloqueo manual por superficie, no un token de propiedad validado por el host; el resto confía en el foco de la UI o en que el humano mire la sesión correcta. — `docs/terminal-host.md` (repo local); [Ghostty 1.3.0](https://ghostty.org/docs/install/release-notes/1-3-0)
- **Allowlist de programas y validación de argv:** la UI manda un id de programa, nunca ruta ni argumentos; el host resuelve en su PATH, valida `cwd` (absoluto, local, sin UNC) y valida `resume` contra `[A-Za-z0-9._-]` para que `cmd.exe /c` no vea metacaracteres. Las terminales de la competencia aceptan shell y comandos arbitrarios por diseño. — `docs/terminal-host.md` (repo local); [cmux CLI](https://github.com/manaflow-ai/cmux); [VibeTunnel](https://github.com/amantus-ai/vibetunnel)
- **Windows nativo con ConPTY:** Aether usa ConPTY y job objects en Windows; de las alternativas, zellij 0.45 y Herdr son las únicas con soporte nativo y persistencia, y Paradev/VibeTunnel/cmux/Conductor no tienen build de Windows. — `docs/terminal-host.md` (repo local); [Zellij 0.44](https://zellij.dev/news/remote-sessions-windows-cli/); [Herdr](https://github.com/herdrdev/herdr); [Paradev](https://github.com/paradevai/paradev); [VibeTunnel](https://github.com/amantus-ai/vibetunnel)

### Inferences

- El foso de Aether no es "terminal persistente": Herdr, Paradev y tmux ya lo dan. Es la combinación de **host propio + modelo de mundo + asistente que puede leer y actuar sobre las sesiones + guardia de propiedad**. Es un foso de producto, no de mecanismo.
- La creación de repos y la voz son diffs reales solo si se construyen. Hoy la voz es un dictado en Warp/Happy/Paseo; la voz de Aether, al ser una vía más del mismo hilo con confirmación escrita para lo peligroso, podría ser mejor en seguridad, pero no está disponible.
- Aether debería considerar worktrees y diff/review como tabla stakes, no como features opcionales: sin eso, el usuario que trabaja en paralelo vuelve a Conductor/Paradev para revisar y mergear.
- El límite de 8 sesiones es una decisión de producto defendible (coste, atención, RAM), pero está por debajo de lo que prometen Paradev ("100+ agentes") y Orca; conviene justificarlo o hacerlo configurable.

### Gaps

- No hay benchmarks públicos de calidad de las notificaciones/estado de agentes; las afirmaciones son de cada vendor.
- No pude verificar si Conductor cloud mantiene procesos vivos o solo workspaces; su doc de introducción habla de ejecución local.
- No hay datos de adopción real de la voz en Warp/Happy/Paseo, solo que existe.
- "Modelo del mundo unificado" y "asistente residente" son afirmaciones de arquitectura de Aether; no hay una evaluación independiente de su utilidad.

## 6. Riesgos y lecciones: aislamiento, credenciales, escrituras concurrentes, aprobaciones y terminales huérfanas

### Takeaway

La lección transversal es que **worktree no es sandbox**. Aísla archivos y ramas, no procesos, credenciales ni acceso al resto del sistema. Las herramientas que mejor lo manejan lo dicen explícitamente (Conductor, Paradev), las que no, lo insinúan con "sandbox" o "aislamiento". Los riesgos reales son: secretos copiados al worktree, agentes que salen del directorio, aprobaciones automáticas, terminales que sobreviven para siempre y hosts remotos expuestos.

### Cited Findings

**Aislamiento**
- Conductor: "Workspace isolation is development isolation, not a security boundary. Agents and commands still run on your Mac with your user permissions." — [Conductor](https://www.conductor.build/docs/concepts/workspaces-and-branches)
- Paradev: "Worktrees separate working files; they do not sandbox processes or prevent merge conflicts." — [Paradev README](https://github.com/paradevai/paradev)
- Agent Deck: el sandbox Docker bind-mountea el proyecto read-write; el resto del sistema queda protegido, pero el código sí es escribible por el agente. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Terragon: cada tarea corre en un contenedor aislado con su propia copia del repo; es el modelo más fuerte de aislamiento de esta lista, pero el producto cerró. — [Terragon](https://github.com/terragon-labs/terragon-oss)
- Aether: el árbol de procesos corre en un job object con `KILL_ON_JOB_CLOSE`; eso contiene procesos, no accesos de red ni credenciales. — `docs/terminal-host.md` (repo local)

**Credenciales y secretos**
- Agent Deck copia archivos gitignored declarados en `.worktreeinclude` (`.env`, `.env.local`, `.mcp.json`, `secrets/`), solo si están gitignored y pattern-matched; los archivos existentes no se sobrescriben. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Agent Deck comparte la auth de las tools del host en los contenedores, salvo el login de Claude en macOS (Keychain), porque copiarlo bifurcaría la cadena de refresh OAuth y desloguearía el host. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- Agent Deck guarda los tokens de bots de Telegram/Slack en `<state-dir>/.env` con chmod 600 y nunca en git; avisa de plugins globalmente habilitados que filtran pollers a todas las sesiones. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)
- cmux elimina claves sensibles (tokens, passwords, secretos, API keys) antes de guardar un binding de resume; un snapshot importado desde otra instalación se trata como no confiable y no ejecuta nada automáticamente. — [cmux README](https://github.com/manaflow-ai/cmux)
- Happy cifra todo con claves que no salen de los dispositivos; el relay solo ve blobs. — [Happy](https://happy.engineering/docs/how-it-works/)
- VibeTunnel advierte que cualquier proceso local puede acceder al API si se usa local bypass sin token; en producción exige auth. — [VibeTunnel README](https://github.com/amantus-ai/vibetunnel)
- Aether escribe un token aleatorio de 32 bytes en `host.json` dentro del perfil del usuario y exige `hello` como primer frame; escucha solo en loopback. Eso protege el canal de red, no de otros procesos del mismo usuario que puedan leer `host.json`. — `docs/terminal-host.md` (repo local); inferencia de modelo de amenaza

**Agentes escribiendo en el mismo repo**
- Los worktrees evitan que dos agentes editen el mismo working tree, pero no impiden que un agente haga `cd` al checkout principal o escriba fuera del worktree; ninguna de las herramientas documenta una política de sistema de archivos por agente. — inferencia a partir de [Conductor](https://www.conductor.build/docs/concepts/workspaces-and-branches) y [Paradev](https://github.com/paradevai/paradev)
- Vibe Kanban usa worktrees efímeros y limpieza automática, lo que reduce la acumulación pero también significa que el estado no sobrevive al intento. — [Vibe Kanban](https://vibekanban.com/docs/core-features/monitoring-task-execution)
- Aether valida que `cwd` sea absoluto, local y existente, y rechaza UNC, `\\?\`, `\\.\`, `\??\` y unidades de red; no valida que el agente no escriba fuera después. — `docs/terminal-host.md` (repo local)

**Aprobaciones**
- Claude Squad `--autoyes` acepta prompts automáticamente; Agent Deck tiene `allow_dangerous_mode`; son atajos deliberados que eliminan la revisión humana. — [Claude Squad](https://github.com/smtg-ai/claude-squad); [Agent Deck](https://github.com/asheshgoplani/agent-deck)
- Vibe Kanban solo tiene approve/deny para Codex en la doc consultada; para Claude Code la aprobación sigue en la terminal. — [Vibe Kanban](https://vibekanban.com/docs/core-features/monitoring-task-execution)
- Aether: la guardia cubre escrituras de tarjeta, no la vista xterm, y la atomicidad es solo sobre el estado observado por el host, no sobre la transición del proceso ni la aceptación del texto. — `docs/terminal-host.md` (repo local)
- El asistente de Aether puede leer el tail de una sesión y escribir en ella; si el vínculo por marcadores falla (alias, ruta directa al ejecutable), la sesión no se vincula y la guardia no aplica. — `docs/terminal-host.md` (repo local)

**Terminales huérfanas y recursos**
- tmux mantiene el servidor vivo mientras haya programas; si no, sale. Un agente que queda en segundo plano mantiene el servidor y el consumo. — [tmux wiki](https://github.com/tmux/tmux/wiki/Getting-Started)
- Aether sale tras 60 s sin sesiones ni clientes; las sesiones vivas nunca se podan, y se conservan 16 finalizadas. Una caída del host o un reinicio termina todas las sesiones. — `docs/terminal-host.md` (repo local)
- Paradev: "Quit Paradev Completely" termina todas las terminales; en un host CLI, `superset stop` deja las terminales corriendo y `superset stop --terminals` las termina. — [Paradev](https://docs.paradev.com/keep-agents-running)
- cmux: `local-tmux` no sobrevive a logout/reboot; para eso recomienda `ssh-tmux`, `mosh-tmux` o una VM persistente. — [cmux README](https://github.com/manaflow-ai/cmux)
- Agent Deck tiene `worktree cleanup` para worktrees huérfanos y `archive` que para el tmux sin borrar conversación/metadata. — [Agent Deck README](https://github.com/asheshgoplani/agent-deck)

**Exposición remota**
- VibeTunnel permite Tailscale Funnel público y `--no-auth`; su propia doc marca el local bypass sin token como "development only". — [VibeTunnel README](https://github.com/amantus-ai/vibetunnel)
- La discusión pública señala que dar acceso al shell por navegador expone el shell local a la superficie de ataque de un navegador. — [Lobsters](https://lobste.rs/s/97dkxl/vibetunnel_access_terminal_from_browser)
- Happy evita ese problema con cifrado extremo a extremo y relay ciego, pero sigue dependiendo de que el CLI local esté corriendo. — [Happy](https://happy.engineering/docs/how-it-works/)

**Lecciones de diseño para Aether**
- El modelo de "host separado + token + allowlist + job object" es más estricto que el de la mayoría; mantenerlo es una ventaja, pero el token en `host.json` no protege de procesos locales del mismo usuario. — `docs/terminal-host.md` (repo local)
- La guardia `expectedOwner` es una buena primitiva, pero debe cubrir también la vista xterm o documentar claramente por qué no; hoy la vista mantiene `write` sin guardia. — `docs/terminal-host.md` (repo local)
- Copiar el ejecutable del host a `bin\agent-radar-host-<hash>.exe` evita que una actualización falle por un host en ejecución; es una lección que Paradev/Herdr también aplican con handoff de FDs o daemon separado. — `docs/terminal-host.md` (repo local); [Herdr blog](https://herdr.dev/blog/live-updates-without-killing-your-terminal-processes/)
- Aether no debe llamar "sandbox" a los worktrees si los añade; Conductor y Paradev son explícitos en que no lo son. — [Conductor](https://www.conductor.build/docs/concepts/workspaces-and-branches); [Paradev](https://github.com/paradevai/paradev)

### Inferences

- El riesgo más subestimado es el **secret sprawl**: copiar `.env` a worktrees para que el agente funcione es cómodo, pero multiplica los lugares donde un agente puede leer y commitear credenciales. La solución de Agent Deck (solo archivos declarados, no sobrescribir) reduce el daño, no lo elimina.
- La aprobación remota es un arma de doble filo: mejora la latencia de decisión, pero convierte el móvil en un punto de confianza. Happy lo mitiga con E2E; las herramientas que exponen un shell por navegador (VibeTunnel) no.
- Los agentes que sobreviven al cierre de la UI son deseables, pero crean un problema de inventario: sin un "quit completely" claro (Paradev) o un idle exit (Aether), el usuario acumula procesos y coste. Aether ya tiene idle exit; debe ser visible.
- La guardia de escritura de Aether es conceptualmente superior al "focus" de las GUIs, pero solo protege lo que pasa por el host. Un agente puede escribir directamente en el PTY o en el sistema; la guardia no es un sandbox.

### Gaps

- No encontré auditorías de seguridad específicas de estas herramientas; las afirmaciones de aislamiento son de sus docs.
- No hay datos públicos sobre incidentes de credenciales filtradas por worktrees de agentes.
- No pude verificar si Herdr en Windows usa ConPTY o una capa propia, ni si su "endpoint-protected Windows" cambia el modelo de persistencia.
- No hay comparación de coste de tokens/API por sesión entre estas herramientas; solo Agent Deck documenta un dashboard de coste.
