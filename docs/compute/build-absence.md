# Ausencia de compilaciones

`/ausencia` resume únicamente estados de compilación guardados en el registro local. `/ausencia informe` también incluye resultados finalizados recientes. Ninguno consulta Linux ni GitHub, reintenta, recoge artefactos o envía una orden de parada.

## Lectura rápida

- **Respuestas pendientes:** una aceptación aún no observada o una parada solicitada sin acuse concluyente. No vuelvas a enviar la compilación; consulta `/compilar ver <id>` y, si corresponde, ejecuta `/compilar actualizar <id>` de forma explícita.
- **Confirmación pendiente o propuesta vencida:** una propuesta local sin confirmar nunca se envió fuera del PC; la vencida no equivale a una ejecución fallida.
- **Última aceptación externa:** Compute recuerda que se envió/aceptó un trabajo, no que siga ejecutándose ni que haya terminado. El estado del destino puede haber cambiado.
- **Recibos pendientes:** una ejecución de Actions puede haber terminado mientras faltan recibos de plataforma. Abre la ficha con `/compilar ver <id>` y usa solo la orden de recogida y la huella exactas que presenta.
- **Finalizadas recientes:** el informe muestra el veredicto local guardado o indica que terminó sin veredicto. No sustituye evidencia de una nueva ejecución.

Los listados están acotados por grupo y muestran IDs de Compute abreviados, utilizables con `/compilar ver`. La vista del proyecto seleccionado no mezcla proyectos; la vista global identifica el alcance sin mostrar rutas. Los mensajes no incluyen destinos, claves, logs ni respuestas del proveedor.
