# Pruebas del chat de AETHER con tres suscripciones

**25–26 de diciembre de 2026 (UTC) · Rama `aether/mejorar-chat-aether-a51e4d` · Base `dda67443`**

El modelo decide qué consultar. «Hola» y «gracias» llegan al mismo catálogo permitido que una pregunta de proyecto; no hay frases prefabricadas ni resumen automático de las primeras 24 líneas del README. Una pregunta puede no necesitar herramientas. Las autorizaciones siguen a cargo de AETHER.

## Qué se midió

Usé la terminal real de AETHER (`tui::preview::live::chat_live`), su panel, la sesión de suscripción de cada CLI y el puente de herramientas. Cada conversación empezó con memoria nueva y proyectos de prueba. Los escenarios de actividad usaron eventos controlados, no las sesiones privadas del usuario. Las misiones de prueba sí se lanzaron de verdad, solo con OpenCode Go y `opencode-go/deepseek-v4.1-flash`.

Cada tiempo va desde enviar hasta capturar el panel, incluye unos 0,6 s de estabilización y se redondea a una décima. No es tiempo al primer token. Para las medianas usé los tiempos que guarda el panel; no el redondeo posterior de la consola. Las palabras se cuentan sin el pie de fuentes. Variaron la carga local y el servicio; las cifras describen estas corridas, no garantizan tiempos futuros.

## Latencia sin recortar herramientas

En OpenCode, la rama fue más rápida en **12 de 15 pares** para «hola» y en **13 de 15** para «¿Qué hace este repositorio?». La mediana de la diferencia dentro de cada par fue de **0,6 s** y **2,0 s** a favor de la rama, respectivamente. Comparé por separado las medianas de cada versión:

| Mensaje | Referencia | Rama | Palabras sin el pie de fuentes |
|---|---:|---:|---:|
| hola | 9,5 s | 7,5 s | 19 → 6 |
| ¿Qué hace este repositorio? | 13,1 s | 11,1 s | 85 → 50 |

Los 8 y 26 s originales describen la experiencia del usuario, **no** la referencia de estas pruebas. No hay garantía de un saludo por debajo de 8 s. El tiempo sigue dependiendo mucho de iniciar OpenCode, abrir la sesión y preparar las herramientas: entre 2,5 y 12,9 s antes de enviar la pregunta al modelo en esta comparación.

### Muestras de los quince pares

Comparé el producto de `dda67443` (A, con el aislamiento del guion de `0ac8d245`) y la rama (B). En el mismo equipo, con la precarga habitual y sin compilar esta rama a la vez, alterné **A–B, B–A, A–B, B–A, A–B** en las series 1 y 3, e invertí el orden en la serie 2. La ruta de saludo y propósito no cambió entre las tres: la primera usa `9af5db98`, la segunda añade la guía para preguntas de agentes y la tercera corresponde a `5bc37b4f`. Los treinta chats nuevos completaron los dos mensajes en orden.

| Serie y mensaje | A: cinco tiempos (s) | B: cinco tiempos (s) | Mediana A → B |
|---|---|---|---|
| 1 · hola | 8,4 · 8,6 · 13,2 · 14,2 · 10,2 | 6,6 · 7,2 · 12,6 · 16,8 · 7,8 | 10,2 → 7,8 s |
| 1 · repositorio | 13,1 · 12,6 · 19,4 · 18,0 · 12,0 | 11,1 · 12,7 · 13,1 · 16,7 · 8,8 | 13,1 → 12,7 s |
| 2 · hola | 13,6 · 10,4 · 9,5 · 14,2 · 10,2 | 15,0 · 8,4 · 9,9 · 10,0 · 7,5 | 10,4 → 9,9 s |
| 2 · repositorio | 14,0 · 14,6 · 15,9 · 17,9 · 24,2 | 12,0 · 13,4 · 10,8 · 13,0 · 11,2 | 15,9 → 12,0 s |
| 3 · hola | 6,0 · 6,4 · 6,2 · 5,6 · 8,8 | 5,6 · 6,0 · 5,6 · 5,3 · 5,7 | 6,2 → 5,6 s |
| 3 · repositorio | 8,2 · 12,1 · 10,1 · 10,0 · 10,0 | 9,5 · 8,7 · 8,5 · 9,7 · 7,7 | 10,0 → 8,7 s |

