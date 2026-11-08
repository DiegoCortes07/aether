# Actividad de Claude Code: resumen de hooks

Aether observa pasivamente los hooks HTTP existentes y resume sus argumentos y resultados; no es un historial completo ni confirma que se haya escrito un archivo. No instala hooks ni cambia la configuración de Claude.

## Qué entrega el adaptador

| Fuente | Evento | Contenido con captura activada |
|---|---|---|
| `PreToolUse` | `tool.start` | `tool_input` resumido en texto; detalle de una línea hasta 160 caracteres. |
| `PostToolUse` | `tool.end` | `tool_response` resumido; se conservan estado y duración cuando están disponibles. |
| `PostToolUseFailure` | `tool.end` | `error` resumido y estado de error. |

Los cuerpos string, objeto y array se limitan a 4000 caracteres Unicode; objetos y arrays se serializan como JSON, posiblemente truncado. Se excluyen bloques de pensamiento e imagen y claves opacas de imagen/firma conocidas; el filtrado de secretos sigue siendo de mejor esfuerzo y no garantiza eliminar todos los secretos. Con captura desactivada no se emiten detalle ni cuerpos de herramienta; se conservan metadatos como herramienta, correlación, actor y estado.

`file_path` y `notebook_path` pueden aportar una ruta solicitada; una petición no demuestra una escritura exitosa. No se deducen rutas de comandos shell. El lector JSONL existente solo emite texto de asistente: no se duplican herramientas desde esa fuente.

## Evidencia y límites

- **Datos reales previos, aportados por el padre:** los 11 tipos de hook estaban configurados hacia el colector local y 35 transcripciones hijas contenían herramientas/resultados. Eso no demuestra entrega nueva en vivo ni que todos los campos se reciban siempre.
- **Fixtures sintéticos:** 23 pruebas del adaptador pasaron, incluidas captura desactivada, formas de respuesta, límites Unicode y conservación de `data/model/provider/headers` benignos. Verificación independiente: 25 tests y typecheck; se retuvo una regresión pública de filtrado y límite. No son aceptación con hooks reales.
- **Suite de integración del repositorio:** 480 tests Rust pasaron (dos ignorados), interfaz 301 pasados/12 omitidos y release compilado. Se corrigió únicamente un helper de temporales de tests Pi que colisionaba por timestamp; los UUID únicos evitan pisar fixtures, sin modificar el lector de producción.
- **Sin probar:** entrega de un turno real nuevo y cobertura histórica completa. El Hilo es un resumen acotado, no la fuente retenida completa; el acceso histórico común para agentes no Pi queda pendiente en T6. Si falta información, es «sin datos», no cero.

Los logs de herramientas tampoco equivalen al buffer de una terminal externa ni otorgan control de ella. Véase `docs/adapters.md` para la matriz y sus límites.

## Sesiones de Claude lanzadas por Gentle Shell

Gentle Shell ejecuta Claude Code mediante el Agent SDK (un proceso por turno del orquestador y por subagente) y cada proceso dispara los mismos hooks globales. Gentle Shell ya aparece en Aether por su propia vía (`source = gentle-shell`), así que esos procesos serían un agente Claude duplicado.

- **Clasificación:** el colector lee un tramo acotado del inicio de la transcripción (solo si está dentro de la raíz permitida: primeros 64 KiB / 50 líneas) y toma el primer `entrypoint`. `sdk-…` es una sesión SDK; `cli` (o cualquier valor que no empiece por `sdk-`) es interactiva. Sin archivo o sin `entrypoint` todavía (los primeros registros son `queue-operation`) la sesión es desconocida. El resultado se guarda por `session_id` en un mapa acotado.
- **Regla de Gentle Shell:** una sesión SDK pertenece a Gentle Shell cuando hay una sesión de Gentle Shell viva (evento con `source = gentle-shell`, visto en las últimas 2 h) en el mismo proyecto (cwd, sin distinguir mayúsculas ni separadores en Windows). Entonces no se emite ninguno de sus eventos de hook y no se sigue su transcripción. Si una sesión SDK se siguió como nativa porque Gentle Shell aún no estaba viva en su cwd y un hook posterior descubre que es el proceso SDK de Gentle Shell, deja de seguirse su transcripción y no se emite nada más de ella (las interactivas nunca se dejan de seguir). Las sesiones SDK sin esa coincidencia y todas las interactivas conservan el comportamiento de siempre.
- **Espera acotada:** mientras la sesión es desconocida (y hay una sesión de Gentle Shell en su cwd), sus eventos se retienen en orden: hasta 64 por sesión y 32 sesiones. Se vuelve a comprobar en cada hook; al clasificarse se liberan (interactiva o SDK sin coincidencia, con seguimiento de la transcripción) o se descartan (Gentle Shell). Si siguen sin clasificar tras 10 s (el colector lo comprueba cada segundo, aunque no llegue ninguna petición), o si un búfer se llena, se liberan como nativos para no perder eventos de una sesión interactiva.
- **Límite:** las filas ya guardadas antes de este cambio no se migran.
