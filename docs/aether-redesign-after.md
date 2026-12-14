# Aether · after

Terminal-cell snapshots extracted from the ignored Rust preview test (TestBackend fixtures, not a real account). Colors are stripped; counts, model names and percentages below are simulated inputs only. Includes both speakers, collapsed and expanded activity, Riel and narrow fallbacks.

## 140×70 · conversación

~~~~text
 ✦ AETHER │ 6 sesiones · 3 trabajando   2 avisos  │ cuota baja: Claude 22% · Codex 3%                                  ● en línea  v1.0.605
╭ Radar ─────────────────────────────────────────────────╮╭ ✦ AETHER ──────────────────────────────────────────────────────────────────────╮
│   agent-radar                                          ││·  ·✦·                          ·          ·           ▄     ▄▄▄▄▄▄    ▄▀▄      │
│ ❯ ⚙ ❀ gentle-shell ✎  claude-opu…      ejecutando  <1m ││    ·                         ·          ·            ▀▀▀ ▄▀▀▀▀▀▀▀▀▀▀▄  ▀       │
│     ├ scout                            ejecutando      ││    ·    ·                              ·                ▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀    │
│     └ review-risk                       en reposo      ││   ·✦·                ⋆             ✦    ·            ▄▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀  ▄▀▀    │
│                                                        ││    ·                           ·     ·             ▄▀▀  ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀      │
│   hackamine2026                                        ││  ·                                  ·✦·            ▀▄▄▄▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀         │
╰ 4 proyectos · 6 sesiones ─────────────────────── ↓ más ╯│       ·                      ⋆       ·        ·          ▀▀▀▀▀▀▀▀▀▀▀▀  ▄▀▄     │
╭ Cuotas ────────────────────────────────────────────────╮│                                                         ▀   ▀▀▀▀▀▀      ▀      │
│✻ Claude  Max 20x  5h ███▌   58% ↻ 15:51  Sem █▍     22%││   ·        ·                                                                   │
│⬡ Codex  Plus  5h ▎        3% ↻ 14:28  Sem ███████  88% ││                                        ✦     ·                                 │
│◈ DeepSeek Saldo $8.42                                  ││   ·                                                                            │
╰────────────────────────────────────────────────────────╯│                 ⋆    ·              ⋆                                          │
╭ Detalle ───────────────────────────────────────────────╮│    ·                ·✦·                       ·                                │
│  ▄▀▀▀▀▀▀▄    ❀ gentle-shell · claude-opus-5-5          ││   ·✦·   ·   ·        ·  ·                              ·                  ·    │
│ ▀▀▀▀▀▀▀▀▀▀   ejecutando herramienta · hace <1 min      ││    ·                          ·               ·                             ·  │
│  ▀▀▀▀▀▀▀▀    agent-radar · 3 subagentes                ││                       ·   ·   ⋆                         ✦    ·          ·      │
│ ▀▀▄▄▀▀▄▀▀     0  ficha de la sesión                    ││                                                                 ·             ·│
│                                                        ││                                                   ⋆      ·           ·         │
│ 1  Subagentes ───────────    2  Actividad ─────────────││     ·               ·                                                          │
│2 corriendo · 1 terminado    Edit quota.rs         ahora││      ·             ·✦·                             ·                  ✦      · │
│scout                        cargo test --lib tui::     ││                    ⋆·                                                ·         │
│review-risk                  cargo build                ││          ⋆                  ✦           ·                                  ·   │
│general-purpose    terminó                              ││                  ·        ·    ·                ·             ·   ·            │
│                                                        ││        ·        ·✦·         ·                        ·                ·       ✦│
│                                                        ││                  ·                                                 ✦          ·│
│                                                        ││                        ·                                                       │
│                                                        ││                                                                              ⋆ │
│                                                        ││           ·                             ⋆             ·                        │
│                                                        ││                 ·                 ·  ·              ·         ✦                │
│                                                        ││            ✦   ·✦·                                 ·✦·          ·     ·        │
│                                                        ││                 ·          ✦                        ·                          │
│                                                        ││         ·                                                        ·             │
│                                                        ││   ⋆                       ·                 ⋆                      ·           │
│                                                        ││                                                                             TÚ │
│                                                        ││                              ╭───────────────────────────────────────────────╮ │
│                                                        ││                             ❯ ¿qué está haciendo el subagente de agent-radar?  │
│                                                        ││                              ╰───────────────────────────────────────────────╯ │
│                                                        ││                                                                                │
│                                                        ││ ✧ Estado del subagente                                                         │
│                                                        ││   Está ejecutando los tests del TUI. El último comando fue cargo test          │
│                                                        ││   --lib tui:::                                                                 │
│                                                        ││                                                                                │
│                                                        ││   ▎ rust                                            /copy código  ·  5 líneas  │
│ 3  Archivos ─────────────    4  Mensaje ─── hace <1 min││   ▎ // el resultado del último run                                             │
│3 modificados                Baterías de cuota          ││   ▎ fn main() {                                                                │
│quota.rs          +120 −80   Rediseñé las baterías con  ││   ▎     let passed = 388;                                                      │
│chat.rs              +9 −2   sub-bloques de un          ││   ▎     println!("{passed} passed");                                           │
│theme.rs           +40 −12   octavo y un degradado por  ││   ▎ }                                                                          │
│                             nivel.                     ││                                                                                │
│                                                        ││ ▸ Qué hizo                                                                     │
│                             • quota.rs: el dibujo de   ││ ▸ Pendiente                                                                    │
│                               la batería               ││                                                                                │
│                             • theme.rs: la paleta del  ││                                                                             TÚ │
│                               degradado                ││                                                          ╭───────────────────╮ │
│                                                        ││                                                         ❯ borra la rama vieja  │
│                             ▎ rust             1 línea ││                                                          ╰───────────────────╯ │
│                             ▎ let nivel = restante * 8 ││                                                                                │
│                             ↳  / 100;                  ││ ▸ 2 pasos · archivos y más · 1 falló  ·  Ctrl+O                                │
│                                                        ││                                                                                │
│                             ▎ Los tests del panel      ││ ▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞ │
│                             ▎ siguen en verde.         ││ ▌ ○ Borrar la rama feat/old                                                    │
│                                                        ││ ▌                                                                              │
│                                                        ││ ▌ git branch -D feat/old                                                       │
│                                                        ││ ▌ peligro: no se puede deshacer                                                │
│                                                        ││ ▌ la pregunta venció: no se hizo nada; pídelo otra vez si aún lo quieres       │
│                                                        ││                                                                                │
│                                                        │╰────────────────────────────────────────────────────────────────────────────────╯
╰────────────────────────────────────────────────────────╯ INPUT  ❯ y ahora el modal                   Enter  envía   Esc  radar   F1  ayuda
~~~~

