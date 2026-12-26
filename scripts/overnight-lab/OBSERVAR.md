# Observar mensajes sin guardar la conversación

**Solo para los ensayos externos 1 y 2.** `observe.mjs` es un segundo proceso Node que escucha una copia de los mensajes. No arranca ejecutores, no envía indicaciones al modelo, no contesta preguntas y no contacta con el proveedor. No registra archivos. La entrada es privada y solo circula por memoria; la salida contiene contadores e indicadores booleanos. Usa exclusivamente los casos sintéticos del [laboratorio](README.md).

## Contrato del observador

Inicia un observador por caso y por canal (`gentle`, `claude`, `codex`, `exec` o `agy`). No lo reinicies entre turnos del mismo caso: conserva en memoria la identidad inicial y la palabra de control. Nunca mezcles A y B. Para cada apertura del ejecutor, envía al observador, en orden:

| Momento | Registro por stdin | Ejemplo de contenido |
| --- | --- | --- |
| Al enviar una orden | `step`, `wire`, opcionalmente `session` | `step` es el verbo del generador (`first`, `next`, `apply_profile`…). `wire` es la cadena exacta enviada, sin salto final. En Claude añade el ID previsto a `session`; en exec añádelo al reanudar. |
| Por cada línea de stdout del ejecutor | `incoming` | Cadena con el JSON completo, no el objeto ya interpretado. No envíes stderr ni filtres las líneas. |
| Al llegar a EOF y comprobar la salida del proceso | `exit` | Número entero observado. No inventes un 0 al perder contacto. |

Un objeto JSON por línea UTF-8, LF o CRLF. Límite de 4 MiB por registro incluido el envoltorio, 64 MiB y 10 000 registros por caso. **No guardes ni reproduzcas el flujo de entrada.** Por ejemplo, este envío sintético es una consulta de estado, no una sesión real:

```json
{"step":"get_state","wire":"{\"id\":\"A1\",\"type\":\"get_state\"}"}
```

Lee una respuesta por registro. `sent`, `received` y `exits` son acumulados. `open` solo indica que hay mensajes posteriores al último cierre informado; no comprueba procesos vivos. `abnormal` conserva cualquier incidencia del protocolo, salida distinta de cero, cierre con `pending` o proceso sin intercambio en ambos sentidos. `signals` separa observaciones puntuales. **No hay un campo de aprobación.** Un bloqueo o una cancelación pueden ser el resultado esperado de una prueba negativa.

Al cerrar stdin del observador:

| Código | Significado |
| --- | --- |
| 0 | Captura cerrada sin incidencias detectadas. Puede faltar una prueba de identidad, entrega o cancelación. |
| 1 | Uso, formato, entrada truncada o límite inválido. Detén el ensayo y conserva solo el diagnóstico. |
| 2 | Sin registros, canal abierto al perder contacto o incidencia observada. Reconciliar antes de cualquier otra operación. |

## Interpretar las señales

Solo cuentan dentro de la misma sesión y en ausencia de contradicciones. `incident` congela las observaciones: los resultados tardíos no reparan una sesión equivocada. `pending` indica que queda un acuse, turno o cierre de hijo observado sin resolver, **no** que se conozcan todos los procesos del sistema.

| Canal | Qué comparar con la observación externa |
| --- | --- |
| Gentle · identidad | `identity`: ID y archivo de sesión; `profileApplied`: doble respuesta y evento; `profileBound`: lectura posterior del perfil ligado. Compara además `get_state` y la auditoría del catálogo. |
| Gentle · turnos | `first` y `continuation`: fin del turno y lectura nueva en reposo; `recalled`: palabra correcta en la respuesta final. `childCompleted` requiere observar al hijo activo antes de verlo terminado. |
| Gentle · aislamiento y parada | `foreignRejected`: no se pudo leer un hijo desconocido (comprueba su existencia en la otra sesión). `blocked`: selector esperado. `parentAborted`, `childCancelled`, `cancelled` (ambos y acuse del aborto), `cancellationListed` (confirmación en la lista). Una cancelación de rescate no prueba propagación. |
| Claude, Codex y AGY | `identity`: identidad inicial; `first`: mensaje y fin correctos; `continuation`: además recuerda la palabra. `blocked` reconoce el marcador de decisión pendiente, no demuestra que se haya respetado. `permission` observa una petición nativa. `loaded` distingue la carga RPC del historial de una respuesta nueva. `recovered` reconoce la reapertura normal y el recuerdo, **no** resuelve la caída. |
| Codex app-server / AGY | `cancelled`: interrupción del turno y acuse de Codex, o fin cancelado de la solicitud original de ACP. En Claude y exec una terminación forzada requiere evidencia externa. |

El observador no determina quién escribió un archivo, el modelo realmente utilizado, la ausencia de procesos o la independencia del crítico. Para ello sigue los controles de las guías y completa el [acta](acta.md). Si se pierde el observador no recrees sus conclusiones con una segunda ejecución.
