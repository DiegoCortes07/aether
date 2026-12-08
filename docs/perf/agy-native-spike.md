# Spike: AGY (`agy acp`) como motor nativo por MCP

- **Fecha:** 2026-12-08
- **Versión medida:** `agy 1.5.25` (`C:\Users\diego\AppData\Local\agy\bin\agy.exe`, `"Antigravity ACP Server"`)
- **Entorno:** Windows 11, PowerShell, worktree `nativo-por-defecto-y-agy-nativo` (base `97b6ca5`)
- **Veredicto:** **GO** (con diseño de proceso por turno + `--agent radar-native` + `--gemini-dir <dir temporal aislado>`)

---

## Resumen ejecutivo

`agy acp` 1.5.25 soporta herramientas MCP por stdio y permite ejecutar una llamada de extremo a extremo al puente de AETHER (`aether-tui --mcp-bridge`) con aislamiento estricto (sin herramientas integradas de archivo/shell/web ni servidores MCP del usuario).

El punto clave descubierto en el spike es la interacción entre `session/new` (`mcpServers`) y `--agent`:

1. Con el **agente por defecto** (sin `--agent`), `session/new` acepta `mcpServers` por stdio y expone `mcp_aether_<tool>`, **pero** mantiene activas las herramientas integradas (`read_file`, `run_command`, `write_file`, `edit_file`, `search_web`, subagentes). Más grave: **`read_file` se ejecuta sin pedir `session/request_permission` y sin respetar hooks `PreToolUse`**, leyendo archivos locales del equipo (`C:\Windows\win.ini`). Por tanto, el agente por defecto es **inseguro** para AETHER.
2. Con un **agente restringido** (`--agent radar-native`, `tools: []`, `excludeDefaultComponents: true`, `inheritMcp: true`) y un **`--gemini-dir` temporal por turno** cuyo `config/mcp_config.json` declara únicamente el servidor `aether` (relay stdio `aether-tui --mcp-bridge`), **desaparecen todas las herramientas integradas y todos los MCP del usuario**. El modelo solo recibe `call_mcp_tool` (más `list_resources`, `read_resource` y `manage_task`, que el runner rechaza en fallo cerrado), pasa por `session/request_permission` antes de cada llamada MCP y devuelve el resultado de extremo a extremo.
3. Como `config/mcp_config.json` se carga al iniciar el proceso `agy acp` (no se recarga entre sesiones del mismo proceso), cada turno nativo de AGY lanza un proceso `agy acp` dedicado con su `--gemini-dir` temporal y lo destruye al terminar. El arranque en frío medido en 5 corridas tiene una **mediana de 1,67 s** (`[1710, 1670, 1575, 1800, 1659]` ms), por debajo del umbral de 3 s.

---

## Respuestas medidas (Q1–Q7)

### Q1. Capacidades de `initialize`

Petición:
```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}
```

Respuesta observada (`agy 1.5.25`):
```json
{
  "protocolVersion": 1,
  "agentCapabilities": {
    "loadSession": true,
    "promptCapabilities": { "image": true, "audio": false, "embeddedContext": true },
    "sessionCapabilities": { "resume": {}, "close": {}, "load": {}, "list": {}, "additionalDirectories": {}, "fork": {} },
    "auth": { "logout": {} },
    "_meta": { "antigravity": { "tier": true, "systemPrompt": { "append": true }, "autoReview": true } }
  },
  "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.25" }
}
```
`agentCapabilities` no incluye un bloque `mcpCapabilities` explícito, pero `agy acp` acepta tanto `mcpServers` por stdio en `session/new` como servidores stdio y Streamable HTTP en `<gemini-dir>/config/mcp_config.json`.

### Q2. MCP por sesión y exclusividad del puente

- **`session/new` con stdio (`{name, command, args, env: []}`):** `agy acp` lanza el proceso hijo y envía `server/discover` → `initialize` → `notifications/initialized` → `tools/list`.
  - Con el agente por defecto, dos sesiones consecutivas en el mismo proceso aislaron sus marcadores (`MARKER_ONE_111` en sesión 1 como `mcp_aether_echo_probe`; `MARKER_TWO_222` en sesión 2 como `mcp_aether_8ae34b8c_echo_probe`), pero el proceso MCP de la sesión 1 siguió vivo hasta el cierre del proceso `agy acp`.
  - **Con `--agent` personalizado**, aunque `agy acp` sí lanza el servidor de `session/new` y llama a `tools/list`, **no expone esas herramientas al modelo** (ni con `inheritMcp: false` ni con `inheritMcp: true`).
