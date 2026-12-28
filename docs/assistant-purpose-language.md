# Lenguaje de continuidad de propósito

El intérprete local reconoce señales claras de objetivos duraderos, estados y controles; no decide permisos ni convierte una conversación casual en una obligación.

| Mensaje | Señal esperada |
|---|---|
| «Quiero dejar funcionando una máquina virtual…» | Inicio de objetivo explícito |
| «Quiero mejorar los monitos» / «Sigamos con lo de ayer» | Inicio explícito / reanudación |
| «¿Qué nos quedaba pendiente?» / «¿Cómo vamos?» | Consulta de panorama |
| «Por ahora no quiero seguir con la VM. Centrémonos en el asistente» | Pausa y tema nuevo, sin olvidar la VM |
| «Dejémoslo para mañana» | Pausa, no cancelación |
| «Eso ya no es cierto: el bloqueo era la conexión» | Corrección del contexto previo |
| «No quiero que me vuelvas a avisar sobre ese tema» | Silencio acotado al objetivo |
| «No utilices esta conversación como contexto futuro» | Exclusión de contexto futuro |

Las afirmaciones del asistente solo aportan texto de progreso, pendiente, bloqueo, espera o promesa. No demuestran que algo se verificó ni crean decisiones del usuario. Las citas y bloques de código se omiten; el vocabulario es intencionalmente limitado, por lo que paráfrasis ambiguas pueden no reconocerse. `VM` y «máquina virtual» comparten un término normalizado; el filtrado de términos descarta frases genéricas como «¿cómo vamos?».

### Cambiar de chat sin volver a explicar el objetivo

En un chat guardado, inicia un trabajo con tus propias palabras. Puedes añadir «el bloqueo es…», «decidimos… porque…» o «falta comprobar…». Usa **«¿Cómo vamos?»** en otra conversación de la misma familia de chats para ver hasta cinco asuntos. **«Sigamos con…»** recupera el detalle de uno sin ejecutar el siguiente paso; si coinciden varios, especifica el tema. **«¿De dónde sacaste esa información?»** muestra origen y antigüedad.

El registro es local y no depende del proveedor. No se crea desde transcripciones copiadas, voz, adjuntos, opciones del modelo ni respuestas a confirmaciones. No está disponible para conversaciones sin nombre ni turnos privados. Las decisiones sueltas no cuentan como objetivos. «Esto solo aplica a este proyecto» restringe el alcance; si no hay un proyecto identificado, queda limitado al chat de origen.

Puedes decir «ese objetivo ya está terminado», «esto ya no es necesario», «olvida el objetivo de…», «olvida esa decisión» o «corrige ese recuerdo: …». Silenciar no cancela un agente. «Vuelve a usar esta conversación como contexto» reactiva la continuidad hacia adelante, sin reconstruir los datos retirados. El historial original es independiente de este registro.

Los avisos explícitos de sesión mantienen su ruta propia. Para asociar una espera a un objetivo actual, indica **«cuando termine #etiqueta seguimos con esto»** o selecciona la sesión y di «cuando termine ese agente seguimos con esto». La señal del agente no es autorización para ejecutar, verificar o integrar.
