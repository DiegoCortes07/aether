# Herramientas nativas de AETHER por MCP

Con `/native on`, un turno del chat que responde Claude Code (CLI) deja de escribir las llamadas a herramientas en el sobre JSON y las hace como llamadas nativas a un servidor MCP que corre dentro de AETHER. Está **apagado por defecto**.

## Qué cambia: el transporte

- Antes (sobre JSON): el modelo escribe `{"say": ..., "calls": [...]}`, AETHER ejecuta las llamadas y vuelve a preguntar, paso a paso.
- Ahora (nativo): `aether-tui --mcp-bridge` retransmite entre el CLI y el motor por el IPC autenticado que ya existe; el modelo llama a las herramientas él mismo y responde en prosa. Cada turno usa su propio puente y su propio token, que se liberan al terminar.
- El primer mensaje lleva lo mismo que el sobre: historial, mundo y las lecturas que el prefetch ya hizo; sus fuentes salen en el pie «Fuentes consultadas» de la respuesta.
- `offer_options` y `propose_tasks` son dos herramientas sin efectos (las opciones y los pasos que el usuario ve).
- Los límites del bucle de pasos pasan a ser el número de turnos del modelo (el motor los cuenta) y un tiempo máximo de 180 s por turno.

## Qué NO cambia

- **Toda herramienta pasa por la misma compuerta** (`dispatch_call`): modo plan, política, mediación, confirmaciones y registro de auditoría. Nada de esto viaja por MCP ni se decide en el modelo.
- **Las confirmaciones y `AUTORIZO PELIGRO` las escribes tú en el chat.** Una llamada que actúa sigue creando la tarjeta de confirmación y termina el turno; tu «sí», o la frase exacta de un peligro máximo, lo maneja la ruta de confirmación de siempre. El modelo nunca puede aportarlos.
- **Modo plan**: la lista de herramientas se arma por turno y, en modo plan, solo trae las de lectura; si el modo cambia durante el turno, la lista se actualiza en la siguiente llamada. Y `dispatch_call` sigue rechazando todo lo demás.
- **Auditoría**: `action_audit_log` no cambia de lugar. Cada fila lleva ahora la columna `transport` (`envelope` o `mcp`): las acciones hechas por una llamada nativa (y su confirmación posterior) dicen `mcp`; lo que haces con comandos, `envelope`. Cada turno nativo deja además una fila `mcp_bridge_session` (motor, modelo, huella del token; nunca el token). Cambiar el interruptor deja una fila `native_tools` con transporte `envelope`.
- **Uso y presupuestos**: un turno nativo deja una fila en el ledger de uso (fuente `aether_chat`), así que cuenta en `/cost` y en los topes de `/budget`.

## Cómo activarlo

```
/native          estado: si está activado y qué motores tienen herramientas nativas
/native on       activar (desde el siguiente turno)
/native off      volver al sobre JSON
```

Además de `on` y `off`, el comando acepta los alias del analizador: `si`, `sí`, `activar` (activan) y `no`, `desactivar` (desactivan).

El ajuste se guarda; sobrevive a reiniciar. `/native` sin argumento dice si está activado, que por ahora solo Claude Code (CLI) tiene herramientas nativas y que los demás motores siguen con el sobre JSON.

## Límites

- Solo el motor **Claude Code (CLI)** elegido de forma explícita en `/provider` (con `auto` el turno sigue por el sobre). DeepSeek, AGY, OpenAI y las APIs siguen con el sobre JSON.
- **El sobre sigue de respaldo.** Se queda en el sobre, sin cambios: los turnos de continuación, la continuación de una verificación fallida, una petición explícita de investigar en la web (su tarjeta de confirmación la abre el bucle del sobre) y las preguntas que el prefetch ya responde en una sola llamada. Si el CLI falla **antes de cualquier llamada a herramienta**, el turno se responde por el sobre con los mismos datos; si ya hubo una llamada, no se repite nada y el error se dice en palabras. Detener el turno, el tiempo agotado y el límite de turnos nunca pasan al sobre. Un turno que cae al sobre deja igualmente su fila `mcp_bridge_session` en la auditoría, y el texto que ya se transmitió antes de caer no se retira.
- Una petición de investigar en la web redactada con soltura («¿Puedes averiguar qué cambió en Node.js?») conserva su tarjeta: en el primer paso, sin prefetch y fuera del modo plan, el modelo ve la herramienta `web_research_intent` (sin argumentos). Solo vale como la primera llamada del turno; la pregunta se arma con el texto que escribió el usuario (el modelo no aporta consulta) y el turno termina en ella, sin cola pendiente. `web_search` sigue rechazada.
- El CLI instalado (`claude` 2.1.x) **no tiene `--max-turns`**: el motor cuenta los turnos del modelo en la salida y detiene el CLI al pasar el límite.
- No hay avisos de progreso, recordatorios ni reintentos de formato del bucle del sobre: el turno lo acotan el límite de turnos y el tiempo máximo.
- El uso de la tarjeta en memoria de `/usage` (por proveedor) aún no cuenta los turnos nativos; el ledger de `/cost` y `/budget` sí.

## Volver atrás

`/native off`. El camino del sobre JSON no cambió: con el ajuste apagado el turno, el prompt y las pruebas del sobre son los de siempre.
