# Diseños y temas

Aether tiene cinco interfaces y quince temas de color. La interfaz decide dónde va cada cosa; el tema, los colores. Se eligen por separado, se guardan y valen para el siguiente arranque.

## Elegir

| Quiero | Escribe en el chat |
|---|---|
| Ver qué interfaz está en uso | `/interfaz` |
| Órbita, Horizonte o Colonia | `/interfaz órbita`, `/interfaz horizonte` o `/interfaz colonia` (también sin tilde) |
| Volver a la de siempre | `/interfaz riel` o `/interfaz clásica` |
| Elegir un tema con vista previa | `/theme` |
| Poner un tema por su nombre | `/theme aurora` |

Mientras no elijas un tema, cada diseño trae el suyo: Órbita, `nebulosa`; Horizonte, `medianoche`; Colonia, `marte`. En cuanto eliges uno con `/theme`, ese tema se queda aunque cambies de diseño.

Los quince temas sirven para las cinco interfaces. En `/theme`, cada fila muestra el degradado del cielo y los dos colores de acento si hay espacio. Al mover el cursor cambia la vista previa, pero las muestras conservan sus colores para que puedas compararlas. Confirma con Enter o vuelve al tema anterior con Esc. Prueba `/theme nacar` para aplicar `nácar` sin escribir la tilde.

| Fondo | Paletas |
|---|---|
| Claro | `claro`, `selene` (luna plateada en cielo azul), `alba` (sol dorado al amanecer), `nácar` (perla rosa sobre agua turquesa), `duna` (planeta de arena al atardecer) |
| Oscuro | `constelación`, `alto-contraste`, `nebulosa`, `medianoche`, `eclipse`, `aurora`, `marte`, `cobalto`, `manglar` (verde profundo, nectarina y menta), `prisma` (ciruela, coral y azul hielo) |

`selene`, `alba`, `nácar` y `duna` toman sus colores de su planeta: el de Órbita tiene cielo detrás y el sol de Colonia y el borde de Horizonte son de luz. Lo que se dibuja, como lunas, barras y cúpulas, lleva un tono más vivo que las letras, que mantienen un contraste de 4,5 o más. Las mascotas tienen una paleta propia que se oscurece sobre fondos claros.

## Los tres diseños

| | Órbita | Horizonte | Colonia |
|---|---|---|---|
| Chat | En el centro, entre dos columnas | A todo el ancho | A todo el ancho, bajo una franja de suelo |
| Agentes | Lista con mascotas a la izquierda y lunas alrededor del planeta | Una línea sobre el chat y luces sobre el horizonte | Una cúpula con su mascota por agente; los que descansan son cúpulas pequeñas |
| Cuotas | Bajo el planeta, con barra y hora de reinicio | A la derecha de la línea de arriba | Depósitos: lo que se ve dentro es lo que queda |
| Tamaño mínimo | 100 × 16 | 100 × 24 | 100 × 30 |

Con menos espacio, la pantalla se dibuja con Riel y, por debajo de 100 columnas, con la clásica. Al agrandar la ventana vuelve el diseño elegido.

### Qué significa cada cosa

