# Revisión de los chats de Aether · 25 de diciembre de 2026

**Conclusión: Aether habla más de su propio funcionamiento que de lo que se le pregunta.** De cada 100 mensajes que escribe, unos 36 son respuestas. El resto son avisos, tarjetas y resultados sueltos. Y de cada 100 mensajes del usuario, 27 son solo un permiso («sí», «no» o `AUTORIZO PELIGRO`).

Lo que más mejoraría la experiencia, en este orden:

1. Dejar cada misión en **una sola tarjeta que se actualiza**, en vez de tres o cuatro mensajes.
2. **Avisar cuando la misión termina de verdad**. Hoy la vigilancia acaba tras dos minutos de silencio.
3. **Pedir un permiso por encargo**, no uno por agente, y reservar la frase larga para lo irreversible.
4. **Arreglar lo que Aether recuerda del chat**: hoy guarda como objetivo el primer mensaje y no lo cambia.

> **Actualización, mismo día:** las trece mejoras se implementaron en esta rama. El detalle está en [Qué se implementó](#qué-se-implementó). El resto del informe describe Aether como estaba antes.

## Qué se revisó

- Los 28 chats guardados, del 8 al 25 de diciembre: 2.754 mensajes. También el registro de herramientas, el de consumo y la memoria de cada chat.
- Todo se leyó sobre una copia de la base. Los chats originales no se tocaron.
- Los turnos muy largos se leyeron recortados por el centro. Las medidas sí usan el texto completo.
- Siete chats del 20 y 21 de diciembre son sobre todo pruebas dirigidas. Se leyeron, pero **las cifras de mensajes, permisos y avisos los excluyen**: quedan 21 chats, 1.585 mensajes de Aether y 1.044 del usuario.
- El código citado es el de `main` en `d74055ee`.

`#4451` es el número del mensaje en la tabla `aether_conversation_turns`. Las citas son literales; se omiten los nombres de proyectos privados.

## Prioridades

| # | Mejora | Evidencia principal | Tamaño |
|---|---|---|---|
| 1 | Una tarjeta viva por misión | 86 de 110 lanzamientos dejan 3 mensajes | Medio |
| 2 | Avisar del final real | 80 avisos de silencio; ninguno tuvo otro después | Medio |
| 3 | Un permiso por encargo | 287 mensajes son solo permisos | Medio |
| 4 | Memoria del chat que sirva | Objetivo sin actualizar en 10 de 11 chats | Medio |
| 5 | Terminar siempre con una respuesta | 18 mensajes repetidos por el usuario | Medio |
| 6 | No imprimir la respuesta dos veces | 5 respuestas dobles | Pequeño |
| 7 | Revisión independiente en una línea | 1 de 17 mensajes, sin recortes | Pequeño |
| 8 | Una espera es una sola línea | Confirmado en el código | Pequeño |
| 9 | Leer la carpeta de la que se habla | 56 lecturas rechazadas en 4 días | Medio |
| 10 | Que Engram reconozca el proyecto | 68 de 68 consultas fallidas | Pequeño |
| 11 | Datos y textos erróneos | Caché de hasta 6.950.074 % | Pequeño |
| 12 | Textos cortados sin avisar | 6 botones y 3 mensajes | Pequeño |
| 13 | Respuestas de estado más cortas | Mediana de 1.890 caracteres | Pequeño |

Si solo se hace una tanda, conviene empezar por 1, 2 y 3. Las mejoras 6, 7, 8 y 11 son baratas y se notan enseguida.

## Los cuatro problemas de fondo

### 1. Cada misión llena el chat de mensajes

**Qué pasa.** Lanzar un agente deja tres mensajes: «Hecho. Creé el worktree…», «Ya le pasé la tarea…» y «Modelo efectivo de la sesión…». Con cinco agentes, el chat se convierte en una lista de avisos cruzados (#4359–#4385). Al final llega otro de unos 1.000 caracteres con archivos, hashes, rutas y advertencias.

**Evidencia.**
- 550 de los 1.585 mensajes de Aether son avisos de misiones o de integraciones.
- #4451: «La misión cambió 486 archivos», con ocho rutas completas y «478 más».
- #4455 dice «76 archivos» y luego nombra ocho y «79 más»: las dos cuentas no cuadran.
- El usuario, #4500: «puedes ver lo que esta mal en todo esto? la saturacion de informacion?». Ya lo había dicho en #2471 y #2519.

**En el código.** Ya existe una tarjeta de misión con fase, modelo, archivos y commits (`tui/chat/mission_card.rs`). Solo sustituye al primer mensaje; los otros dos se escriben igual.

**Propuesta.**
- Que la entrega y el modelo actualicen la tarjeta, sin mensaje propio. Hablar solo si algo falla o el modelo no es el aprobado.
- Aviso final de una o dos líneas: qué se hizo, si está listo y qué necesita del usuario. El resto, plegado.
- Quitar las frases defensivas fijas, como «no confirma trabajo ni tarea completada».

**Se nota si** lanzar cinco agentes deja cinco tarjetas y ningún mensaje más.

### 2. «Terminó» y «se quedó callado» son lo mismo para Aether

**Qué pasa.** Si la terminal calla dos minutos, Aether manda el aviso final y deja de vigilar. Un agente que está pensando o compilando también calla.

**Evidencia.**
- 80 avisos de silencio, y **ninguno** tuvo después otro aviso de esa misión.
- #4280 (17:03) anunció silencio con cambios sin guardar. El agente siguió hasta las 17:23 y el usuario lo supo al preguntar, a las 17:59 (#4281).
- #4354 (20:19) dio por callada una misión con 8 cambios sin commitear. Sus commits llegaron a las 23:36, sin aviso.
- El usuario hizo unas 95 preguntas del tipo «como van los agentes?».

**En el código.** `idle_ms: 120_000` en `aether/dispatch/watch.rs`; `aether/dispatch/tools.rs` sale del bucle al primer silencio. El límite total es de cuatro horas, y las misiones nocturnas lo agotan.

**Ya hecho en parte.** `32bacaa6` avisa cuando una sesión *cerrada* dejó trabajo a medias. No cubre la que calla y luego continúa.

**Propuesta.**
- Tratar el silencio como una pausa: cambia la tarjeta, no escribe nada y sigue vigilando.
- Dar por terminada la misión cuando el agente lo declara, cierra o deja el árbol limpio y en calma más tiempo.
- Enviar entonces un único aviso.

### 3. Demasiados permisos para una sola intención

**Qué pasa.** Se pide permiso por cada agente y cada repositorio, aunque el usuario acabe de dar la orden completa.

**Evidencia.**
- 287 de 1.044 mensajes del usuario son solo permisos. En 79 tuvo que escribir `AUTORIZO PELIGRO`.
- 52 de esas 79 veces fue para lanzar un agente que él mismo había pedido.
- #4358–#4379: cinco agentes pedidos en un mensaje, cinco veces la frase.
- #2918–#2941: «Siguiente encargo (5 de 8)»; borrar los agentes exigió confirmar uno por uno.
- El usuario, #4173: «que aether no me pida permiso para TODO».

**En el código.** `assistant/policy.rs` marca como peligroso cualquier encargo que contenga `://`, «publicar», «publica» o «desplegar». Se analiza el encargo entero, también el mensaje original del usuario (`aether/autonomy_tools.rs`, línea 227): si él pega un enlace, basta para pedir la frase. Un encargo se bloqueó del todo por juntar «contrasena» y «publica» (#4325), y «claves» en el sentido de «ideas clave» también disparó el aviso (#4112).

**Ya hecho en parte.** Integrar varios proyectos ya va con una sola aprobación (`e6d69093`, `3597076f`), y las tarjetas ya no caducan (`d7aea332`). Los lanzamientos siguen de uno en uno.

**Propuesta.**
- Una tarjeta para toda la tanda: lista de agentes, modelo común y un «sí».
- Para lanzar un agente en una rama aislada basta «sí», aunque el texto lleve enlaces. La frase queda para subir, publicar, borrar o tocar credenciales.
- Mostrar en el chat el motivo exacto cuando se pida la frase. Hoy el mensaje guardado solo dice «Elige el modelo y el esfuerzo».

Esto cambia una protección: el usuario lo pidió expresamente después de leer este informe.

### 4. Aether no retiene de qué trata el chat

**Qué pasa.** Cuando el chat se alarga, los mensajes viejos se sustituyen por un resumen automático. Ese resumen es pobre.

**Evidencia.**
- En 10 de los 11 chats con resumen, el «objetivo» es el primer mensaje, sin cambios. En cuatro de ellos es «mata todos los agentes».
- El chat actual sigue teniendo como objetivo la primera pregunta del día 24, más de 80 mensajes del usuario después.
- Entre las «decisiones» guardadas hay un paréntesis suelto: `)`.
- Los **hechos fijados están vacíos en los 28 chats**. Por eso el separador siempre dice «Hechos fijados · sin datos».
- Consecuencias: #4016 anuncia un envío que no hace; #4338, «cual fue el motivo por el que te olvidaste del ultimo agente?».

**En el código.** `aether/context/work_state.rs` (línea 289) fija el objetivo una vez y solo lo cambia ante frases como «nuevo objetivo:». Fijar un hecho exige escribir `Fijar: …`, y nadie lo hizo.

**Propuesta.**
- Renovar el objetivo con cada orden sustancial, e ignorar saludos, permisos y órdenes de detener.
- Fijar solo lo que Aether sabe con certeza: proyecto en foco, misiones lanzadas y encargos pendientes.
- No mostrar «Hechos fijados» si no hay ninguno.

## Problemas concretos

### 5. La respuesta no llega

El usuario repitió el mismo mensaje seguido 18 veces, sin contar permisos ni pruebas.

- #4494–#4498: preguntó cómo había ido un agente. Recibió una petición de permiso y luego el resultado crudo de un comando de Git. Tuvo que insistir: «respondeme a la pregunta».
- #4204: «NO LE PASASTE NADA», porque el encargo llegó al agente a medias.
- #2305 y #2356: Aether hacía la primera parte del pedido y paraba.

**Propuesta.** Tras un permiso, continuar con la pregunta original. Ningún turno debería acabar en la salida de una herramienta.

### 6. Respuestas impresas dos veces

Cinco respuestas salen dos veces en el mismo mensaje: #2762, #4133, #4254, #4465 y #4493. Cuatro son del motor OpenCode con DeepSeek.

**Causa.** El modelo escribe la respuesta, ofrece los botones y vuelve a escribir la respuesta con unas palabras cambiadas. Aether juntaba los dos textos.

**Propuesta.** Quedarse con la última versión cuando las dos dicen lo mismo.

### 7. La revisión independiente estorba más de lo que ayuda

Aparece en 17 mensajes: 9 dicen que no se completó, 7 que vio solo parte de los cambios y uno no declara recortes. El informe, en inglés y de hasta 2.000 caracteres, aparece justo antes de la pregunta que hay que contestar (#3719, #4439, #4471). El usuario pidió «respondeme en espaniol» (#3170) y el siguiente volvió a salir en inglés (#3185).

**En el código.** `aether/direct/mission_review.rs` no pide idioma y corta los cambios a 32 KB.

**Propuesta.** Una línea en español con el veredicto y el número de hallazgos graves; el informe, plegado. Si solo pudo ver una parte, decirlo en esa misma línea.

### 8. Una espera aparece como varios pasos

Confirmado. Cada 10 segundos cambia el contador («10 s», «20 s»…) y `Strip::update` (`tui/chat/merge.rs`, línea 35) guarda cada cambio como un paso nuevo, hasta seis (#4449).

**Propuesta.** Sacar los segundos del texto o sustituir el último paso cuando solo cambia el tiempo. El turno único de compilación no es el fallo: compilar en paralelo agota la memoria de este equipo.

### 9. «No puedo leer esa carpeta»

Entre el 22 y el 25 de diciembre se rechazaron 56 lecturas por estar «fuera del destino de la pregunta». Para ver una imagen que había dejado un agente hicieron falta cuatro mensajes (#4458–#4464), y Aether se contradijo: primero que no podía y después que sí (#4461).

**Propuesta.** Si el usuario nombra una misión o un proyecto ya autorizado, cambiar el foco solo para esa lectura.

### 10. Engram nunca reconoce el proyecto

`memory_projects` consta como fallida 68 de 68 veces. Aether lee como máximo 50 proyectos, y en este equipo hay 132. Al quedar la lista incompleta, `aether/memory/projects.rs` nunca devuelve una coincidencia exacta. No confirmé por qué se anota como fallo y no como resultado parcial.

**Propuesta.** Buscar la carpeta en la lista completa y recortar solo lo que se muestra.

### 11. Datos y textos erróneos

- **Caché imposible:** al menos 28 avisos muestran más del 100 %, hasta «cache hit 6950074 %» (#3365). El registro supone que la entrada ya incluye la caché, pero las sesiones de Gentle Shell, Antigravity y OpenCode la cuentan aparte (`persistence/usage_ledger.rs`). El total de tokens también sale bajo.
- **Frase rota:** «voy a en C:/…» y «sin commitear.. ¿Lo hago?» (#4442, #4467). Sigue en `aether/worktree_tools.rs`, línea 126.
- **Falso final:** #4312 dice que el agente terminó sin cambios, cuando estaba parado en un aviso de actualización de Codex. El usuario: «el agente de codex no se habia iniciado» (#4313).

### 12. Textos cortados

- Seis veces el botón pulsado envió su texto cortado a 60 caracteres, como «Integrar las dos ramas de benchmarks en main, tras commitea…» (#4060). Aether tuvo que adivinar el resto (#4061).
- Tres mensajes pegados se cortaron a 24.000 caracteres, uno de ellos de 117.451 (#3030).

**Propuesta.** Que el botón envíe el texto completo aunque muestre uno corto. Avisar del corte antes de enviar y ofrecer guardarlo como archivo.

### 13. Respuestas de estado largas

Las respuestas a «como van?» tienen una mediana de 1.890 caracteres, y 15 de 92 pasan de 3.000. El usuario: «PERO RESUMEME EN POCAS PALABRAS» (#3436) y «explicame todo mas sencillo brooo» (#2661).

**Propuesta.** Una línea por agente (estado, qué falta, si te necesita) y el detalle solo si se pide.

## Los ejemplos que ya habías notado

| Ejemplo | Resultado |
|---|---|
| Espera de compilación repetida | Confirmado (mejora 8) |
| Informe de revisión en inglés | Confirmado (mejora 7) |
| Listas largas de archivos | Confirmado; también en los avisos de silencio (mejora 1) |
| «Hechos fijados · sin datos» | Confirmado: ocurre en todos los chats (mejora 4) |
| Respuestas duplicadas | Confirmado: cinco casos (mejora 6) |
| Contradicciones | Confirmado: #4459 y #4461 (mejora 9) |

El bloque «Fuentes consultadas» sale en 449 respuestas, pero la pantalla ya lo pliega en una línea. No es prioritario.

## Ya corregido en `main`

Estos fallos aparecen en los chats y tienen arreglo integrado. No comprobé el resultado en uso real: la mayoría entró la mañana del 25.

| Fallo | Arreglo |
|---|---|
| La búsqueda web acababa en «Envía un tema público breve» (#2859, #3869, #4277) | `0f3fc1b0` |
| Un encargo bloqueado hacía olvidar los siguientes (#4325–#4338) | `502bc564` |
| Integrar todo exigía un «sí» por rama y paraba ante un conflicto (#4438–#4482) | `3597076f`, `9179ce60` |
| Las confirmaciones caducaban al minuto (#2242) | `d7aea332` |
| Aviso falso «NO corre en lo aprobado» (#2262, #3318) | `0ecde241`; no reaparece desde el 18 de diciembre |

## Lo que funciona y conviene conservar

- **Reanudar una sesión con su conversación:** «que BENDICION esa funcionalidad de aether» (#4291).
- **Detener agentes con un solo «sí»** y un resultado claro: «perfecto, muchas gracias bro» (#2588).
- **Las explicaciones en lenguaje llano:** «lo hiciste super bien» (#1828).

## Límites de esta revisión

- Los chats guardan el texto, no la pantalla. Lo que se dice de la interfaz sale del código y de una captura de texto que pegó el usuario (#4500).
- Los recuentos por tipo usan patrones de texto; pueden variar en unas pocas unidades.
- Parte del chat del 19 de diciembre lo escribió otro agente en nombre del usuario. Sus quejas no se citan como suyas.
- El informe se escribió antes de cambiar código. Lo implementado se comprobó con pruebas automáticas y con conversaciones reales cortas en un proyecto de ejemplo, no con un uso de varios días.

## Qué se implementó

| # | Cómo queda |
|---|---|
| 1 | La entrega y el modelo van en la tarjeta. El aviso final ocupa una o dos líneas. |
| 2 | Una pausa no termina la vigilancia. Avisa al cerrar el agente su turno, y otra vez si después cambia el resultado. |
| 3 | Un «sí» lanza todos los agentes que lista la tarjeta. La frase larga queda para subir, publicar, borrar o credenciales. |
| 4 | El objetivo sigue a la última orden de trabajo. «Hechos fijados» solo aparece si hay alguno. |
| 5 | Tras un permiso, Aether retoma lo pedido y contesta. Si el motor falla, muestra lo que leyó. |
| 6 | La respuesta repetida se guarda y se muestra una vez. |
| 7 | La revisión independiente es una línea en español; el informe queda aparte. |
| 8 | Una espera es un solo paso con el tiempo al día. |
| 9 | Nombrar una carpeta o una misión permite leerla para esa pregunta, sin ampliar las raíces. Las misiones que lanzó Aether se leen sin preguntar. |
| 10 | La carpeta se busca entre todos los proyectos de Engram. |
| 11 | La caché no pasa del 100 % y el aviso de Codex cuenta como pregunta. |
| 12 | El botón envía el texto completo. Un mensaje demasiado largo avisa antes de salir. |
| 13 | Una línea por agente; el detalle, si se pide. |

Además, Aether ya no se queda a medias después de una pregunta. El permiso para leer, conectar o editar es un paso del encargo, no su final. Puede seguir hasta 24 pasos (antes 6) y, si no puede acabar, dice qué falta.

## Qué se vio al usar el chat

Se mantuvieron conversaciones reales con Aether (motor OpenCode, modelo `deepseek-v4.1-flash`) sobre un proyecto pequeño con dos pruebas rotas: pedir estado, cuota y cambios, lanzar uno o dos agentes y pedirle que lo arreglara él. Para repetirlas: `src-tauri/src/tui/preview/live.rs`.

| Lo que pasaba | Cómo queda |
|---|---|
| «sí» al elegir el modelo repetía la misma frase sin fin | El «sí» acepta lo marcado y pasa a la tarjeta, que sigue pidiendo confirmación |
| «Arréglalo tú» acababa en «no tengo herramientas, actívalo en los ajustes» | Pregunta una vez si activa sus ediciones y sigue con lo pedido; cada cambio se confirma |
| Una prueba que fallaba a mitad del arreglo terminaba el turno | Sigue con el arreglo; tras dos fallos seguidos propone delegar, como antes |
| Un encargo largo podía quedar escrito en OpenCode sin enviarse | También se reconoce por su final. Reproducido solo con pruebas, no con OpenCode |
| Preguntar algo con un lanzamiento abierto lo perdía | Se descarta igual, pero la respuesta ofrece retomarlo |
| El motor repetía o resumía su respuesta | Se muestra una vez |
| «Fuera de contexto» sobre mensajes que Aether recordaba | Solo aparece si de verdad quedaron fuera |
| Sobraban las trazas de las pruebas, el diff repetido, las rutas completas, los nombres internos, el modelo en cada respuesta, los contadores de fuentes y fallos y la línea `AETHER:TASK_DONE` | Fuera de la vista. De una prueba se lee «2 de 3 pruebas pasan; falla «…»» |
| Un comando mal escrito listaba los noventa | Propone el más parecido, también en español: `/estado` → `/status` |

Sigue pendiente: un «hola» tarda unos 8 segundos y una pregunta sobre el repositorio, unos 26. Si hay varias carpetas con el mismo nombre, Aether pregunta cuál en vez de tomar la de trabajo. Elegir el modelo y confirmar la tarjeta son dos pasos seguidos para un lanzamiento sin riesgo.
