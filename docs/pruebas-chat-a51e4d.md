# Chat de AETHER: pruebas con OpenCode y DeepSeek

**25 de diciembre de 2026 · Rama `aether/mejorar-chat-aether-a51e4d` · Base `dda67443`**

## Cómo se probó

Usé el chat real de la terminal (`chat_live`) con OpenCode Go y `opencode-go/deepseek-v4.1-flash` tanto para conversar como para lanzar los agentes de prueba. No usé las sesiones privadas del usuario como banco de pruebas. El proveedor y las terminales eran reales; los proyectos y los eventos de las sesiones de referencia eran de prueba.

- Dos carpetas se llamaban **Bruma**. La raíz activa contenía un proyecto de riego; la otra, un archivo de partituras. El README de la primera describe un lector CSV, pero el programa solo evaluaba un umbral de lluvia. Incluí dos nombres en el README y pregunté también por una tercera persona inexistente.
- Inyecté una sesión de OpenCode ya terminada cuyo último mensaje decía «Revisé el umbral de riego. Queda pendiente validar la lluvia negativa». No tenía título. Para probar los lanzamientos usé otra copia limpia del proyecto y worktrees de prueba.
- En ambos lados de la comparación activé la precarga que usa la aplicación real y aislé tanto el registro de eventos como la lectura del historial de sesiones. La referencia se compiló sin cambios de producto, con el mismo aislamiento del guion de prueba. Esto importa: sustituir solo los eventos todavía dejaba entrar sesiones ajenas al ejemplo.
- Los tiempos son de extremo a extremo, desde el envío hasta la captura del panel, incluidos unos **0,6 s** de estabilización. Un tiempo de tarjeta **no** es el de una búsqueda o ejecución completa. Los conteos de palabras excluyen el pie de fuentes. No se midió el tiempo hasta el primer token.

## Resultados de las conversaciones

### Comparación final, con conversaciones nuevas

Repetí tres veces por versión el mismo par de mensajes, en el mismo equipo y sin compilar a la vez. Alterné la referencia (A) y la rama (B) en orden **A–B, B–A, A–B**. Las seis conversaciones terminaron sin errores. Medianas: **«hola», 7,3 → 5,5 s**; **«¿Qué hace este repositorio?», 10,6 → 5,5 s**.

| Mensaje | Referencia, tres tiempos (s) | Rama, tres tiempos (s) |
|---|---|---|
| hola | 7,3 · 6,6 · 7,6 | 4,7 · 5,5 · 5,7 |
| ¿Qué hace este repositorio? | 9,5 · 11,6 · 10,6 | 5,6 · 5,5 · 5,4 |

### Otras series, durante las iteraciones

| Pregunta o serie | Antes | Después | Qué cambió |
|---|---:|---:|---|
| «hola», al iniciar la serie de preguntas sobre el proyecto | 6,7 s | 5,9 s | Responde el modelo sin cargar el inventario de sesiones ni herramientas. |
| Ocho saludos y agradecimientos, mediana de la serie | 13,5 s | 5,2 s | Una llamada al modelo por turno. Intervalo final: 4,9–5,7 s. |
| «¿Qué hace este repositorio?» | 9,2 s | 5,8 s | De 70 a 35 palabras. La descripción se atribuyó al README, no a una comprobación de la implementación. |
| «¿En qué rama estoy?» / «¿Qué archivos cambiaron sin hacer commit?» | 8,3 / 7,3 s | 6,2 / 6,2 s | Identificó `main` y el único archivo modificado, `bruma.py`. |
| «¿Quién es Inés Lagos en este proyecto?» | 17,0 s | 5,0 s | Identificó la coordinación de pruebas y validación de sensores. De 32 a 17 palabras. |
| «¿Y quién lleva el importador de CSV?» | 10,1 s | 5,5 s | Nicolás Ríos, según el README. |
| «¿Quién es Valeria Duarte en este proyecto?» | 13,8 s | 11,5 s | No inventó un cargo, no propuso enviar el nombre a un buscador. |
| «¿Qué hizo el último agente de este proyecto?» | 13,4 s | 6,2 s | De 239 a 17 palabras: informó del umbral revisado y la validación pendiente. |
| «¿Quedó algo pendiente en la última sesión de Bruma?» | 13,3 s | 5,7 s | De 133 a 11 palabras, sin atribuir al agente los cambios del árbol de Git. |

Los 8 y 26 s del reporte inicial son la experiencia del usuario, no la línea base de esta máquina. Las muestras son observaciones, no garantías: en una corrida intermedia con carga, incluso una llamada corta tardó 27 s. El arranque de OpenCode y la inferencia siguen formando parte de la espera. No se sustituyó la IA por respuestas guardadas.