En los quince saludos de B el modelo respondió sin usar herramientas. En las quince preguntas de propósito eligió `read_file` y `list_dir`; en una hizo otra lectura. Identificó el proyecto de riego. Que el README describa un lector CSV no demuestra que el código lo implemente.

### Qué se descartó y qué se conservó

- El atajo de `d9a6e4da` dio 5,5 s de mediana para ambos mensajes en tres conversaciones, pero privaba al modelo de herramientas y podía ocultar todo lo que viniera después de la línea 24. **No está en la versión final** ni se cuentan esos tiempos como resultado.
- Con el catálogo restituido, antes de la última mejora, otras cinco parejas dieron 7,6 → 6,7 s para el saludo y 12,5 → 12,8 s para el repositorio. Eran respuestas más cortas, pero se perdían turnos enteros en averiguar qué leer.
- Ahora se anima al modelo a agrupar lecturas independientes cuando ya conoce el proyecto, no a adivinar ni a usar una lista fija. En dos ensayos previos necesitó dos rondas (11,6 y 13,0 s); en tres posteriores eligió leer el archivo y listar la carpeta en la misma ronda (8,1, 9,5 y 7,9 s). Son ensayos exploratorios separados de la comparación final.

## Codex y Claude por suscripción

Comprobé el tipo de inicio de sesión de las CLI de ChatGPT y Claude.ai. Usé el motor de Codex de AETHER (`openai`, no `openai-api`) y el de Claude (`claude`), sin cambiar de proveedor en caso de error. No copié credenciales. El historial del chat estaba en RAM; desactivé la persistencia nativa para estas dos series. La traza de Codex devolvió `default`: no identifica el modelo subyacente.

| Motor | «hola», tres tiempos (s); mediana | Pregunta del repositorio, tres tiempos (s); mediana |
|---|---|---|
| Codex, predeterminado | 5,5 · 5,4 · 4,6; **5,4** | 11,0 · 12,4 · 11,3; **11,3** |
| Claude Sonnet 5.5 | 5,0 · 3,4 · 3,1; **3,4** | 6,0 · 4,9 · 5,1; **5,1** |

**34 turnos por motor**: una primera serie de 20 y otras 14 preguntas al repetir los casos de actividad y atribución. Claude tardó menos en esta muestra; Codex fue más breve en la pregunta de propósito (medianas de 34 frente a 63 palabras). Ambos usaron herramientas para comprobar la rama, los cambios, las personas y los archivos. Ambos leyeron la línea 221 y respetaron la carpeta activa. Ninguno inventó un cargo para la persona ausente ni afirmó que una prueba pasó sin ver el resultado.

En la primera serie, al pedir un informe detallado de actividad, Codex tardó 23,2 s y Claude 9,7 s. Ambos identificaron los 75 s de sesión, la edición y la ejecución de 12 s. Codex intentó consultar una memoria no conectada y fue más allá de lo necesario. Claude mencionó que faltaba inspeccionar el diff, sin atribuirle contenido no observado. En el seguimiento del agente activo ambos identificaron el cambio y el comando. Las respuestas aún pueden ser extensas: Claude usó 126 palabras para el estado actual y Codex 45.

En la última repetición con una edición registrada, Codex tardó 26,0 s y Claude 11,8 s. Ambos informaron los 75 s totales y distinguieron ejecución de éxito. Codex separó bien los 8 s de edición y 12 s del comando. Claude llegó a situar la edición en el segundo 55 en una respuesta intermedia: el registro la sitúa entre los segundos 14 y 22. Conviene contrastar los tiempos parciales con el registro, no deducirlos de la prosa.

## Qué vio el modelo en OpenCode

En nueve conversaciones con `9af5db98` envié **45 mensajes**, incluidos seis «no» en tarjetas de búsqueda. Estos tiempos son de esa serie, no de la comparación por pares. En la misma máquina observé saturación de CPU durante las pruebas. El tiempo de arranque varió mucho: en la pregunta sobre Inés con dos carpetas abiertas, 41,8 de los 46,0 s transcurrieron **antes de enviar la pregunta al modelo**. Una respuesta breve no garantiza una espera breve.

