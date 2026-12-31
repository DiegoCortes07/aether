# Leer y actuar sobre una conversación

La conversación conserva mensajes y respuestas completas aunque la vista pliegue una sección o recorte una tarjeta larga. Los atajos actúan sobre el mensaje o el panel con foco; no envían el borrador salvo que pulses **Enter**.

## De qué proyecto hablamos

Si hay dos carpetas llamadas `Bruma` y preguntas «¿Qué hace Bruma?», Aether sigue en la que ya usaste en este chat si aún está disponible. Si no hay una carpeta previa, prefiere la única de esas carpetas guardada como raíz de trabajo. «Este repositorio» también puede señalar la única raíz de trabajo activa.

Si todavía hay varias opciones, indica la ruta. Mover el cursor en el radar no elige un proyecto. Una petición para comparar ambas carpetas no se reduce a una sola.

## Qué usa el modelo para responder

El modelo que elegiste responde tanto «hola» y «gracias» como las preguntas sobre tus proyectos. Recibe las herramientas permitidas para ese turno y decide cuáles usar. Un saludo puede contestarse en una frase, sin ejecutar ninguna. Tener una herramienta disponible **no** autoriza al modelo a actuar por ti.

Para «¿Qué hace este repositorio?» o «¿Quién es Inés Lagos en Bruma?» el modelo puede buscar en el proyecto, leer archivos completos por páginas y contrastar la documentación con el código y con Git. No recibe una respuesta predeterminada a partir de las primeras líneas del README. Si hay un proyecto activo, una pregunta por una persona no manda su nombre al buscador automáticamente.

Si pides un archivo concreto, por ejemplo «¿Qué contiene el archivo README.md después de la línea 220?», el modelo puede pedir el rango de líneas que necesita. Si el archivo no cabe entero, recibe su ubicación, no un recorte inicial presentado como si bastara. Para una consulta limitada a fuentes locales solo puede continuar leyendo esas fuentes, sin ampliar tu selección ni lanzar un agente.

Para «¿Qué hizo el último agente de este proyecto?» puede consultar la sesión, sus eventos, los archivos y los tiempos observados. Un informe del agente no prueba que un cambio se haya aplicado, ni un diff de Git identifica por sí solo a su autor. En una consulta de estado o sobre una sesión seleccionada se mantienen las restricciones de lectura. Si pides más detalle, por ejemplo «¿Qué modificó y qué pruebas ejecutó?», el modelo puede seguir consultando las fuentes.

## Recorrer y buscar

| Tecla | Acción |
|---|---|
| **Alt+K / Alt+J** | Saltar a la pregunta anterior/siguiente, desde el radar o el compositor |
| **PageUp/PageDown** | Desplazarse por páginas |
| **Rueda** o **Ctrl+↑/↓** | Desplazarse por líneas |
| **Ctrl+Home/End** | Ir al inicio o al extremo en vivo |
| **Ctrl+F** | Abrir búsqueda; escribe la consulta, **Enter/↑** recorre coincidencias anteriores y **Shift+Enter/↓** las siguientes; **Esc** la cierra |

Estos controles no reemplazan el borrador. Con el compositor enfocado, **↑/↓** puede recorrer el historial de entrada. Las teclas de búsqueda pertenecen a la búsqueda mientras está abierta.

## Seleccionar, copiar y citar

Haz clic en un mensaje para seleccionarlo. **Alt+M** toma el mensaje visible más reciente y cada pulsación avanza a otro mensaje. Una marca y la barra de acciones muestran el mensaje y las acciones disponibles; **Esc**, clic fuera o empezar a escribir suelta la selección.

