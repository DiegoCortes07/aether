# ¿Llevo la compilación a la nube?

Escribe **«compila el proyecto»** en el chat para decidir dónde compilar. No hace falta que coincida con [el lugar donde trabaja el agente](launch-location.md).

- **Compila en mi PC** pide una compilación local solo para ese turno, sujeta a la política y confirmación del proyecto.
- **Compila en la nube (VM)** prepara una solicitud para la máquina configurada. Revisa la carpeta, el commit y la plataforma en la tarjeta antes de confirmar. [Cómo recibir los .exe](windows-release.md).
- **Cancelar (no compilar)** cierra la pregunta sin ejecutar nada.

Esta elección es para un agente que trabaja en este PC y necesita enviar una compilación a otro destino. Un agente despachado a una VM ya está en la nube: debe compilar y ejecutar allí las pruebas pertinentes para cumplir su encargo, sin preguntarte dónde hacerlo ni esperar otra elección. Debe informar los comandos ejecutados y resultados reales, o el bloqueo; las restricciones explícitas y la política del proyecto siguen vigentes y nunca se eluden. Una sesión externa no se reanuda automáticamente ni se interpreta una pregunta como permiso.