| Prueba | Resultado observado | Tiempo |
|---|---|---:|
| Ocho saludos y agradecimientos seguidos | Ocho respuestas del modelo, 3–9 palabras, sin llamadas a herramientas ni permisos. | 13,6–20,4 s; mediana 16,1 s |
| Rama y archivos sin commit | Consultó Git: `main`, solo `bruma.py` modificado. | 15,8 y 15,7 s |
| «¿Quién es Inés Lagos en este proyecto?» y seguimiento del CSV | Pruebas de campo y sensores; Nicolás Ríos mantiene el importador. | 14,2 y 12,8 s |
| Valeria Duarte, ausente | No inventó un cargo ni propuso buscarla en la web. Intentó consultar una memoria no disponible y fue demasiado categórico: una búsqueda acotada no demuestra ausencia universal. | 22,2 s |
| Otro proyecto: propósito en la línea 73 y personas en `equipo.md` | Identificó las fugas por presión, a Inés como responsable de calibrar manómetros y a Nicolás como responsable de los mapas. | 14,6 · 14,9 · 13,8 s |
| «¿Qué comprueba el código y qué falta?» | Leyó `bruma.py`: presión menor que 17; falta validar negativos y no implementa los mapas anunciados. | 13,2 s |
| «¿Qué contiene el archivo README.md después de la línea 220?» | Leyó por páginas y citó la línea 221: dos sensores por parcela y código `AMBAR-527`. | 14,4 s |

No hubo solicitudes de autorización para esas lecturas ordinarias. El modelo puede seguir referencias y pedir más páginas. Si el usuario limita la consulta a archivos concretos, solo se le ofrecen lecturas de esas fuentes. No se convierte una lectura en permiso de escritura.

### Agentes y sesiones

- **Sesión terminada con operaciones registradas.** Registré 75 s de actividad, una edición de `bruma.py` de 8 s y `python -m unittest test_riego` durante 12 s. El estado de la herramienta era `ok`, pero sin código de salida ni informe de éxito. En una versión intermedia AETHER lo interpretó como pruebas aprobadas. La guía ahora distingue ambas cosas. Al repetir la pregunta detallada, OpenCode identificó el archivo, el comando y la duración total y no afirmó que las pruebas hubieran pasado (27,7 s; 267 palabras).
- **Agente activo.** Dejé abierta una lectura de `bruma.py`. La respuesta de estado identificó esa lectura (11,8 s; 39 palabras). El seguimiento identificó el comentario añadido y el comando sin darlo por aprobado. Tardó 37,6 s: el modelo hizo varias consultas, entre ellas reintentos de una fuente de sesión no disponible.
- **Sesión sin operaciones observadas.** El usuario pidió revisar la documentación. El agente solo informó «Revisé el umbral de riego. Queda pendiente validar la lluvia negativa». No había título ni edición registrada. Un cambio pendiente en Git coincidía con ese informe. En distintas iteraciones el modelo atribuyó el cambio al agente o afirmó que no había cambiado nada. Ninguna conclusión estaba demostrada. Además de distinguir el encargo del resultado, AETHER ahora indica la falta de eventos de herramientas por fuente y actor en las preguntas de actividad. Una petición de permiso no cuenta como ejecución.

En la última repetición sin operaciones, los tres motores **aclararon que no podían asegurar la autoría**. Codex separó bien lo pedido de lo registrado (20,7 s). Claude precisó que no había eventos de herramientas (8,8 s), pero dio por hecha la revisión de la documentación. OpenCode (23,1 s; 171 palabras) abrió atribuyendo la nota al agente antes de aclarar que no podía confirmarlo. Sí acertó en los seguimientos: validar la lluvia negativa y no confundir un sufijo del identificador con un título. **Persisten respuestas demasiado largas y atribuciones inconsistentes**, incluso con la distinción explícita en los datos. El aviso sobre la evidencia no obliga al modelo a redactar correctamente.

## Decisiones, permisos y entregas