## 140×44 · actividad del turno plegada

~~~~text
 ✦ AETHER │ 6 sesiones · 3 trabajando   2 avisos  │ cuota baja: Claude 22% · Codex 3%                                  ● en línea  v1.0.605
╭ Radar ─────────────────────────────────────────────────╮╭ ✦ AETHER ──────────────────────────────────────────────────────────────────────╮
│   agent-radar                                          ││·  ·✦·                          ·          ·           ▄     ▄▄▄▄▄▄    ▄▀▄      │
│ ❯ ⚙ ❀ gentle-shell ✎  claude-opu…      ejecutando  <1m ││    ·                         ·          ·            ▀▀▀ ▄▀▀▀▀▀▀▀▀▀▀▄  ▀       │
│     ├ scout                            ejecutando      ││    ·    ·                              ·                ▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀    │
│     └ review-risk                       en reposo      ││   ·✦·                ⋆             ✦    ·            ▄▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀  ▄▀▀    │
│                                                        ││    ·                           ·     ·             ▄▀▀  ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀      │
│   hackamine2026                                        ││  ·                                  ·✦·            ▀▄▄▄▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀         │
╰ 4 proyectos · 6 sesiones ─────────────────────── ↓ más ╯│       ·                      ⋆       ·        ·          ▀▀▀▀▀▀▀▀▀▀▀▀  ▄▀▄     │
╭ Cuotas ────────────────────────────────────────────────╮│                                                         ▀   ▀▀▀▀▀▀      ▀      │
│✻ Claude  Max 20x  5h ███▌   58% ↻ 15:51  Sem █▍     22%││   ·        ·                                                                   │
│⬡ Codex  Plus  5h ▎        3% ↻ 14:28  Sem ███████  88% ││                                        ✦     ·                                 │
│◈ DeepSeek Saldo $8.42                                  ││   ·                                                                            │
╰────────────────────────────────────────────────────────╯│                 ⋆    ·              ⋆                                          │
╭ Detalle ───────────────────────────────────────────────╮│    ·                ·✦·                       ·                                │
│  ▄▀▀▀▀▀▀▄    ❀ gentle-shell · claude-opus-5-5          ││   ·✦·   ·   ·        ·  ·                              ·                  ·    │
│ ▀▀▀▀▀▀▀▀▀▀   ejecutando herramienta · hace <1 min      ││    ·                          ·               ·                             ·  │
│  ▀▀▀▀▀▀▀▀    agent-radar · 3 subagentes                ││                       ·   ·   ⋆                         ✦    ·          ·      │
│ ▀▀▄▄▀▀▄▀▀     0  ficha de la sesión                    ││                                                                 ·             ·│
│                                                        ││                                                   ⋆      ·           ·         │
│ 1  Subagentes ───────────    2  Actividad ─────────────││     ·               ·                                                          │
│2 corriendo · 1 terminado    Edit quota.rs         ahora││      ·             ·✦·                             ·                  ✦      · │
│scout                        cargo test --lib tui::     ││                    ⋆·                                                ·         │
│review-risk                  cargo build                ││          ⋆                  ✦           ·                                  ·   │
│general-purpose    terminó                              ││                  ·        ·    ·                ·             ·   ·            │
│                                                        ││        ·        ·✦·         ·                        ·                ·       ✦│
│                                                        ││                  ·                                                 ✦          ·│
│                                                        ││                        ·                                                       │
│                                                        ││                                                                              ⋆ │
│                                                        ││                                                                             TÚ │
│                                                        ││                                                 ╭────────────────────────────╮ │
│                                                        ││                                                ❯ ¿cómo va la misión del chat?  │
│ 3  Archivos ─────────────    4  Mensaje ─── hace <1 min││                                                 ╰────────────────────────────╯ │
│3 modificados                  la batería               ││                                                                                │
│quota.rs          +120 −80   • theme.rs: la paleta del  ││ ▸ 13 pasos · agentes, sesiones, MCP y más · 2,4 s · 1 falló  ·  Ctrl+O         │
│chat.rs              +9 −2     degradado                ││                                                                                │
│theme.rs           +40 −12                              ││ ✧ La misión mejorar-chat sigue en curso. El agente ya rediseñó el árbol de     │
│                             ▎ rust             1 línea ││   herramientas y ahora corre la verificación.                                  │
│                             ▎ let nivel = restante * 8 ││                                                                                │
│                             ↳  / 100;                  ││   • Rama aether/mejorar-chat: 3 commits, sin conflictos                        │
│                                                        ││   • Falta la verificación completa, unos 5 min                                 │
│                             ▎ Los tests del panel      ││                                                                                │
│                             ▎ siguen en verde.         │╰────────────────────────────────────────────────────────────────────────────────╯
╰────────────────────────────────────────────────────────╯ INPUT  ❯ y ahora el modal                   Enter  envía   Esc  radar   F1  ayuda
~~~~

