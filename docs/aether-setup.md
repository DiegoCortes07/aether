# Configurar Aether por primera vez

En una terminal interactiva, usa **`aether setup`** (npm) o **`aether-tui --setup`** (ejecutable). Dentro del chat, **`/setup` solo muestra el diagnóstico y las instrucciones**. No hace falta cerrar una sesión de trabajo para consultar qué falta.

¿Todavía no tienes el ejecutable? Empieza por [instalación y actualización](installation.md). Para observar actividad puedes usar el radar sin un proveedor listo. Para que AETHER responda, necesitas un motor configurado.

## Los cinco pasos

| Paso | Qué revisar | Qué puede cambiar |
|---|---|---|
| 1. Entorno | Ubicación de `claude`, `codex`, `opencode`, `agy`, `gentle-shell` y `gh`. Señales de sesión de Claude y Codex; respuesta local de Engram. | Diagnóstico. Detectar el ejecutable no prueba que su cuenta, red o cuota funcionen. |
| 2. Proveedor | Elige un [motor](aether-providers.md); Enter conserva la selección. Cuando corresponda, elige modelo y esfuerzo. | Preferencias del motor en `radar_memory.db` y registro del cambio. |
| 3. Clave o inicio de sesión | Sigue la ruta de tu motor. No se te pide una credencial propia de `auto`. | Almacén de credenciales si lo solicitas. El inicio de sesión de Codex requiere tu autorización. |
| 4. Claude Code | Revisa los eventos y la barra de estado propuestos. Puedes omitir el paso. | Si aceptas, fusiona tu configuración con copia de seguridad. No instala la CLI. |
| 5. Resumen | Comprueba proveedor, agentes listos, integración y carpeta de proyectos. | Si aceptas «¿Abrir AETHER ahora?», inicia la TUI. |

La configuración se aplica **por pasos**. Cancelar con Ctrl+C o finalizar la entrada conserva lo ya confirmado; no es una transacción que deshaga todo. Terminar sin abrir la TUI sale con código `0`; cancelar, con `1`; sin terminal interactiva, con `2`. Si al primer inicio falta proveedor, la sugerencia de `/setup` no bloquea el radar.

## Conectar el chat

- **Codex:** en una terminal inicia `codex login`, o acepta ese paso en el asistente. En la TUI también está `/login openai`. Selecciona `/provider openai`. No uses `/key openai` para iniciar una sesión de Codex: esa clave corresponde a la API directa.
- **Claude Code:** ejecuta `claude` y usa `/login` **dentro de Claude Code** si lo necesitas. Vuelve a Aether y elige `/provider claude`. Los hooks de observación no sustituyen el inicio de sesión.
- **AGY y OpenCode:** comprueba que sus CLI y cuentas funcionen por separado. Usa `/provider agy` o `/provider opencode`. Para lanzar Gentle Shell como agente, consulta [perfiles](aether-gentle-shell-profiles.md); no es otro nombre de `/provider`.
- **API:** elige `/key` y el proveedor. Introduce el secreto solo cuando aparezca el campo oculto. Por ejemplo, `/key anthropic` configura la credencial que necesita `/provider anthropic-api`. También puedes usar una [variable de entorno específica](aether-providers.md). Las llamadas pueden tener coste.
- **Servidor local:** configura primero el [servidor y modelo](aether-local-engine.md), inicia la TUI en ese entorno y selecciona `/provider local`.

Verifica con `/status`, `/model` y una pregunta sin datos privados. Si no aparecen modelos, revisa `/setup`, el entorno del proceso y la sesión del proveedor antes de cambiar de cuenta. Una CLI externa abierta antes de configurar una variable no hereda el cambio.

## Autorizar la carpeta adecuada

`setup` muestra una raíz de proyectos, pero no te pide elegirla. Consulta `/roots` dentro de Aether, incluso si aún no has conectado el chat.

| Sistema | Raíz predeterminada |
|---|---|
| Windows | `GitHub` dentro de la carpeta Documentos real, aunque tenga un nombre localizado o la gestione OneDrive. Si no se resuelve, se usa `Documents\GitHub` bajo el perfil. |
| Linux | La primera carpeta existente entre `~/Documents/GitHub` y `~/projects`. Si no existe ninguna, se muestra la primera como ausente. |

Si tus proyectos están en otro lugar, usa una ruta local absoluta y específica. Por ejemplo, en Windows:

```text
/roots
/roots add C:\Trabajo\Proyectos
/roots
```

En Linux sustituye la ruta por una como `/home/ana/proyectos`. Revisa el destino de la tarjeta antes de confirmar. Añadir o quitar raíces queda auditado. `/folders` muestra **carpetas de lanzamiento aprobadas**: no es otra forma de escribir `/roots`. Una aprobación para iniciar agentes no vuelve inocua cualquier orden.

Aether rechaza el perfil completo, rutas de red, directorios de sistema, almacenes de secretos y carpetas generales como Documentos, Descargas, Escritorio o la raíz de OneDrive. Para una carpeta demasiado amplia puede sugerir una subcarpeta `Aether-Proyectos`. La sugerencia no autoriza por sí sola nada. Para una misión aislada necesitas un repositorio Git; una [carpeta de trabajo directa](aether-dispatch.md) no recibe esa protección.

## Integraciones de observación

### Claude Code: eventos y barra de estado