- **Dos carpetas Bruma.** Antes eligió las partituras o pidió elegir carpeta y propuso buscar a Inés en internet. Después respondió sobre riego, sin selector, y localizó a Inés en ese proyecto, tanto con «¿Quién es Inés Lagos en Bruma?» como con «¿Quién es Inés Lagos?». La última repetición de cinco preguntas sobre las dos carpetas duró de 5,6 a 7,9 s por respuesta y no pidió permisos. El desempate exige una raíz activa válida o un destino previo que siga siendo válido. Si no hay una opción inequívoca, preguntar sigue siendo lo correcto.
- **Lanzar un agente.** Antes aparecían el selector y luego la tarjeta. En la última misión real de solo lectura la tarjeta mostró modelo, tarea, ruta, rama, base y consumo a los 10,6 s. Bastó una confirmación y el lanzamiento tardó otros 3,8 s: ese tiempo no incluye la ejecución de la misión. El agente leyó el README en un worktree de prueba, identificó el riego e Inés Lagos y terminó sin modificar archivos. En el panel no hizo falta elegir modelo; el registro interno conservó el aviso transitorio del selector. «Cambiar modelo» permite elegir otro e invalida la aprobación anterior. Si falta una decisión o se exige una autorización especial, se sigue preguntando.
- **Búsqueda web.** Antes, «Investiga sobre https://fly.io/hackmas/» exigía un tema «sin URL». «revisa si existe una hackaton aqui: https://fly.io/» tardó 55,4 s y negó disponer de acceso web. Después, esas dos peticiones llegaron a la tarjeta de búsqueda con `fly.io hackmas` y `hackaton fly.io`, respectivamente. También funcionaron «Investiga sobre la hackatón en este enlace: https://fly.io/hackmas/», «Revisa si existe una hackatón de Fly.io» e «Investiga sobre los hackatones de fly.io». Las tarjetas aparecieron en 0,6–0,7 s, sin abrir Chrome. Es una búsqueda por términos públicos, no una descarga directa de la página.
- **Mensaje y luego investigación.** Reproduje el texto largo original. Sin agente activo, antes no se ofreció la búsqueda; después se informó de que el mensaje no se envió y se ofreció solo `hackaton fly.io hackmas` en 0,6 s. En otra misión real con un agente de prueba de OpenCode, pedí enviarle un mensaje sobre los sensores y después investigar la hackatón. La primera tarjeta tardó 24,2 s en aparecer y solo contenía el mensaje sobre los sensores. Al cancelarla se descartó la continuación. Con terminal y buscador simulados, las pruebas de ambos modos de herramientas verificaron también la aceptación: el primer permiso no consulta internet; el segundo solo puede enviar los términos mostrados.
- **Entrega en Codex.** Con una terminal simulada reproduje tanto la segunda propuesta tras «AUTORIZO PELIGRO» como el falso éxito con texto en el compositor. El mismo encargo con detalles adicionales ya no pide otro envío. Si no hay evidencia de que el texto pasó a la conversación y liberó el compositor, AETHER informa de la incertidumbre sin reenviar ni pulsar Enter dos veces. Dos mensajes explícitamente separados siguen necesitando sus respectivas autorizaciones.

**Límites de la prueba:** cancelé todas las búsquedas reales en la tarjeta. La consulta exacta tras aprobar y los bloqueos por código, rutas, credenciales y adjuntos se comprobaron sin salir a la red; no se verificó la existencia de la hackatón. No envié mensajes de prueba a ninguna sesión real de Codex ni usé el control del escritorio. Las confirmaciones de seguridad son decisiones de AETHER, no del modelo.

## Cómo reproducirlo

1. Desde `src-tauri`, usa `cargo test --lib` con un filtro por vez, por ejemplo `quick_answers`, `latest_project_report`, `direct_investigation`, `launch`, `ordered_handoff`, `codex_message` o `web_research`. Las pruebas de chat normales no requieren usar las suscripciones.
2. Para una prueba real, compila `aether-tui` y sigue las variables de [chat_live](../src-tauri/src/tui/preview/live.rs). Usa un repositorio sin datos personales, una salida nueva y `AETHER_CHAT_EVENTS` apuntando a un archivo con `[]` o eventos sintéticos. Sin ese archivo, la modalidad original de OpenCode puede consultar sesiones reales.
3. Elige `AETHER_CHAT_ENGINE=opencode`, `codex` o `claude` con la sesión de la CLI correspondiente. Para Codex y Claude usé `AETHER_NATIVE_CHAT_MEMORY=off`. El guion de latencia es un archivo JSON con `["hola","¿Qué hace este repositorio?"]`. No añadas aprobaciones para observar tarjetas.
4. Ejecuta `cargo test --lib chat_live -- --ignored --nocapture --test-threads=1` solo si quieres consumir cuota. Revisa los tiempos en `NN.txt`, las herramientas y el motor en `NN-trace.json` y las respuestas en `turns.json`. No publiques el contenido de un chat real.

Comparé también 29 pruebas comunes con la referencia: mismos nombres y resultados, sin errores en stderr, salida 0 en ambas compilaciones. Se excluyeron los tiempos y el número de pruebas filtradas. Las verificaciones configuradas en el proyecto se ejecutan desde la raíz con `node scripts/verify.mjs quick` y `node scripts/verify.mjs full`.