## 140×44 · actividad del turno abierta (Ctrl+O)

~~~~text
 ✦ AETHER │ 6 sesiones · 3 trabajando   2 avisos  │ cuota baja: Claude 22% · Codex 3%                                  ● en línea  v1.0.605
╭ Radar ─────────────────────────────────────────────────╮╭ ✦ AETHER ──────────────────────────────────────────────────────────────────────╮
│   agent-radar                                          ││·  ·✦·                          ·          ·           ▄     ▄▄▄▄▄▄    ▄▀▄      │
│ ❯ ⚙ ❀ gentle-shell ✎  claude-opu…      ejecutando  <1m ││    ·                         ·          ·            ▀▀▀ ▄▀▀▀▀▀▀▀▀▀▀▄  ▀       │
│     ├ scout                            ejecutando      ││    ·    ·                              ·                ▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀    │
│     └ review-risk                       en reposo      ││   ·✦·                ⋆             ✦    ·            ▄▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀  ▄▀▀    │
│                                                        ││    ·                           ·     ·             ▄▀▀  ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀      │
│   hackamine2026                                        ││  ·                                  ·✦·            ▀▄▄▄▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀         │
╰ 4 proyectos · 6 sesiones ─────────────────────── ↓ más ╯│       ·                      ⋆       ·        ·          ▀▀▀▀▀▀▀▀▀▀▀▀  ▄▀▄     │
╭ Cuotas ────────────────────────────────────────────────╮│                                                         ▀   ▀▀▀▀▀▀      ▀      │
│✻ Claude  Max 20x  5h ███▌   58% ↻ 15:51  Sem █▍     22%││   ·        ·                                                                   │
│⬡ Codex  Plus  5h ▎        3% ↻ 14:28  Sem ███████  88% ││                                        ✦     ·                                 │
│◈ DeepSeek Saldo $8.42                                  ││   ·                                                                            │
╰────────────────────────────────────────────────────────╯│                 ⋆    ·              ⋆                                          │
╭ Detalle ───────────────────────────────────────────────╮│    ·                ·✦·                       ·                                │
│  ▄▀▀▀▀▀▀▄    ❀ gentle-shell · claude-opus-5-5          ││   ·✦·   ·   ·        ·  ·                              ·                  ·    │
│ ▀▀▀▀▀▀▀▀▀▀   ejecutando herramienta · hace <1 min      ││                                                                             TÚ │
│  ▀▀▀▀▀▀▀▀    agent-radar · 3 subagentes                ││                                                 ╭────────────────────────────╮ │
│ ▀▀▄▄▀▀▄▀▀     0  ficha de la sesión                    ││                                                ❯ ¿cómo va la misión del chat?  │
│                                                        ││                                                 ╰────────────────────────────╯ │
│ 1  Subagentes ───────────    2  Actividad ─────────────││                                                                                │
│2 corriendo · 1 terminado    Edit quota.rs         ahora││ ▾ 13 pasos · 1 falló · 2,4 s  ·  Ctrl+O                                        │
│scout                        cargo test --lib tui::     ││   ├ ✓  agent_tree                                                        12 ms │
│review-risk                  cargo build                ││   ├ ✓  session_read ×4   s4                                              48 ms │
│general-purpose    terminó                              ││   │   s1 (9 ms) · s2 (14 ms) · s3 (11 ms) · s4 (14 ms)                         │
│                                                        ││   ├ ✓  mcp_list                                                           0 ms │
│                                                        ││   ├ ✓  git_status        C:/work/aether                                  2,3 s │
│                                                        ││   ├ ✓  git ×2            diff --stat main                                41 ms │
│                                                        ││   │   log --oneline -5 (22 ms) · diff --stat main (19 ms)                      │
│                                                        ││   ├ ✓  mission_status    mejorar-chat                                     9 ms │
│                                                        ││   ├ ✓  verification_status                                                4 ms │
│                                                        ││   ├ ✓  terminal_agents                                                    3 ms │
│ 3  Archivos ─────────────    4  Mensaje ─── hace <1 min││   ╰ ✕  read_file         docs/plan.md                             falló · 1 ms │
│3 modificados                  la batería               ││                                                                                │
│quota.rs          +120 −80   • theme.rs: la paleta del  ││ ✧ Respuesta                                                                    │
│chat.rs              +9 −2     degradado                ││                                                                                │
│theme.rs           +40 −12                              ││   La misión mejorar-chat sigue en curso. El agente ya rediseñó el árbol de     │
│                             ▎ rust             1 línea ││   herramientas y ahora corre la verificación.                                  │
│                             ▎ let nivel = restante * 8 ││                                                                                │
│                             ↳  / 100;                  ││   • Rama aether/mejorar-chat: 3 commits, sin conflictos                        │
│                                                        ││   • Falta la verificación completa, unos 5 min                                 │
│                             ▎ Los tests del panel      ││                                                                                │
│                             ▎ siguen en verde.         │╰────────────────────────────────────────────────────────────────────────────────╯
╰────────────────────────────────────────────────────────╯ INPUT  ❯ y ahora el modal                   Enter  envía   Esc  radar   F1  ayuda
~~~~

## 140×44 · Riel · navegación (/interfaz riel)

