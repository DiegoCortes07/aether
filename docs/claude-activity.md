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
