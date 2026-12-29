# Informe de ausencia de Compute

`/ausencia` responde «¿qué depende de este PC?» con los últimos datos disponibles. No equivale a una autorización para apagarlo. No consulta equipos ni proveedores, no marca avisos como leídos ni reintenta trabajos. Una sección sin datos o que no se pudo leer no significa que esté todo resuelto.

- [Actividad local](ownership.md): misiones de esta ventana y muestra parcial de terminales. Los procesos locales y las descargas en curso necesitan que este PC siga encendido.
- [Compilaciones](build-absence.md): propuestas, envíos sin respuesta, trabajos aceptados y recibos por recuperar. `/compilar ver <id>` es local; `/compilar actualizar <id>` sí consulta el destino autorizado.
- [Transferencias de código](transfer-absence.md): distingue propuestas de paquetes a medio enviar y de cargas aceptadas. No reanuda nada.
- Agentes: respuestas inciertas, pausas por cuota y encargos abiertos. Para ver resultados cerrados, usa `/ausencia informe`. Si confirmaste una suspensión por cuota y el nodo la guardó, verás el trabajo parcial con la orden `/llevar parcial <id>`; no es una ejecución aprobada. Para revisar las notificaciones locales, `/ausencia avisos`.
- Sin proyecto seleccionado se suman todos los proyectos y se muestran totales de las obligaciones manuales de Google que siguen abiertas, sin alias ni consultas de facturación. En un proyecto solo aparece un recordatorio de `/gasto manual lista`, pues el registro de máquinas es global.

Puedes delimitar el historial a un proyecto con `/ausencia @"ruta absoluta del proyecto" informe`. Un proyecto todavía sin historial nunca se sustituye por la vista global. El informe añade los cierres recientes de compilaciones y de agentes, cada uno con su nombre.

El informe agrupa respuestas inciertas (que no deben relanzarse a ciegas), pausas de cuota sin reintento automático, propuestas que todavía no se enviaron, resultados terminados que requieren revisión y otros resultados cerrados. Presenta identificadores exactos para que el operador consulte el mismo encargo con `/llevar actualizar <id>` o `/llevar ver <id>`. Cuando un resultado terminado de un agente cumple las comprobaciones locales de recuperación, el informe ofrece `/llevar resultado <id>`; eso identifica un resultado para revisión, no una aceptación del cambio.

El resumen diferencia que el agente terminó de que el operador haya revisado o aceptado su resultado. No presenta texto de la tarea, rutas, host, configuración ni recibos sin confianza. Las marcas temporales son del reloj local y se identifican como tales.

El historial de agentes incluye encargos abiertos sin límite de antigüedad y los 50 últimos finalizados, sin descontar las compilaciones de ese límite. Se muestran hasta tres filas por grupo. El alcance puede ser el proyecto seleccionado o todos los proyectos locales, según el contexto de la llamada.
