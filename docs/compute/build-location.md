# ¿Llevo la compilación a la nube?

Escribe **«compila el proyecto»** en el chat para decidir dónde compilar. No hace falta que coincida con [el lugar donde trabaja el agente](launch-location.md).

- **Compila en mi PC** pide una compilación local solo para ese turno, sujeta a la política y confirmación del proyecto.
- **Compila en la nube (VM)** prepara una solicitud para la máquina configurada. Revisa la carpeta, el commit y la plataforma en la tarjeta antes de confirmar. [Cómo recibir los .exe](windows-release.md).
- **Cancelar (no compilar)** cierra la pregunta sin ejecutar nada.

Las instrucciones de los agentes les piden que, si necesitan compilar y no elegiste dónde, se detengan y te pregunten. Un agente sin selector interactivo puede dejarte la pregunta en su respuesta. Contesta en Aether, indicando el proyecto o la rama si hace falta. No se reanuda automáticamente una sesión externa ni se interpreta una pregunta como permiso.
