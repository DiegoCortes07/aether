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

El intérprete no hace lecturas ni escrituras. La integración conserva el aislamiento y las políticas de propósito existentes; los avisos basados en rutas explícitas de seguimiento siguen separados y tienen prioridad.
