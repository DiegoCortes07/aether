# Riel izquierdo: tres direcciones para un aspecto más cristalino y propio

> **Estado: dirección A implementada.** El comportamiento vigente está en `docs/aether-tui.md`, § «Riel · Órbita: the
> crystal look». Este documento guarda las tres direcciones que se compararon y por qué se eligió una.

## 1. El encargo y sus límites

El riel es la columna izquierda de «Riel · Órbita»: 24 columnas (`RAIL_W`, `layout::rail`) con el wordmark «AETHER», las
filas de agentes (`roster::rail`) y la vista de la fila enfocada (`tui::render_peek`). Se pide que se vea **más
cristalino** (limpio, translúcido, con aire y luz) y **más único**.

Solo cambia la apariencia. No cambian las teclas, la navegación, el clic, el filtro, el plegado, la geometría ni lo que
cada fila dice. Tres límites técnicos deciden casi todo:

- **`/theme` recolorea por tabla.** `theme::repaint` lleva cada color al tema activo solo si es uno de `theme::SOURCE` o
  una mezcla de **dos** de ellos (`theme::derived`). Una mezcla de tres (un degradado horizontal que además se hunde en la
  noche) o una mezcla con el color de marca de un agente no se recolorea: en el tema «claro» quedaría una mancha oscura.
- **Los degradados tienen que ser de un color con tono, no de un gris.** Se midió al implementar: `theme::derived`
  adivina, celda a celda, entre qué dos colores de la tabla está cada mezcla. Los grises y los fondos oscuros de la tabla
  están casi en línea, así que un degradado gris (`FAINT` o `SELECTED_BG` hacia la noche) se recolorea a trozos en
  «alto-contraste» y «claro»: salen manchas. Un degradado de cian o del violeta `CALM` hacia la noche sale parejo en los
  tres temas.
- **Los glifos tienen que medir una celda en cualquier fuente.** `theme.rs` ya evita los símbolos con forma de emoji o de
  ancho ambiguo; los que el riel usa hoy son medio bloque (`▀ ▄`) y líneas de caja (`─ │`).

## 2. Cómo se ve hoy

```text
 █▀█ █▀▀ ▀█▀ █ █ █▀▀ █▀▄      <- píxeles planos, un degradado horizontal
 █▀█ █▀   █  █▀█ █▀  █▀▄
 ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀

   aether                     <- encabezado: texto gris, igual que una fila en reposo
 ❯ ● ✻ claude·tests    ✎      <- la fila elegida es una losa del mismo tono en las 24 celdas
   ◆ ✻ claude·refac… ⏸ •
   ○ ✦ agy             z

 ────────────────────────     <- regla de dos tonos, sin transición
```

Lo que pesa: las letras son bloques macizos de un solo tono por columna, la selección es un rectángulo opaco, y nada
separa los proyectos salvo una fila vacía.

## 3. Las tres direcciones

### A — «Cristal»: luz por arriba, reflejo por abajo, líneas que se apagan

El wordmark sigue siendo de píxeles (mismo tamaño, mismas letras), pero se ilumina como vidrio: el borde superior de cada
letra es un filo de luz, el cuerpo va del lavanda al rosa con la luz cayendo en diagonal, y debajo queda su reflejo, muy
tenue, como si la palabra estuviera apoyada en un cristal. La fila elegida deja de ser una losa: es un panel de luz (un
tinte del cian de las teclas) que entra por la izquierda y se disuelve hacia la derecha. Cada proyecto lleva una línea
fina grabada, del violeta de las estrellas, que se apaga en la noche, igual que la regla de la vista enfocada y que los
senderos de la constelación.