| Acción | Tecla | Disponible para |
|---|---|---|
| Copiar mensaje | **Alt+Y** | Mensaje seleccionado |
| Citar pasaje | **Alt+C** | Texto seleccionado en una respuesta; también quita la cita si no hay selección |
| Quitar cita | **Ctrl+C** | Cita en el compositor; conserva el resto del borrador |
| Copiar último bloque de código | **Alt+Shift+Y** | Respuesta seleccionada que tenga código |
| Volver a editar un mensaje | **Alt+E** | Mensaje propio y compositor vacío |
| Regenerar texto | **Alt+R** | Respuesta seleccionada; vuelve a redactar texto, no repite acciones con herramientas |

Para preguntar por un pasaje: selecciona texto en una respuesta completada, pulsa **Alt+C**, escribe la pregunta y envíala. La cita se limpia y limita antes de insertarse en tu mensaje; es contexto de texto corriente, no una autorización ni una orden independiente. Si ya hay una decisión pendiente, quita la cita y responde usando la opción de la tarjeta.

## Secciones y detalles del turno

- **Alt+S** recorre encabezados de secciones; **Alt+O** pliega/despliega la sección señalada.
- **Ctrl+O** (o clic en la línea de actividad) abre/cierra el detalle de la ejecución cuando está disponible, también mientras Aether trabaja.
- **Ctrl+F** despliega temporalmente el texto coincidente; cerrar la búsqueda devuelve la vista anterior.

El plegado cambia solo la presentación. `/copy`, `/export` y el historial no usan el texto visualmente recortado. Las respuestas que no contienen secciones aptas para plegar permanecen completas.

## Seguir una ejecución

El chat separa lo que Aether propone de lo que el equipo confirma. **Solicitud registrada** indica que Aether recibió el encargo, no que la VM ya lo esté ejecutando. Cuando llega la señal de inicio, verás algo así:

```text
● Codex · VM lab-agente               cloud_machine   01:12
├─ $ git status --short
├─ Edit · app.rs
├─ $ cargo test …
╰─ En ejecución · Sesión 34fe1a70c292

✓ npm run dev · sitio               project_process   3,8 s
╰─ Completado · PC · p1 · PID 4812
```

- **Operación registrada** y **Preparando** no significan que el proceso haya arrancado. **En espera** puede indicar que la VM aceptó la solicitud o la dejó en cola. **En ejecución** requiere una señal de inicio. Si el proveedor solo comunica el resultado, la fila pasa directamente al estado final.
- **Sin confirmar** significa que falta evidencia del resultado, no que haya fallado. Antes de repetir una acción, consulta el estado del trabajo. Para un proceso local con identificador `p1`, usa `/processes`.
- **Turno** mide el tiempo desde tu mensaje; cada proceso tiene su propio reloj. **Paso** indica la ronda del modelo y **Llamadas**, las herramientas usadas frente al límite. No son estimaciones del tiempo restante. **Ctrl+O** permite revisar el detalle de los pasos.

La fila de un proceso se actualiza en el chat que lo inició, incluso cuando Aether ya respondió. Es temporal: no forma parte del historial guardado. Los comandos son vistas abreviadas, no instrucciones para copiar y ejecutar. `…` indica argumentos omitidos. Cuando la VM informa acciones, se muestran hasta tres recientes; no se reproduce la salida privada del agente.

## Autorizar con la tarjeta a la vista

Cuando una tarjeta espera una decisión, lee su texto y las consecuencias que enumera antes de elegir. La selección de mensaje o una cita no responde esa tarjeta. **Enter** puede elegir la opción resaltada; usa las teclas que aparecen en la tarjeta si deseas otra respuesta. Una respuesta por voz no concede permisos: consulta [voz](aether-voz.md).

Las [preguntas que Aether te hace](aether-tui.md#cuando-aether-te-pregunta) cuando tu petición es ambigua no son tarjetas: responderlas no autoriza nada.

## Más información

- [Navegación y foco del TUI](aether-tui.md)
- [Ramas de conversaciones](chat-branches.md)
- [Lector de código](aether-code-reader.md)
- [Registro real de teclas y selección](../src-tauri/src/tui/keys.rs)

[Índice de documentación](README.md)