- **`<gemini-dir>/config/mcp_config.json` + `--agent` con `inheritMcp: true`:** el modelo sí ve y ejecuta las herramientas del servidor `aether` vía `call_mcp_tool` (`PROBE_VALUE=MARKER_E2E_111`).
- **Recarga en caliente:** al reescribir `config/mcp_config.json` con `MARKER_E2E_222` y abrir una segunda `session/new` en el mismo proceso caliente, devolvió `MARKER_E2E_111`. Conclusión: para que el token de turno sea exclusivo por sesión, cada turno nativo lanza un `agy acp` nuevo con su `--gemini-dir` temporal y lo mata/borra al terminar.

### Q3. Agente restringido y aislamiento

Se probaron las siguientes variantes de frontmatter en `.agents/agents/*.md` con `--include-default-customizations=false`:

| Variante | Configuración | Resultado observado |
|---|---|---|
| `spike-restricted` | `tools: []`, `excludeDefaultComponents: true`, `inheritMcp: false` + `session/new` | Solo `list_resources`, `read_resource`, `manage_task`. No ve `echo_probe`. |
| `mcp_single_star` / `server_name` / `mcp_exact` / `call_mcp_tool` | `tools: ["mcp_aether_*"]`, `["aether"]`, `["mcp_aether_echo_probe"]`, `["call_mcp_tool"]` | Error: `unknown component: tool "..." not found in registry`. |
| `h1-no-exclude` | `tools: []`, `excludeDefaultComponents: false`, `inheritMcp: true` + `session/new` | No ve `echo_probe`. |
| `agent-disallowed` | `disallowedTools: [...]`, `excludeDefaultComponents: false`, `inheritMcp: true` + `session/new` | Conservó `read_file` y `search_web` y no vio `echo_probe`. |
| **`spike-b` (elegida)** | `tools: []`, `excludeDefaultComponents: true`, `inheritMcp: true` + `--gemini-dir <dir>` con `config/mcp_config.json` solo con `aether` | **Solo `call_mcp_tool`, `list_resources`, `read_resource`, `manage_task`** (1.542 tokens de entrada vs 12.822 del agente por defecto). Cero herramientas integradas y cero MCP del usuario. Invoca `aether/echo_probe` de extremo a extremo (`MARKER_E2E_111`). |

### Q4. Herramientas integradas y detección en `session/update`

- En el **agente por defecto**, al pedir leer `C:\Windows\win.ini`, `agy acp` ejecutó `read_file` con `perm=[]` (sin pedir permiso al cliente) y leyó el archivo incluso con un hook `PreToolUse` configurado para bloquearlo (`exit 2`). Al pedir `whoami`, `run_command` sí pidió permiso (`session/request_permission`) y al rechazarlo falló.
- En **`spike-b` (`radar-native`)**, ni `read_file`, ni `write_file`, ni `edit_file`, ni `run_command`, ni `search_web`, ni los subagentes existen en el catálogo del modelo.
- Forma exacta de `session/update` para una llamada legítima del puente en `spike-b`:
  ```json
  {
    "sessionUpdate": "tool_call",
    "toolCallId": "call_...",
    "name": "call_mcp_tool",
    "args": { "ServerName": "aether", "ToolName": "echo_probe", "Arguments": {} },
    "status": "pending",
    "kind": "execute",
    "title": "MCP Tool echo_probe",
    "rawInput": { "ServerName": "aether", "ToolName": "echo_probe", "Arguments": {} }
  }
  ```
  El runner puede distinguir sin ambigüedad una llamada del puente (`name == "call_mcp_tool"` con `ServerName == "aether"`, `ToolName` limpio y `Arguments` objeto JSON) de cualquier otra herramienta (`list_resources`, `read_resource`, `manage_task` o cualquier integrada) y fallar cerrado (`tool_use`) ante cualquier desvío.

### Q5. Permisos (`session/request_permission`)

Antes de ejecutar cada `call_mcp_tool`, `agy acp` envía una petición servidor→cliente:
```json
{
  "jsonrpc": "2.0",
  "id": "1",
  "method": "session/request_permission",
  "params": {
    "sessionId": "...",
    "toolCall": {
      "name": "call_mcp_tool",
      "args": { "ServerName": "aether", "ToolName": "echo_probe", "Arguments": {} }
    },
    "options": [
      { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
      { "optionId": "deny", "name": "Deny", "kind": "reject_once" }
    ]
  }
}
```
El runner verifica primero la bandera de parada (`cancel`) y la lista blanca estricta (`name == "call_mcp_tool"`, `ServerName == "aether"`, `ToolName` válido sin espacios/NUL/mayúsculas inválidas, `Arguments` objeto JSON). Solo si pasa todas las comprobaciones responde `{"outcome":{"outcome":"selected","optionId":"allow"}}`, delegando las guardas reales (modo plan, política, mediación y confirmaciones del usuario en el chat) a `Aether::dispatch_call` al otro lado del puente MCP. Si no pasa, responde `reject_once`, envía `session/cancel` y falla cerrado con `tool_use`.

### Q6. Control de cancelación, turnos y contabilidad (`usage`)

