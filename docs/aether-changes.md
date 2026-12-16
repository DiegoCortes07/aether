# Cambios de archivos

**Cambios** reúne los archivos observados por sesión y por proyecto, permite inspeccionar sus diferencias y ofrece un editor integrado para archivos de texto permitidos. Abre la vista con **c** desde el radar o con `/changes` desde el compositor.

## Leer el listado y un diff

La vista empieza en los archivos de la sesión seleccionada cuando hay datos; desde allí puedes agrupar por agente o por proyecto. No confundas la lista de actividad con el estado completo del repositorio: solo presenta datos que pudo observar.

| Tecla | Acción |
|---|---|
| **↑/↓** o **j/k** | Cambiar selección; dentro del diff, desplazarse |
| **Tab / Shift+Tab** | Cambiar agrupación entre agente y proyecto |
| **Enter**, **→** o **l** | Abrir el diff del archivo seleccionado |
| **←** o **Esc** | Volver del diff a la lista; desde la lista, cerrar Cambios |
| **PageUp/PageDown**, **Home/End** | Recorrer lista o diff |
| **h/←**, **l/→** en el diff | Desplazamiento horizontal |
| **n / N** en el diff | Saltar al siguiente/anterior cambio destacado |
| **r** | Volver a leer Git |
| **e** en la lista o **Enter** en el diff | Abrir editor del archivo seleccionado |
| **c** | Cerrar la vista |

El marco del diff señala líneas añadidas, eliminadas y de contexto. En un terminal estrecho usa desplazamiento horizontal y vuelve a la lista con **Esc**.

## Editar y guardar

1. Selecciona un archivo que la vista permita editar y pulsa **e** (o **Enter** desde su diff).
2. Edita el texto en el editor; los cambios pendientes se indican como no guardados.
3. **Ctrl+S** intenta guardar. Si un agente está trabajando en ese archivo, la vista pide una confirmación adicional antes de sobrescribir su trabajo.
4. Si el archivo en disco cambió desde que lo abriste, la escritura se rehúsa y se presenta el conflicto; revisa las versiones y elige conscientemente cómo continuar.

**Esc** o **Ctrl+C** con cambios no guardados pide confirmación para descartarlos; no elimina archivos. El guardado vuelve a comprobar que la ruta sigue permitida y que el archivo no cambió desde la lectura. Archivos binarios, excesivamente grandes, rutas no autorizadas o archivos que ya no son el mismo objetivo no se guardan.

## Qué muestra y qué no

- Puede leer Git en segundo plano y refrescar la lista; **r** solicita volver a leerlo.
- Los datos de agente proceden de eventos observados y del estado disponible; no todos los agentes o proyectos producen la misma información.
- Un diff es una comparación informativa. Abrirlo no integra, publica ni confirma cambios.
- Editar y guardar sí modifica el archivo local seleccionado. Revisa ruta, archivo y diferencia antes de confirmar; no uses el editor como sustituto de una revisión de un cambio amplio.

## Ayuda y fallos

- **No aparecen archivos:** selecciona una sesión con actividad, cambia el grupo con **Tab**, y pulsa **r**.
- **La lista no corresponde al agente esperado:** comprueba el grupo actual y la sesión seleccionada en el radar.
- **No se puede guardar:** revisa si el archivo cambió, quedó fuera de las raíces permitidas, ya no es texto o superó los límites; reabre el archivo para trabajar sobre su versión actual.
- **Salir descarta un borrador:** vuelve a editar antes de cerrar; no aceptes el aviso de descarte si quieres conservarlo.

## Referencias de implementación

- [Vista y teclas](../src-tauri/src/tui/changes.rs)
- [Guardas de lectura/escritura](../src-tauri/src/aether/changes/file.rs)
- [Editor](../src-tauri/src/tui/changes/editor.rs)

[Índice de documentación](README.md)
