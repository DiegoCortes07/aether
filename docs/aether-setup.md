# Guided setup (`aether setup`, `/setup`)

One flow to get AETHER answering: it looks at the machine, saves the provider, helps with the key or the login and, if you want,
wires Claude Code to the radar. It works the same on Windows and on Linux; where a step differs, both are named below. It never asks
about project folders: on Windows the working root is the `GitHub` folder inside your Documents folder (the real one, even when
OneDrive moved it or Windows names it `Documentos`); on Linux it is the first that exists of `~/Documents/GitHub` and `~/projects`
(`~/Documents/GitHub`, shown as missing, when neither does). `/roots` changes it afterwards. Every step asks before it writes, and a
key is never written to a file of Aether.

```
aether setup            # the npm wrapper
aether-tui --setup      # the same, straight from the executable
```

It needs an interactive terminal (exit code 2 otherwise). `Ctrl+C` or the end of input (`Ctrl+Z` on Windows, `Ctrl+D` on Linux) cancels: what you already
confirmed stays saved, the rest is not touched (exit code 1). At the end it offers to open AETHER; «no» exits with 0.

Inside the TUI, `/setup` shows the diagnosis and the exact command of each step but does not run the flow: the TUI owns the
raw-mode terminal, and a hidden key prompt plus a login that inherits the console need the plain one. On the first start with no
provider ready the chat shows one note suggesting `/setup` (a row `setup_offer_shown` in `radar_memory.db`; it is never shown
again, and it never blocks quitting or the passive radar).

## The five steps

