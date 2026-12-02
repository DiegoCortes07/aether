# Movimiento de Radar y anidación de sesiones

> **Documento histórico:** Notas visuales y de pruebas del panel DOM de la aplicación de escritorio anterior (`ui/`), eliminada posteriormente (`odd/tasks/eliminar-ui-escritorio.md`).

Radar actualiza el panel lateral de Hilo en el sitio. Las filas de agentes, las lámparas, las ventanas de cuota y los segmentos de reparto de Hoy conservan su identidad en el DOM mientras cambian el tiempo transcurrido, los porcentajes y las cuentas regresivas de reinicio. Las filas priorizan **te necesita**, luego **trabajando** y luego los proveedores inactivos; una breve animación de posición preserva la orientación cuando ese orden cambia. Las ventanas de cuota se identifican por proveedor y etiqueta de ventana, y los segmentos de Hoy por proveedor.

## Movimiento y desplazamiento

- Los mensajes nuevos de Hilo aparecen con un fundido y un ascenso una sola vez por elemento del feed, incluidos los avisos de texto retenido. Las actualizaciones no relacionadas no repiten su entrada.
- Las tarjetas de Uso y las filas de Atención tienen una pequeña respuesta al pasar el cursor y al pulsar. Las advertencias de previsión aparecen con un pequeño salto; al abrir Uso, el popover aparece con fundido y escala. El selector de vista desliza su indicador hasta el botón seleccionado en 120 ms.
- Las barras de desplazamiento siguen el tema. Los bordes de Hilo y del panel lateral se difuminan solo cuando hay contenido oculto más allá de ese borde, con el estado actualizado al desplazar, al cambiar el tamaño y al renderizar.
- Cambiar de tema activa las transiciones de color durante **200 ms** solamente. El arranque no activa esa clase de transición.
- `prefers-reduced-motion: reduce` desactiva la animación/transiciones de CSS y la animación de posición de las filas de agentes. También se desactivan los efectos continuos existentes de lámparas y mascotas.

La ubicación de Hoy y el comportamiento existente del cambio de vista no cambian. No se introduce ningún spinner de radar, resplandor de grupo activo, píldora de mensaje nuevo, marca de Hoy ni fundido cruzado entre vistas.

## Columnas y Uso

Columnas muestra los proveedores que están trabajando o esperando una respuesta, además de los proveedores con permisos sin resolver o fallos recientes (30 minutos). Los proveedores inactivos se ocultan, no se olvidan: el trabajo nuevo restaura su columna y su historial. La cuadrícula se recalcula con los eventos y los ticks del temporizador; aparece un mensaje de estado vacío cuando ningún proveedor califica. Aquí se aplican las mismas reglas de tiempo de espera del estado efectivo que usa Hilo.

Uso muestra, para cada ventana informada, los porcentajes usados/restantes y la duración de **reinicia en**, tanto en el panel lateral como en el popover. El formato de la cuenta regresiva es compartido: minutos, horas/minutos, o días/horas para las ventanas largas. Las ventanas vencidas dicen `ventana reiniciada` en lugar de inventar una lectura nueva; los tiempos de reinicio ausentes siguen siendo desconocidos. Las previsiones siguen apareciendo solo cuando el uso informado las respalda.

La barra superior ya no muestra ni solicita la dirección del colector. El servicio colector del backend no cambia.

## Linaje explícito de Gentle Shell

La interfaz consume un `parentSessionId` opcional en los eventos cuya fuente es `gentle-shell`. `sessionId` es el ID real de la sesión JSONL del hijo; `actor` es el rol informado del subagente, y `actorId` es su identidad estable de tarea. El resumen del desplegable de cada hijo muestra su rol, la identidad de la tarea (o el ID de sesión como alternativa) y el modelo informado. El linaje de sesiones puede cruzar proveedores de modelos.

Los hijos pueden llegar antes que los padres o antes que los metadatos de su tarea. El estado en vivo de Gentle Shell y la identidad de la conversación usan el ID real de fuente/sesión, no el ID de tarea posterior. Una actualización de metadatos `session.start` sin texto adopta el rol/tarea/padre informados (y el modelo alternativo cuando se desconoce) sin abrir un chat, reiniciar el trabajo activo ni cambiar los totales de turnos. Los nodos de mensaje existentes y el estado de los desplegables sobreviven a esa adopción. Cuando el padre exacto de fuente/sesión pasa a ser visible, la interfaz anida a los hijos de forma recursiva bajo él. Los padres ausentes siguen visibles con `Padre no observado`; las aristas cíclicas se cortan y se marcan como `Ciclo de linaje`, sin descartar mensajes. El tiempo, el modelo, el proyecto y el PID nunca son evidencia de pertenencia. Un padre ausente del feed visible acotado se trata como no observado, no se adivina.

