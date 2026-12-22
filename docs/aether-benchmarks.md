# Benchmarks de respuestas

`/benchmarks` compara cómo responden los modelos que usas en AETHER: cuánto tardan, cuánto dicen, cuántos tokens gastan y qué cuestan. Son **tus** respuestas medidas en este equipo, no clasificaciones públicas ni la cuota del proveedor.

## Consultar

```text
/benchmarks [modelos|agentes|proveedores] [24h|7d|30d|todo] [filtro]
```

Sin argumentos compara por modelo los últimos 30 días. Las palabras van en cualquier orden; vale cualquier número de horas o días (`12h`, `90d`).

| Ejemplo | Qué muestra |
|---|---|
| `/benchmarks` | Los modelos de los últimos 30 días. |
| `/benchmarks agentes 7d` | Claude Code, Codex, Gentle Shell, OpenCode y Antigravity en la última semana. |
| `/benchmarks proveedores todo` | Anthropic, OpenAI, Google… desde el principio. |
| `/benchmarks modelos codex` | Los modelos usados desde Codex. |
| `/benchmarks tienda` | Lo respondido en el proyecto o la misión cuyo nombre contiene «tienda». |

El chat de AETHER y los agentes salen en tablas separadas: una respuesta del chat dura segundos y el turno de un agente puede durar una hora.

## Qué significa cada columna

Cada cifra es la **mediana por respuesta** de las que terminaron bien. Una raya (—) indica que nadie informó ese dato; nunca se sustituye por 0.

| Columna | Significado |
|---|---|
| respuestas / fallos | Respuestas medidas, y cuántas terminaron en error. |
| primera | Desde tu mensaje hasta el primer texto en el chat, o hasta el primer bloque completo de un agente (texto, razonamiento visible o herramienta). |
| total | Desde tu mensaje hasta el final. En un agente incluye sus herramientas y tus confirmaciones. |
| coste | Dólares por respuesta. Con `≈` es la tarifa pública equivalente o la estimación del propio programa, no un cobro. |
| entrada / salida | Tokens de todas las llamadas de la respuesta. La entrada incluye lo leído de caché. |
| caché | Parte de la entrada leída de caché. |
| palabras / formato | Tamaño del mensaje final, y sus títulos, elementos de lista, bloques de código y tablas. |

`★` marca el menor tiempo o coste de su tabla, solo entre grupos con al menos 3 respuestas correctas. Más palabras no significa mejor respuesta: AETHER mide el tamaño, no juzga la calidad.

## De dónde sale cada dato

| Programa | Tokens | Tiempos | Coste |
|---|---|---|---|
| Chat de AETHER | Lo que informa el motor | Medidos por AETHER | Tarifa del motor si usa clave API; tarifa equivalente si es una suscripción |
| Claude Code | Su transcripción | Mensaje y fin del turno | Tarifa equivalente |
| Codex | Su registro de sesión | Inicio del turno y duración que registra Codex | Tarifa equivalente |
| Gentle Shell y OpenCode | Su sesión | Mensaje y fin del turno | El que calcula el programa; si no, tarifa equivalente |
| Antigravity | Su transcripción | Hora en que AETHER lee cada paso, con medio segundo de margen | Tarifa equivalente si el modelo está en la tabla |

- DeepSeek se calcula con su tarifa de hora punta: es un máximo.
- Un modelo sin precio conocido no tiene coste.
- Si AETHER se abre con un turno ya empezado, o el agente sigue por su cuenta tras una notificación, esa respuesta queda sin tiempos.
- Un turno que falla cuenta como fallo desde que el programa avisa. Si el programa reintenta y responde, es una sola respuesta correcta. En Antigravity, un paso fallido solo cuenta si después no hay respuesta.
- Un subagente de Claude Code solo tiene fila propia si los hooks de AETHER están instalados: sin ellos nadie avisa de su final.
- Se mide desde esta versión: el historial anterior no se importa, salvo las sesiones recientes que AETHER relee al abrirse.

## Qué se guarda

Una fila por respuesta en la base local de AETHER: nombres (programa, motor, proveedor, modelo, esfuerzo, proyecto, misión y sesión), tiempos, contadores y coste. **Nunca se guardan mensajes, respuestas ni claves**, y nada sale del equipo.

Se conservan las 50 000 respuestas más recientes. Borrar la memoria no las elimina; eliminar un agente borra las suyas. Los [topes de `/budget`](aether-tui-commands.md#presupuestos-y-avisos) y el informe `/usage` usan sus propios datos y no cambian.

## Código fuente relacionado

- [Tabla, turnos y comparación](../src-tauri/src/persistence/response_benchmarks.rs)
- [Lectura de cada programa](../src-tauri/src/measure.rs)
- [Turno del chat](../src-tauri/src/aether/benchmark.rs)
- [Comando](../src-tauri/src/tui/chat/panel/benchmarks.rs) y [tarjeta](../src-tauri/src/tui/chat/benchmark_card.rs)

[Índice de documentación](README.md)
