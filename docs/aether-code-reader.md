# Lector de código del chat

El lector presenta bloques cercados de código de respuestas completadas en una vista enfocada y desplazable. Sirve para leer y copiar el contenido original; no edita, ejecuta ni vuelve a enviar código.

## Abrir, recorrer y copiar

1. En el chat, selecciona una respuesta con un bloque de código y pulsa **F6**.
2. Recorre los bloques con **Tab** / **Shift+Tab**; desplázate por líneas con **↑/↓**, **j/k** o la rueda.
3. Para copiar, pulsa **Ctrl+C**: copia el contenido del bloque sin las cercas Markdown. Pulsa **Esc** para volver al chat.

| Tecla o gesto | Acción |
|---|---|
| **F6**, **Tab**, **Shift+Tab** | Cambiar entre bloques completados |
| **↑/↓**, **j/k**, **PageUp/PageDown**, **Home/End** | Desplazarse por líneas |
| **h/l**, **←/→** | Desplazarse horizontalmente por líneas anchas |
| **Shift+rueda** | Desplazamiento horizontal |
| **F2** | Alternar números visuales de línea; no altera lo copiado |
| **z** | Plegar o desplegar la región anidada seleccionada, cuando existe |
| **F11** | Alternar lectura a pantalla completa |
| **Ctrl+C** | Copiar el código entre las cercas |
| **Clic izquierdo / rueda** | Seleccionar una línea / desplazarse |
| **Clic derecho** o **Esc** | Volver al chat |

El bloque conserva el texto de la respuesta; el resaltado es visual y ligero, no un análisis sintáctico. La etiqueta de lenguaje procede de la cerca Markdown y puede estar ausente. Numeración, pliegues y desplazamiento no cambian el texto original.

## Problemas frecuentes

- **F6 no abre nada:** comprueba que la respuesta seleccionada ya terminó y contiene una cerca de código reconocible.
- **Se copia más o menos de lo esperado:** el lector copia el contenido del bloque sin las cercas; el límite del portapapeles depende también del terminal/sistema.
- **Las teclas del chat no funcionan:** el lector tiene el foco hasta que vuelvas con **Esc** o clic derecho.

## Código fuente

- [Vista y estado del lector](../src-tauri/src/tui/chat/code_view.rs)
- [Atajos generales del chat](chat-reading.md)

[Índice de documentación](README.md)