Sin hooks, Aether puede leer transcripciones disponibles. Para recibir eventos HTTP, usa el paso 4. El archivo es `settings.json` dentro de `CLAUDE_CONFIG_DIR` o, si no está definido, `~/.claude/`.

1. Revisa la [plantilla de eventos](claude-code-hooks.json). Los hooks apuntan a `POST http://127.0.0.1:47821/hooks/claude` con `timeout: 2`.
2. El asistente agrega las entradas ausentes. Si hay una `statusLine` ajena, pregunta aparte antes de sustituirla. Si el JSON o la estructura de los hooks no son válidos, no los sobrescribe.
3. Si el archivo ya existe, antes de cambiarlo guarda `settings.json.aether-backup-AAAAMMDD-HHMMSS` en la misma carpeta (UTC). Escribe mediante un archivo temporal. El JSON nuevo puede reordenar claves; la copia guarda el texto original.
4. Abre una sesión nueva de Claude y revisa en el radar que lleguen eventos. Si ya había una sesión abierta al instalar los hooks, sus eventos anteriores no se vuelven a generar.

La barra opcional ejecuta [`claude-statusline.mjs`](../scripts/claude-statusline.mjs) con Node y envía datos de uso a `/usage/claude` en el recolector local. El lanzador npm pasa `AETHER_STATUSLINE_SCRIPT` y `AETHER_HOOKS_TEMPLATE`. Sin la plantilla externa, el ejecutable tiene una copia integrada. Sin una ruta absoluta válida al script ni la copia del repositorio, se omite la barra, no los hooks. Si configuras a mano el [ejemplo de barra](claude-statusline.json), sustituye `<RUTA_AL_REPO>` por la ruta real y protege las rutas con espacios; **fusiona** la sección con tu configuración, no reemplaces el archivo entero.

### Antigravity: cuota opcional

El asistente normal no cambia AGY. Desde la terminal:

| Comando npm | Efecto |
|---|---|
| `aether agy-quota status` | Muestra instalación, lectura disponible y antigüedad. Es la acción predeterminada. |
| `aether agy-quota install` | Presenta el cambio de `statusLine` de AGY; tras confirmar, crea una copia de seguridad si procede y conecta `aether-agy-statusline`. |
| `aether agy-quota uninstall` | Solicita confirmación, restaura el estado anterior de la barra y retira la lectura almacenada. |
| `aether agy-quota refresh` | Pide una lectura puntual de `agy usage --json`. Reutiliza una lectura de menos de 5 minutos; ejecutar AGY requiere `AETHER_AGY_USAGE_ON_DEMAND=1` y puede abrir otra ventana. |

Con los ejecutables usa `aether-tui --agy-quota <acción>`. La configuración habitual de AGY está en `~/.gemini/antigravity-cli/settings.json`. Instalar o retirar el conector requiere una terminal interactiva. La barra recibe datos mientras usas AGY: sin actividad reciente la lectura puede estar desactualizada. No confundas el conector con un sondeo periódico. [Diagnóstico de AGY](agy-gui-probe-windows.md).

### Otras fuentes y cuotas

- **Codex, OpenCode y Gentle Shell:** consulta [las fuentes, ubicaciones y límites por agente](adapters.md). La cobertura no es idéntica. Puedes observar una sesión sin tener un teclado adjunto a ella.
- **OpenCode Go:** `/key opencode-go` guarda la clave específica para consultar su cuota. Es independiente de la cuenta que uses para conversar con OpenCode.
- **Panel de cuotas:** `/cuotas` muestra qué está visible. `/cuotas quitar <nombre>` y `/cuotas agregar <nombre>` cambian la vista, no la suscripción.
- **Engram:** Aether es cliente de un servicio local opcional; no lo instala ni lo inicia. Consulta `/memory` y la [guía de memoria](verifiable-memory.md).

## Deshacer la configuración

| Cambio | Cómo revertirlo sin perder otros ajustes |
|---|---|
| Proveedor o modelo | Elige de nuevo con `/provider`, `/model` y, si corresponde, `/effort`. |
| Clave guardada | Quita solo la entrada correspondiente del servicio `aether-radar` en el Administrador de credenciales de Windows o en el gestor de secretos de tu sesión Linux. Comprueba también si está definida la variable del motor. |
| Variable de entorno | Retírala de la sesión o del lugar donde la definiste. Abre una terminal nueva y comprueba `/setup`. |
| Raíz o permiso de lanzamiento | `/roots remove <ruta>` o `/folders forget <carpeta>`, según lo concedido. No borran tus proyectos. |
| Hooks y barra de Claude | Compara el archivo con la copia de seguridad. Quita las entradas de Aether o restaura la copia si no hay otros cambios que conservar. |
| Barra de AGY | Usa `aether agy-quota uninstall` antes de retirar el ejecutable. |

**Si el radar sigue vacío**, distingue un proveedor sin sesión de un observador sin eventos. Comprueba el origen del agente, el puerto local `47821` y si hay un observador de otra versión. Para reiniciar el observador compartido, avisa primero a quien use ese estado, sal de la TUI, ejecuta `aether stop` y abre Aether de nuevo.

[Implementación del asistente de configuración](../src-tauri/src/setup.rs) · [Detección](../src-tauri/src/setup/diagnosis.rs) · [Fusión de Claude](../src-tauri/src/setup/claude.rs) · [Integración AGY](../src-tauri/src/setup/agy.rs) · [Índice](README.md)