```text
 █▀█ █▀▀ ▀█▀ █ █ █▀▀ █▀▄      <- fila de arriba: filo de luz; cuerpo: lavanda -> rosa en diagonal
 █▀█ █▀   █  █▀█ █▀  █▀▄
 ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀
 █ █ █▀▀  █  █ █ █▀▀ █ █      <- el reflejo: dos medias filas, cada una más hundida en la noche

   aether ───────────────     <- línea grabada: empieza tenue y se apaga
 ❯ ● ✻ claude·tests    ✎      <- panel de luz: fondo que se disuelve de izquierda a derecha
   ◆ ✻ claude·refac… ⏸ •
   ○ ✦ agy             z

 ────────────────────────     <- regla de la vista: color del agente y luego se apaga
```

- **A favor.** No añade ni un glifo nuevo: todo es `▀ ▄ ─` y color. Cada color es de la tabla o mezcla de dos, así que
  `/theme` lo recolorea entero. Conserva el lenguaje de píxeles que comparten el planeta y las mascotas. Sin color (consola
  de 16 colores) sigue leyéndose igual que hoy: el cursor `❯` y los glifos de estado no dependen del degradado.
- **En contra.** El reflejo ocupa la fila de aire entre el wordmark y la lista; se compensa con que es muy tenue y con que
  desaparece cuando esa fila la necesita el filtro.

### B — «Filamento»: letras de línea fina

Las letras se dibujan con líneas de caja, como hilos de luz, y la selección no tiene fondo: solo una barra fina al lado.

```text
 ╭─╮ ╭─╴ ╶┬╴ ╷ ╷ ╭─╴ ╭─╮
 ├─┤ ├╴   │  ├─┤ ├╴  ├┬╯
 ╵ ╵ ╰─╴  ╵  ╵ ╵ ╰─╴ ╵╰╴

   aether
 ❯▏● ✻ claude·tests    ✎
   ◆ ✻ claude·refac… ⏸ •
```

- **A favor.** Es la más ligera y la que más aire deja.
- **En contra.** Los medios trazos (`╴ ╵ ╶ ╷`) y las uniones dependen de la fuente y del interlineado: con huecos entre
  filas las letras se rompen. Abandona el lenguaje de píxeles del planeta y de las mascotas, así que el riel dejaría de
  parecerse al resto de la pantalla. Una selección sin fondo se pierde en una consola con pocos colores.

### C — «Faceta»: letras talladas como una gema

Cada letra se parte en una cara clara y otra oscura, con esquinas en bisel; los proyectos llevan un rombo y la fila
elegida va entre dos esquinas.

```text
 ◢█◣ █▀▀ ▀█▀ █ █ █▀▀ █▀◣
 █▀█ █▀   █  █▀█ █▀  █▀◣
 ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀

 ◇ aether
 ⌜ ● ✻ claude·tests   ✎⌟
   ◆ ✻ claude·refac… ⏸ •
```

- **A favor.** Es la más distinta de las tres.
- **En contra.** Los triángulos `◢ ◣` y las esquinas `⌜ ⌟` son de ancho ambiguo y muchas fuentes no los dibujan a celda
  completa. Las caras de cada letra piden mezclas de tres colores (no recoloreables) o costuras duras. `◇` ya es el icono
  de un agente desconocido, y `◆` el de una espera de permiso: usarlo de adorno confunde. Las esquinas quitan una celda al
  apodo y obligan a mover el cursor `❯`.

## 4. La elegida: A — «Cristal»

Es la única que cumple a la vez los límites del apartado 1 (todo recoloreable, ningún glifo nuevo) y la que cambia más
lo que se ve tocando menos lo que hay: el wordmark, la selección, los encabezados y la regla de la vista pasan a hablar el
mismo idioma que la constelación que ya rodea el chat (líneas finas que se apagan en la noche), en vez de ser cuatro
piezas con estilos distintos. B y C son más llamativas en el boceto, pero dependen de glifos que no se ven igual en todas
las fuentes, y C además rompe `/theme`.

Qué no cambia con A: el ancho (24), las filas de arriba (`RAIL_TOP`), el texto de cada fila, los chips, los puntos de
subagente, el cursor `❯` en el color del agente, las teclas y el clic.