Each step has a header (`Paso 2 de 5 · Proveedor ●●○○○`), the diagnosis is a table with `✓ listo`, `○ falta iniciar sesión` or `· no instalado`
per tool, and every message starts with `✓` (done), `!` (needs your attention) or `·` (information). Colours (the TUI's palette) appear
only on a terminal and never when `NO_COLOR` is set; piped output is plain text.

| Step | What it does | What it writes |
|---|---|---|
| 1. Entorno | Looks for `claude`, `codex`, `opencode`, `agy`, `gentle-shell` and `gh` on `PATH` (and where each CLI installs itself), whether Claude and Codex have a session on disk, and whether Engram answers on `127.0.0.1:7437`. It only checks that files exist and asks Engram's health URL: it starts nothing and opens no key. | Nothing |
| 2. Proveedor | Lists every engine of `/provider` (`auto` is the recommended one, then `claude`, `openai`, `deepseek`, `agy`, `opencode`, `anthropic-api`, `openai-api`, `local`, `openrouter`, `groq`, `kimi`, `zai`, `gemini`) with an aligned badge: *listo*, *necesita login*, *necesita clave* or *falta la CLI*. Saves the choice; optionally the model and the effort, validated like `/model` and `/effort`. Enter keeps the current provider. | The `engine` row of `radar_memory.db` plus an `engine_settings` audit row (only when something changes) |
| 3. Clave o inicio de sesión | **CLI engines.** `claude`: prints the official instructions (run `claude` and use `/login`); AETHER never launches or reads that login. `openai` (Codex): shows the session state and, only after an explicit «sí» (default no), runs `codex login` in your terminal. **API engines** (`deepseek`, `anthropic-api`, `openai-api`, `openrouter`, `groq`, `kimi`, `zai`, `gemini`): either save the key in the system key store (the Windows Credential Manager; on Linux the Secret Service of your desktop session; hidden input, checked with the same format rule as `/key`), or use the engine's environment variable (`DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `GROQ_API_KEY`, `MOONSHOT_API_KEY`, `ZAI_API_KEY`, `GEMINI_API_KEY`): it tells you whether it is present in this process (never its value) and, if not, prints the line for you to run yourself: `[Environment]::SetEnvironmentVariable("NAME", "<tu-clave>", "User")` on Windows, `export NAME="<tu-clave>"` (Bash and Zsh) on Linux. `local` is keyless: it only needs a model name (`/model`) and its loopback server (`AETHER_LOCAL_URL`). On a Linux session with no Secret Service (SSH, a server, WSL without a desktop bus) saving says so and names the variable to export: the environment variable is the only source there. | Key store entry (option 1 only) and an audit row named after the engine (`deepseek_key`, `anthropic_key`, `openai_key`, `openrouter_key`, …) whose payload is `set`, never the key. The environment option writes nothing. |
| 4. Claude Code | Reads `$CLAUDE_CONFIG_DIR/settings.json` (else `~/.claude/settings.json`), reports how many of the 11 HTTP hooks (`http://127.0.0.1:47821/hooks/claude`) and whether a `statusLine` are there, shows what it would add (the number of hooks and the `statusLine` command) and asks (default no). | After your «sí»: a backup, then the merged `settings.json` (below) |
| 5. Resumen | A small card: active provider (with model and effort), which agents are ready, whether Claude Code is integrated and the projects folder (informational). Offers to open AETHER; on «no» it says to type `aether` later. | Nothing |

## What is never written

- No key, token or login reaches a file of Aether, the database or an audit row. `codex login` and `claude` keep their own
  sessions; AETHER only checks that the file exists.
- Nothing is changed in your shell profile or the registry: the environment-variable option only prints the command.
- `settings.json` is the only file outside AETHER's own data the flow can write, and only in step 4.

## The Claude Code merge

- **Backup first.** When `settings.json` exists, it is copied byte for byte to `settings.json.aether-backup-YYYYMMDD-HHMMSS` (UTC) in
  the same folder before anything changes; an earlier backup is never overwritten. When the file does not exist there is nothing
  to back up. If the backup fails, `settings.json` is not touched.
- **Only additions.** Every key and hook you have stays. For each event of `docs/claude-code-hooks.json` the flow appends its HTTP hook
  unless that URL is already in the event; a second run changes nothing and says so. Your own hooks of the same event stay first.
- **`statusLine`.** Set to `node "<absolute path of claude-statusline.mjs>"` when there is none (on Linux the path is quoted for a
  POSIX shell: `node '<absolute path>'`). If you already have a different
  one, it asks before replacing it (default no). The script is `AETHER_STATUSLINE_SCRIPT` (set by the npm wrapper), else the
  copy in the source checkout; with neither, the status line is skipped with a sentence and only the hooks are merged. The hooks
  template is `AETHER_HOOKS_TEMPLATE` (also set by the wrapper) or the copy built into the executable.
- **Invalid JSON is never fixed or overwritten.** If `settings.json` is not valid JSON (or `hooks` has an unexpected shape), the step
  says why and leaves the file as it is.
- **Atomic write.** The new text goes to `settings.json.aether-tmp` and replaces the file in one rename, so an interruption leaves
  the original.
- The rewritten file is pretty-printed with its keys in alphabetical order (the JSON library keeps no order); the backup keeps the
  original text and layout.

## Antigravity quota (opt-in, outside the five steps)

The guided setup never touches `agy`. The quota panel can show Antigravity's quota only if you turn its reading on yourself:

| Command | What it does |
|---|---|
| `aether agy-quota` (or `aether-tui --agy-quota status`) | Reads only: whether the hook is installed, the last reading and its age. |
| `aether agy-quota install` | Shows the change to `~/.gemini/antigravity-cli/settings.json` (only `statusLine`), asks (default no), backs the file up as `settings.json.aether-backup-<UTC time>` and points `statusLine.command` at `aether-agy-statusline`. Your own status line command, if you had one, keeps running behind it; without one, `agy`'s built-in line stays. |
| `aether agy-quota uninstall` | Asks, backs up, and puts `statusLine` back exactly as it was before the install (or removes it). Deletes the stored reading. |
| `aether agy-quota refresh` | Runs `agy usage --json` once, unless a reading under 5 minutes old exists. Off unless you set `AETHER_AGY_USAGE_ON_DEMAND=1`: `agy usage` can open a terminal window (`docs/agy-gui-probe-windows.md`). |

The hook stores the quota buckets and the plan name, never the account, the folder or the conversation. `agy` writes a reading only
while an interactive session is open, so the panel says how old the reading is and marks it «obsoleta» after 15 minutes. Aether never
starts `agy` for this except in `refresh`. `install` and `uninstall` need an interactive terminal. As with the Claude Code merge, the
rewritten file has its keys in alphabetical order; a `settings.json` that is not strict JSON is left alone.

## How to revert

| To undo | Do this |
|---|---|
| The Claude Code merge | Copy `settings.json.aether-backup-<timestamp>` over `settings.json` (or delete only the Aether hooks and `statusLine` you do not want) |
| The Antigravity quota hook | `aether agy-quota uninstall`, or copy `settings.json.aether-backup-<timestamp>` over `~/.gemini/antigravity-cli/settings.json` |
| The provider | `/provider <motor>` in the TUI (audited like any change) |
| A key in the key store | Windows: remove the entry from *Administrador de credenciales* → *Credenciales de Windows* (servicio `aether-radar`). Linux: remove the `aether-radar` entry with your keyring manager (for example Seahorse, *Contraseñas y claves*) |
| An environment variable | Windows: `[Environment]::SetEnvironmentVariable("NAME", $null, "User")` in PowerShell. Linux: delete the `export` line from your shell profile and open a new shell |
| A root you added with `/roots add` | `/roots remove <ruta>` |
| The first-run note | It is shown once; there is nothing to undo |

## Folders outside Git and broad folders

- `create_project` accepts `"git": false`: it creates the folder and its `README.md` inside a working root, with no `.gitignore` and no `git init`. The confirmation says «sin Git (no se ejecuta git init)». Without it (or with any other value) the project is created with git as before.
- A whole Desktop, Documents, Downloads, Pictures, Music, Videos, OneDrive… folder (or your home, secrets and system folders) is still refused as a root. For the whole broad folders the refusal also proposes `<carpeta>\Aether-Proyectos` as a safe subfolder (`add_root` or `/roots add` with that path); it is text only, nothing is registered until you confirm. Secret, system, network and home refusals give no proposal.