~~~~text
  AGENTES · 6
  ▀▀▀ ▀▀▀ ▀▀▀ ▀ ▀ ▀▀▀ ▀▀▄   ✦ Aether                                                                                    ▄▄▄▄▄▄▄▄
  ▀▀▀ ▀▀   ▀  ▀▀▀ ▀▀  ▀▀▄ ✦───────────────────────────────────────────────────────────────────────────────────✦      ▄▀▀        ▀▀○▄
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀ │                                                                                   │   ▄▄▀               ▀▄
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀ │                                                                                   │  ▀●▀   ▄▄▀▀▀▀▀▀▄▄     ▀▄
 ▾ hackamine2026 ───────  │                                                                               TÚ  │  ▀    ▀▀▀▀▀▀▀▀▀▀▀▀▄▄▄▄▄▀▄
 ❯ ◆ ⬡ codex              │                                ╭───────────────────────────────────────────────╮  │ ▀   ▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀▀
     · tarea no observa…  │                               ❯ ¿qué está haciendo el subagente de agent-radar?   │ ▀▄▀▀▀▀▀▀ ✦ Aether ▀▄▄▀▀ ▀
     ◆ espera permiso 3m  │                                ╰───────────────────────────────────────────────╯  │▀●▀   ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀
   ● ✻ claude opus-5… ••  │                                                                                   │ ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀▀
     · tarea no observa…  │  ✧ Estado del subagente                                                           │   ▀▄   ▀▀▀▀▀▀▀▀▀▀   ▀▀◆▀▀
     ● ejecutando · Bash  │    Está ejecutando los tests del TUI. El último comando fue cargo test            │     ▀▄×▄           ▄▀ ▀
                          │    --lib tui:::                                                                   │       ▀▀▀▄▄▄▄▄●▄▄▀▀
 ▾ voybus ──────────────  │                                                                                   │               ▀
   × ✦ agy                │    ▎ rust                                             /copy código  ·  5 líneas   │
     · tarea no observa…  │    ▎ // el resultado del último run                                               │           ÓRBITA
     × con error · 4m     │    ▎ fn main() {                                                                  │
   ○ ◈ deepseek           │    ▎     let passed = 388;                                                        │ PROYECTO
     · tarea no observa…  │    ▎     println!("{passed} passed");                                             │ hackamine2026
     ○ en reposo · 50m    │    ▎ }                                                                            │ rama/cambios: sin datos
                          │                                                                                   │ ACTIVIDAD
 ▾ agent-radar ─────────  │  ▸ Qué hizo                                                                       │ 3/6 activas · 2 atención
   ● ❀ gentle-shell ••    │  ▸ Pendiente                                                                      │ ● activa ◆ atención × erro
     · tarea no observa…  │                                                                                   │ CUOTAS
     ● ejecutando · Edit  │                                                                               TÚ  │   ✻ Claude
                          │                                                            ╭───────────────────╮  │   5h ━━━━─── 58% ↻ 15:51
 ▾ notes ───────────────  │                                                           ❯ borra la rama vieja   │   Sem━ 22% ↻ 30/04 01:06
   ● ϟ opencode           │                                                            ╰───────────────────╯  │
     · tarea no observa…  │                                                                                   │   ⬡ Codex
     ● trabajando · 6m    │  ▸ 2 pasos · archivos y más · 1 falló  ·  Ctrl+O                                  │   5h ━──────  3% ↻ 14:28
                          │                                                                                   │   Sem━ 88% ↻ 28/04 15:46
 ──────────────────────── │  ▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞  │
                          │  ▌ ○ Borrar la rama feat/old                                                      │   ✦ Antigravity
    ▄▀▄▄▀▄                │  ▌                                                                                │              sin lectura
  ▀▀▀▀▀▀▀▀▀▀              │  ▌ git branch -D feat/old                                                         │
  ▀▀▀▀▀▀▀▀▀▀              │  ▌ peligro: no se puede deshacer                                                  │   ◈ DeepSeek       $8.42
   ▀▀▀▀▀▀▀▀               │  ▌ la pregunta venció: no se hizo nada; pídelo otra vez si aún lo quieres         │
                          │                                                                                   │
 ⬡ codex                  │                                                                                   │
 hackamine2026            │ ╭───────────────────────────────────────────────────────────────────────────────╮ │
 esperando permiso · 3 mi ╎ │  NORMAL                                                                       │ ╎
                          ┊ ╰─ + Adjuntar  Ejecución  Modelo ▾  Contexto ──────────────────────── Enviar ↵ ─╯ ┊
                          ·   i escribir    Enter terminal    o detalle    n nueva    d quitar    f filtrar   ·
~~~~

## 110×40 · Riel · sin columna derecha (bajo 138): las cuotas en una línea sobre el chat

