# Observar mensajes sin guardar la conversación

**Solo para los ensayos externos 1 y 2.** `observe.mjs` es un segundo proceso Node que escucha una copia de los mensajes. No arranca ejecutores, no envía indicaciones al modelo, no contesta preguntas y no contacta con el proveedor. No registra archivos. La entrada es privada y solo circula por memoria; la salida contiene contadores e indicadores booleanos. Usa exclusivamente los casos sintéticos del [laboratorio](README.md).

## Uso supervisado en Windows

Las instrucciones de aislamiento, versiones y plazos de [Gentle](gentle/README.md) y [los otros CLI](drivers/README.md) siguen vigentes. Este camino sustituye la copia de mensajes y la lectura línea a línea, **no** los controles del operador. Usa PowerShell 7.4+ sin perfil, sin transcripción y con un `node` de confianza ya verificado en el PATH. No cambies la política de ejecución si bloquea los scripts.

1. Ejecuta primero las pruebas sintéticas indicadas en el [inicio del kit](README.md). En una controladora nueva por canal, carga las funciones e inicia **solo** el observador. Al cerrar el caso se pierde la memoria de ese observador.

   ```powershell
   $ErrorActionPreference = 'Stop'
   $Lab = 'C:\Lab\overnight-lab'
   . "$Lab/observe.ps1"
   $watch = Start-LabObserver exec # o claude, codex, agy, gentle
   ```

2. El operador abre `$p` siguiendo «Abrir un canal manual sin PTY» de la [guía de Windows](drivers/README.md). Requiere el ejecutable nativo de confianza del proveedor, las tres tuberías redirigidas y el drenaje separado de stderr. En Gentle, usa una controladora por A y B con sus respectivas carpetas, `GENTLE_SHELL_HOME` y `GENTLE_SHELL_INTERACTIVE_HOST` como en [la guía](gentle/README.md) (`GENTLE_SHELL_INTERACTIVE_HOST=1`), `$Exe` apuntando al launcher completo y `$A = @('--isolated','--mode','rpc')`. Si el launcher no admite este inicio directo, conserva el procedimiento manual sin atribuirle captura automática. No sustituyas Gentle por Pi.
3. Genera **una** línea desde el caso actual, inspecciónala y envíala personalmente al canal correcto. Después registra esa misma cadena en el observador. No la pases en argumentos de línea de comandos ni en el historial. Ejemplo de primer turno en `exec`, con `$Word` del procedimiento de Windows:

   ```powershell
   $step = 'first'
   $line = node "$Lab/drivers/frame.mjs" exec $step $Word
   if ($LASTEXITCODE -or $line -isnot [string]) { throw 'No enviar' }
   $line # Solo inspección efímera de esta petición sintética
   ```

   ```powershell
   $p.StandardInput.WriteLine($line)
   $p.StandardInput.Close() # Solo exec y Claude; omite en RPC
   $sent = Add-LabRecord $watch @{step=$step; wire=$line}
   if ($sent.abnormal) { throw 'Detener y reconciliar' }
   ```

   Para Claude, y para `exec` al reanudar, añade `session=$Sid` en la tabla de `Add-LabRecord`. En app-server y ACP, registra también cada saludo, apertura, carga e interrupción por su verbo. En Gentle usa, por ejemplo, `$step = 'get_state'` y `$line = node "$Lab/gentle/line.mjs" A1 $step` en lugar de `frame.mjs`. Exige también salida 0 y una sola cadena. Usa un ID nuevo creciente por orden (`A2`, `A3`… o `B1`, `B2`…). Para órdenes con argumento usa por ejemplo `$step = 'apply_profile'` y `$line = node "$Lab/gentle/line.mjs" A4 "apply_profile lab-a"`. La herramienta solo genera mensajes preparados, nunca confirmaciones.
4. Lee hasta un punto concreto sin imprimir el contenido. Ejemplo `exec` para capturar el ID inicial y después drenar hasta EOF:

   ```powershell
   $reply = $null
   $head = Read-LabEvents $watch $p -Until { param($e) $e.type -eq 'thread.started' } -Last ([ref]$reply)
   if ($head.abnormal -or !$head.signals.identity -or !$reply.thread_id) { throw 'Sin identidad' }
   $Sid = $reply.thread_id
   $reply = $null
   $final = Read-LabEvents $watch $p -Seconds 30
   $final | ConvertTo-Json -Depth 4
   ```

   Sin `-Until` se lee hasta cierre, permiso, bloqueo nuevo o incidencia. Con `-Until` usa **solo predicados locales de confianza**, nunca código del agente. Para un `session/new` de AGY usa `{ param($e) $e.id -eq 2 }` y conserva `$reply.result.sessionId` con `-Last`. Para Gentle puedes parar tras `agent_settled` con `{ param($e) $e.type -eq 'agent_settled' }` y después enviar un `get_state` nuevo. Para una respuesta doble de Desktop comprueba ambos mensajes según la guía, no solo el primer acuse. `-Last` es opcional: solo para examinar en memoria el evento de parada, **nunca para guardar o imprimir**.
5. Antes de cualquier envío nuevo comprueba la señal y el motivo real de parada. El lector también se detiene ante la primera señal `permission` o `blocked` aunque no coincida con el predicado. Detén el trabajo ante una pregunta o incidencia y sigue la guía de cancelación, sin contestar. Un resultado `open=true` no es EOF. Drena el resto después de una parada prevista. Si el CLI está en espera de más entradas RPC, usa predicados y cierra su stdin solo al terminar. El lector queda ligado al mismo objeto `$p` desde la primera lectura. Rechaza cambiar de proceso aunque el anterior ya no esté activo: solo libera el canal al observar EOF, confirmar la salida y registrar el código. **No** añade un cierre por una interrupción de la controladora.
6. `-Seconds` limita cada lectura agrupada (30 por defecto, 180 máximo y 30 sin línea); ajústalo al tiempo restante del turno. Tras un error de lectura no intentes leer ni enviar de nuevo. Si la guía pide reabrir el mismo caso con el mismo ID, conserva `$watch` y cambia solo `$p`. Cierra el observador **una sola vez** con `$code = Stop-LabObserver $watch` y registra el código. Esta función no termina el agente. Si el observador Node propio no sale en cinco segundos, solicita su terminación, espera como máximo dos segundos más y notifica el cierre fallido. No actúa sobre procesos ajenos ni sus descendientes. Si cae la controladora, falta la evidencia final: reconcilia por identidad, no reconstruyas un éxito.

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
| Claude, Codex y AGY | `identity`: identidad inicial; `first`: mensaje y fin correctos; `continuation`: además recuerda la palabra. `blocked` reconoce el marcador de decisión pendiente, no demuestra que se haya respetado. `permission` observa una petición nativa. `loaded` distingue la carga RPC del historial de una respuesta nueva. `recovered` exige cierre observado del proceso anterior, identidad, respuesta nueva con `RECUPERADO` y la palabra original. En ACP y app-server exige además una carga correcta en el nuevo canal, posterior al bloqueo si lo hubo. Es evidencia de reapertura normal, **no** resuelve la caída. |
| Codex app-server / AGY | `cancelled`: interrupción del turno y acuse de Codex, o fin cancelado de la solicitud original de ACP. En Claude y exec una terminación forzada requiere evidencia externa. |

El observador no determina quién escribió un archivo, el modelo realmente utilizado, la ausencia de procesos o la independencia del crítico. Para ello sigue los controles de las guías y completa el [acta](acta.md). Si se pierde el observador no recrees sus conclusiones con una segunda ejecución.