Los actores existentes de Claude dentro de una sesión padre compartida siguen siendo hijos separados y plegables. El estado de los desplegables sobrevive a los redibujados por eventos; el modelo/esfuerzo y el aviso de captura desactivada conservan su semántica actual.

## Jerarquía anidada y orden de terminación

Las secciones anidadas usan una tarjeta con tokens del tema y una línea de conexión sólida. Los encabezados nativos `details`/`summary` conservan el comportamiento de despliegue con teclado y un contorno de foco visible. El rol, el modelo informado y el estado efectivo son elementos de encabezado separados; la identidad exacta de la tarea/sesión sigue visible como texto secundario que se ajusta. El estado usa las reglas existentes de trabajando/te necesita/inactivo, no afirmaciones de finalización inferidas. Los nodos de desplegable y de mensaje en caché conservan su identidad y su estado de plegado al moverse y con metadatos tardíos. Ambos temas comparten estos tokens; las insignias de modelo anidadas y el texto de estado activo/en espera mezclan su token semántico existente hacia la tinta del tema para lograr contraste, sin cambiar la paleta de la aplicación. Las anulaciones de movimiento reducido siguen aplicándose.

Hilo sube, por encima del trabajo en curso, la familia de sesiones terminada más recientemente al recibir `turn.end`, `session.end` o un `error` terminal. El `subagent.end` de Claude dentro del padre mueve a su propio hijo después de sus hermanos, conservando el resto del trabajo en curso. El fin de la llamada de creación del padre en Gentle Shell no termina la sesión hija separada: el orden de ese hijo lo da su propio evento terminal. La finalización de un descendiente propaga el orden a todas las familias ancestras, incluidos los hijos recursivos entre proveedores, sin desacoplar ni duplicar chats. El orden de recepción desempata las marcas de tiempo de forma determinista; los ticks del temporizador, los finales ordinarios de herramientas y las actualizaciones solo de identidad no cambian el orden terminal.

**Solo mover, sin desplazamiento automático:** los redibujados de Hilo y Columnas conservan el desplazamiento del lector, incluso cerca del final, tanto para contenido nuevo como para finalizaciones, metadatos y actualizaciones de uso o tiempo. El anclaje de desplazamiento del navegador está desactivado en Hilo para que los movimientos del DOM no contrarresten ese desplazamiento. La navegación existente de Atención sigue siendo explícita y separada.

## Límite de verificación

Las pruebas herméticas de Node arrancan la interfaz distribuida mediante fixtures de eventos de Tauri y botones. Cubren nodos estables de panel lateral/Hoy/mensajes, reordenamiento de agentes y comportamiento de movimiento reducido, estado de los bordes de desplazamiento, duración del cambio de tema, filtrado de Columnas, reinicios de Uso y linaje explícito/ausente/cíclico. Las comprobaciones de CSS son estructurales, no una aceptación visual en navegador. Los fixtures de orden terminal cubren raíces nativas, hermanos de Claude y familias recursivas de Gentle entre proveedores; comprueban la identidad de mensajes/desplegables, el estado de plegado, el orden de recepción estable, las exclusiones no terminales y la preservación del desplazamiento por separado de la navegación.

Ejecuta:

```sh
node --check ui/app.js
node --test ui/*.test.cjs scripts/claude-statusline.test.mjs
```

Una ejecución aislada de Edge sin interfaz contra la interfaz de producción y eventos sintéticos de Tauri confirmó el cambio de Columnas de tres a cuatro proveedores trabajando, la retención de los proveedores en espera, las duraciones de reinicio, la temporización del tema, las máscaras de desbordamiento, el estilo de las barras de desplazamiento, las transformaciones de interacción y las anulaciones de movimiento reducido (15 comprobaciones). Cuatro comprobaciones de identidad de nodos/animación de mensajes fueron no concluyentes porque el arnés tenía referencias del DOM ausentes; la ejecución terminó con código 1 y no es una aceptación completa en navegador. La aparición de las advertencias de previsión, la fluidez subjetiva de la animación y los desplegables anidados reales siguen sin verificarse. La evidencia de trabajo está en `.tmp/radar-motion-browser/` y Git la ignora intencionalmente. No se instaló ningún paquete ni se hicieron llamadas a modelos en vivo.

Tras las correcciones de identidad por metadatos tardíos, la suite de Node del escritor pasó 63 pruebas y el padre volvió a ejecutar las 30 pruebas enfocadas de Hilo. Un verificador independiente reprodujo los defectos originales, pero su recomprobación dinámica de la corrección no está disponible con la autorización actual de aislamiento del espacio de trabajo. No trates la suite de implementación aprobada como una aprobación independiente.

