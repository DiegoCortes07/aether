# Native MCP bridge handoff

Native provider configuration contains the bridge executable, endpoint label, and a path to a short-lived token handoff (one native turn, or one mission for the mission-web bridge). The 256-bit token is not placed in provider CLI arguments, provider config JSON, child environment variables, or a PTY.

The handoff is created with exclusive file creation in an absolute operating-system temporary directory: mode `0600` on Unix and a current-user-only Windows DACL. Windows UNC and non-local drives are refused. Its random basename is checked before reading. The helper reads at most 65 bytes and requires exactly 64 hexadecimal characters. It stays available for provider reconnects during the same turn and is removed when its owning request or mission ends. Missing or malformed handoffs fail closed.

The token remains in memory only for the bridge's authenticated local IPC session. No public bearer capability or cross-turn credential is introduced. Local validation is static only; Windows and Linux runtime checks remain pending on the authorized validation machine.