~~~~text
  AGENTES · 6
  ▀▀▀ ▀▀▀ ▀▀▀ ▀ ▀ ▀▀▀ ▀▀▄    ✻ 58% ↻ 15:51 · 22% ↻ 30/04 01:06    ⬡ 3% ↻ 14:28 · 88% ↻ 28/04 15:46    ◈ $8.42
  ▀▀▀ ▀▀   ▀  ▀▀▀ ▀▀  ▀▀▄   ✦ Aether
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀ ✦──────────────────────────────────────────────────────────────────────────────────
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀ │
 ▾ hackamine2026 ───────  │                                                                                 │
 ❯ ◆ ⬡ codex              │  ✧ Estado del subagente                                                         │
     · tarea no observa…  │    Está ejecutando los tests del TUI. El último comando fue cargo test          │
     ◆ espera permiso 3m  │    --lib tui:::                                                                 │
   ● ✻ claude opus-5… ••  │                                                                                 ┃
     · tarea no observa…  │    ▎ rust                                             /copy código  ·  5 líneas ┃
     ● ejecutando · Bash  │    ▎ // el resultado del último run                                             ┃
                          │    ▎ fn main() {                                                                ┃
 ▾ voybus ──────────────  │    ▎     let passed = 388;                                                      ┃
   × ✦ agy                │    ▎     println!("{passed} passed");                                           ┃
     · tarea no observa…  │    ▎ }                                                                          ┃
     × con error · 4m     │                                                                                 ┃
   ○ ◈ deepseek           │  ▸ Qué hizo                                                                     ┃
     · tarea no observa…  │  ▸ Pendiente                                                                    ┃
     ○ en reposo · 50m    │                                                                                 ┃
                          │                                                                               TÚ┃
 ▾ agent-radar ─────────  │                                                            ╭───────────────────╮┃
   ● ❀ gentle-shell ••    │                                                           ❯ borra la rama vieja ┃
     · tarea no observa…  │                                                            ╰───────────────────╯┃
     ● ejecutando · Edit  │                                                                                 ┃
                          │  ▸ 2 pasos · archivos y más · 1 falló  ·  Ctrl+O                                ┃
 ▾ notes ───────────────  │                                                                                 ┃
   ● ϟ opencode           │  ▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞┃
     · tarea no observa…  │  ▌ ○ Borrar la rama feat/old                                                    ┃
     ● trabajando · 6m    │  ▌                                                                              ┃
                          │  ▌ git branch -D feat/old                                                       ┃
                          │  ▌ peligro: no se puede deshacer                                                ┃
                          │  ▌ la pregunta venció: no se hizo nada; pídelo otra vez si aún lo quieres       ┃
                          │
                          │
                          │ ╭───────────────────────────────────────────────────────────────────────────────╮
                          ╎ │  INPUT  ❯ y ahora el modal                                                    │
                          ┊ ╰─ + Adjuntar  Ejecución  Modelo ▾  Contexto ──────────────────────── Enviar ↵ ─╯
                          ·   Enter envía    Esc radar    F1 ayuda
~~~~

## 96×40 · Riel · bajo 100 columnas: el layout estrecho de hoy

~~~~text
 ✦ AETHER │ 6 sesiones · 3 trabajando   2 avisos                                     ● en línea
╭ Radar ───────────────────────────────────────────────────────────────────────────────────────╮
│   hackamine2026                                                                              │
│ ❯ ◆ ⬡ codex                               espera permiso   3m                                │
│   ⚙ ✻ claude ⌨ +2        opus-5-5             ejecutando   2m                                │
│                                                                                              │
│   voybus                                                                                     │
│   ✕ ✦ agy                                      con error   4m                                │
╰ 4 proyectos · 6 sesiones ───────────────────────────────────────────────────────────── ↓ más ╯
╭ Cuotas ──────────────────────────────────────────────────────────────────────────────────────╮
│✻ Claude  Max 20x  5h █████▊     58% ↻ 15:51  Sem ██▎        22% ↻ 30/04 01:06                │
│⬡ Codex  Plus  5h ▎          3% ↻ 14:28  Sem ████████▊  88% ↻ 28/04 15:46                     │
│◈ DeepSeek Saldo $8.42                                                                        │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
╭ Detalle ─────────────────────────────────────────────────────────────────────────────────────╮
│⬡ codex · modelo sin lectura                                                                  │
│esperando permiso · hace 3 min                                                                │
│ 1  Subagentes  sin subagentes                                                                │
│ 2  Actividad   sin actividad                                                                 │
│ 3  Archivos    sin archivos                                                                  │
│ 4  Mensaje     sin mensajes del agente todavía                                               │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
╭ ✦ AETHER ────────────────────────────────────────────────────────────────────────────────────╮
│                                                                                              │
│                                                                                           TÚ││
│                                                                        ╭───────────────────╮││
│                                                                       ❯ borra la rama vieja ││
│                                                                        ╰───────────────────╯││
│                                                                                             ││
│ ▸ 2 pasos · archivos y más · 1 falló  ·  Ctrl+O                                             ││
│                                                                                             ││
│ ▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞││
│ ▌ ○ Borrar la rama feat/old                                                                 ┃│
│ ▌                                                                                           ┃│
│ ▌ git branch -D feat/old                                                                    ┃│
│ ▌ peligro: no se puede deshacer                                                             ┃│
│ ▌ la pregunta venció: no se hizo nada; pídelo otra vez si aún lo quieres                    ┃│
│                                                                                              │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
 INPUT  ❯ y ahora el modal                                 Enter  envía   Esc  radar   F1  ayuda
~~~~

## 168×52 · Riel · cita y mensaje plegado