- **[Fauna 02](prototipos/monitos-fauna.svg).** Antigravity es una abeja morada, Codex una rana, Claude un cangrejo, OpenCode un búho, Gentle Shell un caracol y DeepSeek una orca. Si Aether no reconoce al agente, muestra un gato.
- **Sesiones en la nube.** La mascota del programa que se ejecuta en la máquina virtual se posa sobre una nube. Cada diseño tiene dos tamaños: 5 × 2 celdas en la lista de Órbita y la vista compacta, y 12 × 4 en la ficha, la Bandeja y Colonia. En Colonia cierra los ojos cuando el agente termina. La lámina muestra todas las variantes, no la disponibilidad de cada programa en la nube.
- **Mascotas en Órbita.** El dibujo del agente ocupa las dos filas de su sesión. Si no hay espacio para el estado, se sustituye por el icono del proveedor. Cada agente conserva su lugar en la lista de su proyecto, incluso en reposo.
- **Barra o «3 de 5» de un agente.** Las etapas de su misión: lanzada, arrancó, trabajando, verificando y lista. Solo aparece si una misión de esta conversación está enlazada a esa terminal; si no, se dice su estado con palabras.
- **«Listo para unir».** La misión llegó a su última etapa y el agente ya no trabaja. No une nada: la integración la pides tú.
- **Cuotas en Órbita.** Bajo el planeta se ve el plan, si se conoce, y una fila por ventana informada: por ejemplo, `5h` y `Sem` (semana). Cada barra indica cuánto queda y muestra el reinicio cuando se conoce. Por debajo del 25 % pasa a ámbar y por debajo del 10 %, a rojo. Si faltan filas, `/usage` abre el informe completo.
- **Cuotas en Horizonte y Colonia.** Cada proveedor muestra la ventana con menos saldo. El color también avisa si el consumo va demasiado rápido. Una lectura ausente nunca se representa como una cuota agotada.
- **Equipos en el sitio de las cuotas.** Con **F8**: tarjetas con barras bajo el planeta en Órbita, el estado, la CPU y la RAM de cada uno en la línea de Horizonte, y un armario por equipo en Colonia, con tres columnas de luz (CPU, memoria y disco) y una lámpara con el color de su estado. Aquí las barras son lo que está en uso. Véase [qué muestra y cuándo pregunta](compute/ask.md#verlo-en-pantalla).
- **La luz de Horizonte.** Más fuerte mientras Aether trabaja; el sol avanza con los pasos terminados del plan en curso. Si Aether espera tu respuesta, baja.
- **Agentes en actividad.** Las lunas de Riel y Órbita, las luces de Horizonte y las mascotas de Colonia se mantienen en su sitio mientras trabajan. Consulta el indicador de estado de cada agente en la lista.

## Teclas y ratón

Son los mismos atajos de [Riel](aether-tui.md). Lo propio de los diseños:

- En Horizonte y Colonia, **Esc** en el compositor abre la lista de agentes sobre el lado derecho del chat, con su filtro y sus carpetas; **i** vuelve a escribir y la cierra.
- Un clic en una luna, en un nombre de la línea de Horizonte o en una cúpula abre su ficha, como las lunas de Riel. Desde la lista, **Enter** abre su terminal alojada.
- La [lista de encargos](aether-tui.md#lista-de-encargos) está en la misma esquina del chat en los tres. Si la lista de agentes la ocupa, se pone a su izquierda.
- **F7** deja solo el chat y el compositor en los tres.
- **F4** abre el inspector: en la columna derecha en Órbita, sobre el chat en los otros dos.
- **F8** cambia las cuotas por tus equipos en los tres. En Órbita también sirve un clic en **CUOTAS** o **EQUIPOS**.
- Las ayudas de teclas salen cuando no estás escribiendo. El motor, el esfuerzo, adjuntar y el modo siguen bajo el compositor, y se pulsan igual.

## Límites

- Las tarjetas de misiones lanzadas seguidas van lado a lado mientras a cada una le queden 40 columnas; si no, bajan a la fila siguiente. Entre dos tarjetas no se repite la línea de la herramienta que lanzó la misión, salvo que haya fallado o esté abierta. Lo que quede escrito entre ellas, como una confirmación respondida, las separa.
- La prueba en vivo a pantalla completa y una terminal abierta se ven igual en todas las interfaces.
- Con más agentes de los que caben, la línea de Horizonte y la franja de Colonia dicen cuántos faltan; la lista los tiene todos.

## Código fuente

- [Disposición y dibujo de los diseños](../src-tauri/src/tui/designs.rs)
- [Escenas: planeta, horizonte y colonia](../src-tauri/src/tui/scene.rs)
- [Paletas](../src-tauri/src/tui/theme/palettes.rs) y [selección de interfaz](../src-tauri/src/tui/interface.rs)

[Índice de documentación](README.md)
