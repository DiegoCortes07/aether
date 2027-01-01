# Dónde compila Aether

Si escribes **«compila el proyecto»**, Aether prefiere la VM configurada para compilar. Si no está disponible, intenta usar otra compatible y libre que tenga permiso para ese proyecto. La elección no tiene que coincidir con [el lugar donde trabaja el agente](launch-location.md).

Si ya indicaste el destino, se respeta. Por ejemplo, «integra las ramas interfaz e informes en main y compila en la nube» no requiere escribir el encargo otra vez. Si no hay una VM adecuada o la elección es ambigua, Aether pregunta en vez de pasar la compilación a este PC sin avisar. Puedes responder con el número o la etiqueta:

- **Compila en mi PC** pide una compilación local solo para ese encargo, sujeta a la política del proyecto.
- **Compila en la nube (VM)** usa la máquina de compilación del proyecto. [Cómo recibir los .exe](windows-release.md).
- **Cancelar (no compilar)** cierra la pregunta sin ejecutar nada.

Si escribes un número que no está en el menú, Aether conserva el encargo y vuelve a mostrar las opciones. Puedes corregir el número sin repetir tu pedido.

La elección también vale para los comandos de compilación que Aether reconoce en la consola nativa y para la recompilación al integrar ramas. Una integración sin recompilación no necesita elegir máquina. Si pides integrar y compilar en la nube, Aether integra sin recompilar en este PC y, al terminar, sigue con la compilación en la nube. Elegir una VM no elige las ramas: si no está claro cuáles integrar, Aether pregunta por las ramas, no por el destino de compilación otra vez.

Esta elección es para un agente que trabaja en este PC y necesita enviar una compilación a otro destino. Un agente despachado a una VM ya está en la nube: debe compilar y ejecutar allí las pruebas pertinentes para cumplir su encargo, sin preguntarte dónde hacerlo ni esperar otra elección. Debe informar los comandos ejecutados y resultados reales, o el bloqueo; las restricciones explícitas y la política del proyecto siguen vigentes y nunca se eluden. Una sesión externa no se reanuda automáticamente ni se interpreta una pregunta como permiso.