~~~~text
  AGENTES · 6
  ▀▀▀ ▀▀▀ ▀▀▀ ▀ ▀ ▀▀▀ ▀▀▄       ✦ Aether                                                                                                           ▄▄▄▄▄▄▄▄
  ▀▀▀ ▀▀   ▀  ▀▀▀ ▀▀  ▀▀▄     ✦──────────────────────────────────────────────────────────────────────────────────────────────────────────✦      ▄▀▀        ▀▀○▄
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀     │                                                                                                          │   ▄▄▀               ▀▄
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀     │                                                                                                          │  ▀●▀   ▄▄▀▀▀▀▀▀▄▄     ▀▄
 ▾ hackamine2026 ───────────  │                                                                                                          │  ▀    ▀▀▀▀▀▀▀▀▀▀▀▀▄▄▄▄▄▀▄
 ❯ ◆ ⬡ codex                  │                                                                                                          │ ▀   ▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀▀
     · tarea no observada     │                                                                                                          │ ▀▄▀▀▀▀▀▀ ✦ Aether ▀▄▄▀▀ ▀
     ◆ espera permiso · 3m    │                                                                                                          │▀●▀   ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀
   ● ✻ claude opus-5-5 ••     │                                                                                                          │ ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀▀
     · tarea no observada     │                                                                                                          │   ▀▄   ▀▀▀▀▀▀▀▀▀▀   ▀▀◆▀▀
     ● ejecutando · Bash 2m   │                                                                                                          │     ▀▄×▄           ▄▀ ▀
                              │                                                                                                          │       ▀▀▀▄▄▄▄▄●▄▄▀▀
 ▾ voybus ──────────────────  │                                                                                                          │               ▀
   × ✦ agy                    │                                                                                                          │
     · tarea no observada     │                                                                                                          │           ÓRBITA
     × con error · 4m         │                                                                                                          │
   ○ ◈ deepseek               │                                                                                                          │ PROYECTO
     · tarea no observada     │                                                                                                          │ hackamine2026
     ○ en reposo · 50m        │                                                                                                          │ rama/cambios: sin datos
                              │                                                                                                      TÚ  │ ACTIVIDAD
 ▾ agent-radar ─────────────  │                                                       ╭───────────────────────────────────────────────╮  │ 3/6 activas · 2 atención
   ● ❀ gentle-shell clau… ••  │                                                      ❯ ¿qué está haciendo el subagente de agent-radar?   │ ● activa ◆ atención × error
     · tarea no observada     │                                                       ╰───────────────────────────────────────────────╯  │ CUOTAS
     ● ejecutando · Edit <1m  │                                                                                                          │   ✻ Claude
                              │  ✧ Estado del subagente                                                                                  │   5h ━━━━━─── 58% ↻ 15:51
 ▾ notes ───────────────────  │    Está ejecutando los tests del TUI. El último comando fue cargo test --lib tui:::                      │   Sem━─ 22% ↻ 30/04 01:06
   ● ϟ opencode               │                                                                                                          │
     · tarea no observada     │    ▎ rust                                                                    /copy código  ·  5 líneas   │   ⬡ Codex
     ● trabajando · 6m        │    ▎ // el resultado del último run                                                                      │   5h ━───────  3% ↻ 14:28
                              │    ▎ fn main() {                                                                                         │   Sem━━ 88% ↻ 28/04 15:46
                              │    ▎     let passed = 388;                                                                               │
                              │    ▎     println!("{passed} passed");                                                                    │   ✦ Antigravity
                              │    ▎ }                                                                                                   │               sin lectura
                              │                                                                                                          │
                              │  ▸ Qué hizo                                                                                              │   ◈ DeepSeek        $8.42
                              │  ▸ Pendiente                                                                                             │
                              │                                                                                                          │
                              │                                                                                                      TÚ  │
                              │                                                                ╭──────────────────────────────────────╮  │
                              │                                                               ❯ │ No ha pedido ningún permiso todavía.   │
                              │                                                                                                          │
                              │                                                                 Antes de continuar:                      │
                              │                                                                                  ▸ Mostrar 3 líneas más  │
                              │                                                                ╰──────────────────────────────────────╯  │
                              │                                                                                                          │
                              │                                                                                                          │
                              │ ╭──────────────────────────────────────────────────────────────────────────────────────────────────────╮ │
                              ╎ │  INPUT  ❯ Escribe un mensaje…                                                                        │ ╎
                              ┊ ╰─ + Adjuntar  Ejecución  Modelo ▾  Contexto ─────────────────────────────────────────────── Enviar ↵ ─╯ ┊
                              ·   Enter envía    Esc radar    F1 ayuda                                                                   ·
~~~~

## 168×52 · Riel · mensaje desplegado (Alt+U)