La interfaz acepta metadatos en vivo del padre cuando se proporcionan, pero el escritor del historial de tareas de Gentle Shell instalado solo persiste las tareas completadas. Por eso el descubrimiento actual del backend no puede garantizar el anidamiento mientras un hijo trabaja. Consulta [Linaje de Gentle Shell](gentle-shell-lineage.md) para el contrato de unión y privacidad.

### Aceptación del refinamiento anidado (T5)

La ejecución original del fixture corregido expuso dos fallos: los metadatos tardíos seguían al viewport con 10 px de diferencia, y el contraste enfocado del modelo/estado claro era 4,23:1/4,07:1. Su evidencia sigue en `.tmp/radar-t5-browser/correction-results.json`.

La corrección acotada autorizada pasa 50 pruebas enfocadas y 74 pruebas completas de Node. Una comprobación dirigida de Edge se detuvo inicialmente por una condición de carrera de navegación en la preparación del fixture; tras una guarda de presencia (sin relajar ninguna aserción de preparación), la única ejecución de corrección pasó las 23 comprobaciones sin errores de consola. Los mínimos de contraste del modelo/estado claro en reposo, hover y foco son 5,56:1/5,55:1; los mínimos oscuros son 6,08:1/8,90:1. Todo el texto de encabezado muestreado supera 4,5:1. La finalización conserva los desplazamientos exactos 240, 310 y 20599; los metadatos, el uso y los ticks posteriores mantienen 20599. Los prompts/mensajes realmente nuevos siguen acompañando hasta el nuevo final. El orden raíz/hijo/ancestro, los desplegables y mensajes en caché, el estado CERRADO, el foco, Enter/Espacio nativos y el movimiento reducido se mantienen intactos. La evidencia y las capturas están en los ignorados `.tmp/radar-t5-browser/authorized-fix-results.json` y `authorized-fix-nested-*.png`; el fallo inicial de preparación se conserva por separado. Esta corrección del código fuente no se ha compilado en el ejecutable de escritorio. Las brechas de verificación anteriores de T2/T4 siguen sin resolverse.

## Capa retro: marcos pixel y movimiento por pasos

Una capa sutil sobre el aspecto existente; no cambia el comportamiento de ninguna vista. Prototipo y notas de diseño: `design/retro-branches/01-retro-thread.html`. El CSS está al final de `ui/style.css` ("Retro layer") y las piezas con JS en `ui/app.js`; las pruebas están en `ui/retro.test.cjs`.

- **Forma.** Las tarjetas de sesión, los botones y el selector de vista pierden las esquinas redondeadas por una muesca escalonada (`clip-path`); los botones tienen un labio inferior de 2 px que se hunde al pulsar. El recorte también quita el resplandor exterior de las tarjetas. Las etiquetas de zona, los títulos del panel lateral y la marca usan la fuente pixel Silkscreen (SIL OFL, `ui/fonts/silkscreen-OFL.txt`); el texto sigue en Instrument Sans, Source Serif y Geist Mono.
- **Git en las tarjetas.** El proyecto de la cabecera se lee `HEAD → proyecto`; cada turno muestra al final de su línea un hash corto estable (7 dígitos, derivado del id del evento; el `title` dice `commit <hash>`); cada archivo con cambios de líneas dibuja una barra `+++++--` decorativa (`aria-hidden`, sin texto propio: el texto del archivo sigue siendo su ruta, y los números siguen en la etiqueta `+38/-2`).
- **Franja de estado.** Bajo la barra superior, contadores `… trabajando`, `? te necesita`, `0 terminó` y `1 falló` (glifo y palabra siempre) que cuentan sesiones y subagentes con el mismo estado que las tarjetas, y un minimapa de hasta 5 líneas tipo `git log --graph` (`* claude …`, `|\ Explore` por cada subagente trabajando). Un contador hace *tick* de 240 ms al cambiar, nunca en el primer dibujo. Se actualiza con los mismos eventos y ticks que las vistas.
- **Pasos en lugar de curvas.** Una tarjeta nueva sube en 6 pasos; una rama nueva dibuja su codo en 8 pasos y su mascota aparece en 4; el medidor se llena en 10 pasos y una ventana de cuota en estado alto parpadea; el cursor `_` de la marca parpadea.
- **Fusión.** Cuando un subagente pasa a terminado mientras lo miras, su mascota corre hasta el rail y el codo parpadea dos veces (1,2 s, una sola vez). Un subagente que ya estaba terminado al cargar no se anima.
- **Cambio de vista.** Entre Hilo, Columnas y Cristal, un mosaico de 10 × 5 baldosas del color del fondo descubre la vista nueva en unos 150 ms. La primera vista y volver a pulsar la actual no lo reproducen.
- **Movimiento reducido.** Con `prefers-reduced-motion: reduce` se apagan el parpadeo del cursor, el tick, el parpadeo del medidor, el dibujo del codo, la fusión y el mosaico (que ni se construye). Ninguna información depende del movimiento.