Para saber qué **implementa** el código hay que inspeccionarlo: el resumen corto usa la introducción del README, no certifica que el lector CSV exista. Una persona mencionada en una lista puede aportar un dato; una coincidencia parcial o un ejemplo dentro de un bloque de código no. Al preguntar «¿Y cómo se llama esa sesión?» antes llamó a la sesión por el sufijo de su identificador; después aclaró que no veía ningún título. Ese seguimiento aún fue largo (71 palabras), aunque correcto.

## Decisiones, permisos y entregas

- **Dos carpetas Bruma.** Antes eligió las partituras o pidió elegir carpeta y propuso buscar a Inés en internet. Después respondió sobre riego, sin selector, y localizó a Inés en ese proyecto, tanto con «¿Quién es Inés Lagos en Bruma?» como con «¿Quién es Inés Lagos?». El desempate exige una raíz activa válida o un destino previo que siga siendo válido. Si no hay una opción inequívoca, preguntar sigue siendo lo correcto.
- **Lanzar un agente.** Antes aparecían el selector y luego la tarjeta. En dos misiones reales de solo lectura bastó una confirmación por misión. La tarjeta final mostró modelo, tarea, ruta, rama, base y consumo antes del «sí». Los agentes identificaron a Inés Lagos y Nicolás Ríos, respectivamente, y terminaron sin editar archivos. En la segunda prueba la tarjeta apareció en 12,9 s; lanzar tras confirmar tomó otros 14,5 s. «Cambiar modelo» permite volver al selector. Una selección pendiente, un perfil por decidir o una autorización especial no se aprueban por omisión.
- **Búsqueda web.** Antes, «Investiga sobre https://fly.io/hackmas/» exigía un tema «sin URL». «revisa si existe una hackaton aqui: https://fly.io/» tardó 55,4 s y negó disponer de acceso web. Después, cinco variantes llegaron a la tarjeta de búsqueda en 0,6–0,7 s, sin abrir Chrome. Las consultas mostradas fueron, entre otras, `fly.io hackmas` y `hackaton fly.io`. Es una búsqueda por términos públicos, no una descarga directa de la página.
- **Mensaje y luego investigación.** Reproduje el texto largo original. Sin agente activo, antes no se ofreció la búsqueda; después se informó de que el mensaje no se envió y se ofreció solo `hackaton fly.io hackmas` en 0,7 s. En una tercera misión real con un agente de prueba de OpenCode, pedí enviarle un mensaje sobre los sensores y después investigar la hackatón. La primera tarjeta tardó 24,2 s en aparecer y solo contenía el mensaje sobre los sensores. Al cancelarla se descartó la continuación. Con terminal y buscador simulados, las pruebas de ambos modos de herramientas verificaron también la aceptación: el primer permiso no consulta internet; el segundo solo puede enviar los términos mostrados.
- **Entrega en Codex.** Con una terminal simulada reproduje tanto la segunda propuesta tras «AUTORIZO PELIGRO» como el falso éxito con texto en el compositor. El mismo encargo con detalles adicionales ya no pide otro envío. Si no hay evidencia de que el texto pasó a la conversación y liberó el compositor, AETHER informa de la incertidumbre sin reenviar ni pulsar Enter dos veces. Dos mensajes explícitamente separados siguen necesitando sus respectivas autorizaciones.

**Límites de la prueba:** cancelé todas las búsquedas reales en la tarjeta. La consulta exacta tras aprobar se verificó con transporte simulado; no se verificó la existencia de la hackatón. No envié mensajes de prueba a ninguna sesión real de Codex ni usé el control del escritorio. Las confirmaciones de seguridad son decisiones de AETHER, no del modelo.

## Comprobaciones reproducibles

Desde `src-tauri`, los filtros de `cargo test --lib` para esta entrega son `quick_answers`, `latest_project_report`, `launch`, `ordered_handoff`, `codex_message` y `web_research`. Los once casos de control sobre mensajes, permisos, contexto, lecturas locales y selección manual pasaron en ambas versiones con el mismo resultado, salida y código de retorno, excluyendo tiempos y recuento de pruebas filtradas.

La prueba interactiva `tui::preview::live::chat_live` está ignorada por defecto porque usa el proveedor real. Para repetirla, consulta las variables de `src-tauri/src/tui/preview/live.rs` y usa un repositorio de prueba sin datos personales, un guion propio y `AETHER_CHAT_EVENTS` con los eventos de prueba. No incluyas aprobaciones en un guion que solo pretenda observar las tarjetas.