~~~~text
  AGENTES · 6
  ▀▀▀ ▀▀▀ ▀▀▀ ▀ ▀ ▀▀▀ ▀▀▄       ✦ Aether                                                                                                           ▄▄▄▄▄▄▄▄
  ▀▀▀ ▀▀   ▀  ▀▀▀ ▀▀  ▀▀▄     ✦──────────────────────────────────────────────────────────────────────────────────────────────────────────✦      ▄▀▀        ▀▀○▄
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀     │                                                                                                          │   ▄▄▀               ▀▄
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀     │                                                                                                          │  ▀●▀   ▄▄▀▀▀▀▀▀▄▄     ▀▄
 ▾ hackamine2026 ───────────  │                                                                                                          │  ▀    ▀▀▀▀▀▀▀▀▀▀▀▀▄▄▄▄▄▀▄
 ❯ ◆ ⬡ codex                  │                                                                                                          │ ▀   ▄▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀▀
     · tarea no observada     │                                                                                                          │ ▀▄▀▀▀▀▀▀ ✦ Aether ▀▄▄▀▀ ▀
     ◆ espera permiso · 3m    │                                                                                                          │▀●▀   ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀
   ● ✻ claude opus-5-5 ••     │                                                                                                          │ ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀   ▄▀▀
     · tarea no observada     │                                                                                                          │   ▀▄   ▀▀▀▀▀▀▀▀▀▀   ▀▀◆▀▀
     ● ejecutando · Bash 2m   │                                                                                                          │     ▀▄×▄           ▄▀ ▀
                              │                                                                                                          │       ▀▀▀▄▄▄▄▄●▄▄▀▀
 ▾ voybus ──────────────────  │                                                                                                          │               ▀
   × ✦ agy                    │                                                                                                          │
     · tarea no observada     │                                                                                                          │           ÓRBITA
     × con error · 4m         │                                                                                                          │
   ○ ◈ deepseek               │                                                                                                      TÚ  │ PROYECTO
     · tarea no observada     │                                                       ╭───────────────────────────────────────────────╮  │ hackamine2026
     ○ en reposo · 50m        │                                                      ❯ ¿qué está haciendo el subagente de agent-radar?   │ rama/cambios: sin datos
                              │                                                       ╰───────────────────────────────────────────────╯  │ ACTIVIDAD
 ▾ agent-radar ─────────────  │                                                                                                          │ 3/6 activas · 2 atención
   ● ❀ gentle-shell clau… ••  │  ✧ Estado del subagente                                                                                  │ ● activa ◆ atención × error
     · tarea no observada     │    Está ejecutando los tests del TUI. El último comando fue cargo test --lib tui:::                      │ CUOTAS
     ● ejecutando · Edit <1m  │                                                                                                          │   ✻ Claude
                              │    ▎ rust                                                                    /copy código  ·  5 líneas   │   5h ━━━━━─── 58% ↻ 15:51
 ▾ notes ───────────────────  │    ▎ // el resultado del último run                                                                      │   Sem━─ 22% ↻ 30/04 01:06
   ● ϟ opencode               │    ▎ fn main() {                                                                                         │
     · tarea no observada     │    ▎     let passed = 388;                                                                               │   ⬡ Codex
     ● trabajando · 6m        │    ▎     println!("{passed} passed");                                                                    │   5h ━───────  3% ↻ 14:28
                              │    ▎ }                                                                                                   │   Sem━━ 88% ↻ 28/04 15:46
                              │                                                                                                          │
                              │  ▸ Qué hizo                                                                                              │   ✦ Antigravity
                              │  ▸ Pendiente                                                                                             │               sin lectura
                              │                                                                                                          │
                              │                                                                                                      TÚ  │   ◈ DeepSeek        $8.42
                              │                                                                ╭──────────────────────────────────────╮  │
                              │                                                               ❯ │ No ha pedido ningún permiso todavía.   │
                              │                                                                                                          │
                              │                                                                 Antes de continuar:                      │
                              │                                                                 1. Revisa la salida.                     │
                              │                                                                 2. Explica los errores.                  │
                              │                                                                 3. No cambies los permisos.              │
                              │                                                                                         ▾ Mostrar menos  │
                              │                                                                ╰──────────────────────────────────────╯  │
                              │                                                                                                          │
                              │                                                                                                          │
                              │ ╭──────────────────────────────────────────────────────────────────────────────────────────────────────╮ │
                              ╎ │  INPUT  ❯ Escribe un mensaje…                                                                        │ ╎
                              ┊ ╰─ + Adjuntar  Ejecución  Modelo ▾  Contexto ─────────────────────────────────────────────── Enviar ↵ ─╯ ┊
                              ·   Enter envía    Esc radar    F1 ayuda                                                                   ·
~~~~

## 168×52 · Riel · agente (F4)

~~~~text
  AGENTES · 6
  ▀▀▀ ▀▀▀ ▀▀▀ ▀ ▀ ▀▀▀ ▀▀▄       ✦ Aether                                                                                                   General [Agente] Memoria
  ▀▀▀ ▀▀   ▀  ▀▀▀ ▀▀  ▀▀▄     ✦──────────────────────────────────────────────────────────────────────────────────────────────────────────✦
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀     │                                                                                                          │─────────────────────────────
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀     │                                                                                                          │ÓRBITA · AGENTE
 ▾ hackamine2026 ───────────  │                                                                                                          │Agente: codex
 ❯ ◆ ⬡ codex                  │                                                                                                          │Modelo: sin observación
     · tarea no observada     │                                                                                                          │Esfuerzo: sin observación
     ◆ espera permiso · 3m    │                                                                                                          │Estado: esperando permiso
   ● ✻ claude opus-5-5 ••     │                                                                                                          │Actividad: esperando permiso
     · tarea no observada     │                                                                                                          │Antigüedad: 3 min
     ● ejecutando · Bash 2m   │                                                                                                          │Commits: sin observación
                              │                                                                                                          │Subagentes: 0
 ▾ voybus ──────────────────  │                                                                                                          │Dato: proyecto: hackamine2026
   × ✦ agy                    │                                                                                                          │Dato: inicio: 1970-04-26
     · tarea no observada     │                                                                                                          │14:43:40
     × con error · 4m         │                                                                                                          │Dato: última actividad:
   ○ ◈ deepseek               │                                                                                                          │1970-04-26 14:43:40 (hace 3
     · tarea no observada     │                                                                                                          │min)
     ○ en reposo · 50m        │                                                                                                          │Dato: estado: esperando
                              │                                                                                                      TÚ  │permiso
 ▾ agent-radar ─────────────  │                                                       ╭───────────────────────────────────────────────╮  │Dato: terminada: no
   ● ❀ gentle-shell clau… ••  │                                                      ❯ ¿qué está haciendo el subagente de agent-radar?   │Dato: herramientas abiertas:
     · tarea no observada     │                                                       ╰───────────────────────────────────────────────╯  │0
     ● ejecutando · Edit <1m  │                                                                                                          │Dato: observación: en vivo
                              │  ✧ Estado del subagente                                                                                  │Dato: motivo: en curso
 ▾ notes ───────────────────  │    Está ejecutando los tests del TUI. El último comando fue cargo test --lib tui:::                      │Dato: cobertura: permiso en
   ● ϟ opencode               │                                                                                                          │vivo sin señal · fin de turno
     · tarea no observada     │    ▎ rust                                                                    /copy código  ·  5 líneas   │sí · cuota app_server ·
     ● trabajando · 6m        │    ▎ // el resultado del último run                                                                      │subagentes sí
                              │    ▎ fn main() {                                                                                         │
                              │    ▎     let passed = 388;                                                                               │
                              │    ▎     println!("{passed} passed");                                                                    │
                              │    ▎ }                                                                                                   │
                              │                                                                                                          │
                              │  ▸ Qué hizo                                                                                              │
                              │  ▸ Pendiente                                                                                             │
                              │                                                                                                          │
                              │                                                                                                      TÚ  │
                              │                                                                ╭──────────────────────────────────────╮  │
                              │                                                               ❯ │ No ha pedido ningún permiso todavía.   │
                              │                                                                                                          │
                              │                                                                 Antes de continuar:                      │
                              │                                                                                  ▸ Mostrar 3 líneas más  │
                              │                                                                ╰──────────────────────────────────────╯  │
                              │                                                                                                          │
                              │                                                                                                          │
                              │ ╭──────────────────────────────────────────────────────────────────────────────────────────────────────╮ │
                              ╎ │  INPUT  ❯ Escribe un mensaje…                                                                        │ ╎
                              ┊ ╰─ + Adjuntar  Ejecución  Modelo ▾  Contexto ─────────────────────────────────────────────── Enviar ↵ ─╯ ┊
                              ·   Enter envía    Esc radar    F1 ayuda                                                                   ·