- **`session/cancel`:** enviar la notificación `{"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"..."}}` a mitad de una llamada MCP lenta (`slow_ms=8000`, cancelada a los 3.000 ms) detuvo el turno inmediatamente en `3005 ms` con `{"stopReason":"cancelled", ...}`.
- **Límite de turnos y tiempo:** `agy acp` no expone `--max-turns`. El runner cuenta las llamadas a herramientas (`tool_call`) frente al presupuesto del turno (`max_turns * 3`, igual que Codex) y envía `session/cancel` al superarlo; el reloj de pared de 180 s (`NATIVE_WALL_CLOCK`) lo aplica `native_turn.rs` a través de `cancel`.
- **Contabilidad (`usage`):** la respuesta de `session/prompt` devuelve:
  ```json
  {"stopReason":"end_turn","usage":{"inputTokens":1542,"outputTokens":154,"cachedReadTokens":0,"cachedWriteTokens":0,"thoughtTokens":109,"totalTokens":1696}}
  ```
  Estos campos mapean directamente a `Usage { input, output, cache_read, cache_write, .. }` para `Metered::meter_native_turn`.

### Q7. Arranque en frío (5 mediciones)

Con `--agent spike-b --include-default-customizations=false --gemini-dir <staged>` (`spawn` → `initialize` → `session/new`):
- Corridas: `1710 ms`, `1670 ms`, `1575 ms`, `1800 ms`, `1659 ms`
- **Mediana:** `1670 ms` (~1,67 s, por debajo del umbral de 3 s).

---

## Análisis de `antigravity-bridge`

- **Ubicación encontrada:** no existe binario `antigravity-bridge` en `PATH`. En el repo solo aparece como alias de prefijo de proveedor/sesión de Gentle Shell (`pi_session.rs`, `agy_watcher.rs`, `dispatch/effective.rs`). En el sistema vive como extensión de Pi `@estebanforge/pi-antigravity-bridge` v1.13.0 en `~/.gentle-shell/agent/npm/node_modules/@estebanforge/pi-antigravity-bridge/` (y su caché de esquemas en `~/.gemini/antigravity-cli/mcp/pi-bridge`).
- **Qué expone y cómo lo consume AGY:** levanta un servidor MCP HTTP local (`pi-bridge`) con las herramientas de Pi y aísla cada instancia de `agy acp` mediante `--gemini-dir <dir temporal>` (`src/acp/home.ts`), copiando/enlazando las credenciales de `~/.gemini` y escribiendo un `config/mcp_config.json` filtrado.
- **Decisión:** no aporta nada añadir `antigravity-bridge` como dependencia en tiempo de ejecución ni introducir HTTP cuando AETHER ya tiene su puente IPC autenticado + relay stdio `aether-tui --mcp-bridge`. Sí reutilizamos exactamente el patrón técnico de `--gemini-dir <dir temporal>` para aislar los MCPs y hooks del usuario sin tocar jamás `~/.gemini` ni `~/.agents`.

---

## Diseño elegido para Fase 2 y riesgos residuales

- **Agente:** nuevo archivo `.agents/agents/radar-native.md` en el workspace de `assistant_agy.rs` (`tools: []`, `excludeDefaultComponents: true`, `inheritMcp: true`), sin tocar `radar-summarizer`.
- **Aislamiento por turno:** carpeta temporal `aether-agy-home-<uuid>` (con `0o700` en Unix y limpieza en `Drop` + barrido de huérfanos) pasada por `--gemini-dir`, que contiene `config/mcp_config.json` con únicamente `aether` apuntando al relay `aether-tui --mcp-bridge --pipe <label> --token <token>` (sin registrar ni imprimir el token), más el enlace a `antigravity-cli` y la copia de `oauth_creds.json`, `google_accounts.json` e `installation_id`; de `settings.json` solo se copia `security.auth` (el resto puede traer MCPs y hooks del usuario).
- **Prompt de herramientas:** como `excludeDefaultComponents: true` omite el bloque de sistema por defecto que lista los nombres de servidores MCP perezosos, el runner incluye en el prompt del sistema la instrucción breve de invocar las herramientas de AETHER vía `call_mcp_tool` con `ServerName: "aether"` (y el catálogo exacto que devolvió el turno).
- **Riesgos residuales:**
  1. Un cambio futuro de AGY en el formato de `call_mcp_tool` o `config/mcp_config.json` podría romper la invocación (mitigado con tests de regresión sobre el protocolo ACP y prueba viva `#[ignore]`).
  2. La carpeta temporal copia los archivos de autenticación en disco durante el turno y los borra al cerrar el turno (mitigado con permisos restrictivos `0o700`/`0o600`, limpieza en `Drop` y barrido de directorios huérfanos >10 min).
  3. Coste fijo de ~1,67 s de arranque en frío por turno nativo de AGY (aceptable frente a la ganancia en fiabilidad y seguridad).