~~~~

## 168×52 · Riel · memoria (F4)

~~~~text
  AGENTES · 6
  ▀▀▀ ▀▀▀ ▀▀▀ ▀ ▀ ▀▀▀ ▀▀▄       ✦ Aether                                                                                                   General  Agente [Memoria]
  ▀▀▀ ▀▀   ▀  ▀▀▀ ▀▀  ▀▀▄     ✦──────────────────────────────────────────────────────────────────────────────────────────────────────────✦
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀     │                                                                                                          │─────────────────────────────
  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀     │                                                                                                          │ÓRBITA · MEMORIA
 ▾ hackamine2026 ───────────  │                                                                                                          │Mensajes: 3
 ❯ ◆ ⬡ codex                  │                                                                                                          │Cortes de contexto: 0
     · tarea no observada     │                                                                                                          │Sin compactaciones
     ◆ espera permiso · 3m    │                                                                                                          │observadas.
   ● ✻ claude opus-5-5 ••     │                                                                                                          │Hechos fijados: 0
     · tarea no observada     │                                                                                                          │SECUENCIA DE MODELOS
     ● ejecutando · Bash 2m   │                                                                                                          │Sin modelos observados en
                              │                                                                                                          │esta conversación.
 ▾ voybus ──────────────────  │                                                                                                          │PENDIENTES
   × ✦ agy                    │                                                                                                          │Sin tareas pendientes
     · tarea no observada     │                                                                                                          │observadas.
     × con error · 4m         │                                                                                                          │
   ○ ◈ deepseek               │                                                                                                          │
     · tarea no observada     │                                                                                                          │
     ○ en reposo · 50m        │                                                                                                          │
                              │                                                                                                      TÚ  │
 ▾ agent-radar ─────────────  │                                                       ╭───────────────────────────────────────────────╮  │
   ● ❀ gentle-shell clau… ••  │                                                      ❯ ¿qué está haciendo el subagente de agent-radar?   │
     · tarea no observada     │                                                       ╰───────────────────────────────────────────────╯  │
     ● ejecutando · Edit <1m  │                                                                                                          │
                              │  ✧ Estado del subagente                                                                                  │
 ▾ notes ───────────────────  │    Está ejecutando los tests del TUI. El último comando fue cargo test --lib tui:::                      │
   ● ϟ opencode               │                                                                                                          │
     · tarea no observada     │    ▎ rust                                                                    /copy código  ·  5 líneas   │
     ● trabajando · 6m        │    ▎ // el resultado del último run                                                                      │
                              │    ▎ fn main() {                                                                                         │
                              │    ▎     let passed = 388;                                                                               │
                              │    ▎     println!("{passed} passed");                                                                    │
                              │    ▎ }                                                                                                   │
                              │                                                                                                          │
                              │  ▸ Qué hizo                                                                                              │
                              │  ▸ Pendiente                                                                                             │
                              │                                                                                                          │
                              │                                                                                                      TÚ  │
                              │                                                                ╭──────────────────────────────────────╮  │
                              │                                                               ❯ │ No ha pedido ningún permiso todavía.   │
                              │                                                                                                          │
                              │                                                                 Antes de continuar:                      │
                              │                                                                                  ▸ Mostrar 3 líneas más  │
                              │                                                                ╰──────────────────────────────────────╯  │
                              │                                                                                                          │
                              │                                                                                                          │
                              │ ╭──────────────────────────────────────────────────────────────────────────────────────────────────────╮ │
                              ╎ │  INPUT  ❯ Escribe un mensaje…                                                                        │ ╎
                              ┊ ╰─ + Adjuntar  Ejecución  Modelo ▾  Contexto ─────────────────────────────────────────────── Enviar ↵ ─╯ ┊
                              ·   Enter envía    Esc radar    F1 ayuda                                                                   ·
~~~~

## 96×24 · código · numeración y pantalla completa (F6, F2, F11)

~~~~text
╭ Lector · rust · 1/1 ─────────────────────────────────────────────────────────────────────────╮
│1  // el resultado del último run                                                             │
│2  fn main() {                                                                                │
│3      let passed = 388;                                                                      │
│4      println!("{passed} passed");                                                           │
│5  }                                                                                          │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
│                                                                                              │
╰ F6/Tab bloque · F2 números · z plegar · F11 pantalla completa · Ctrl+C copiar · Esc volver ──╯
~~~~
