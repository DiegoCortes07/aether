# Seguimiento local de transferencias

La sección de transferencias de `/ausencia` y `/ausencia informe` muestra qué paquetes de código todavía requieren atención en el PC, sin conectarse al equipo remoto.

## Qué significa cada estado

| Estado local | Qué se sabe | Siguiente paso seguro |
|---|---|---|
| Propuesta sin enviar | No se han enviado bytes. | Abrir `/equipos enviar ver <id>` y revisar/confirmar si todavía corresponde. |
| Propuesta vencida | El plazo pasó antes de autorizar el envío. No implica que haya llegado código. | Revisar el detalle local; no se crea un reemplazo automáticamente. |
| Oferta o acuse incierto | La respuesta no demuestra cuánto recibió el nodo. | Consultar el detalle y conciliar antes de reanudar. |
| Transferencia parcial | Se conservan los bytes del último acuse validado; el resto no se da por recibido. | Revisar el detalle y volver a aprobar explícitamente cualquier reanudación. |
| Paquete recibido | El nodo confirmó y validó el paquete. Esto **no** significa que se haya iniciado una compilación o agente. | Una operación posterior requiere su propia propuesta y confirmación. |
| Seguimiento incompleto cerrado | Puede quedar una copia parcial en el equipo. | Inspeccionarla manualmente; el informe no consulta ni borra esa copia. |

El informe usa el historial local y distingue una propuesta de una transferencia autorizada. El avance se basa únicamente en acuses que coinciden con el commit y digest guardados; si no hay un acuse válido, se muestra como desconocido. Una transferencia vencida no se reanuda automáticamente.

El informe conserva todas las transferencias no resueltas, pero los totales de transferencias ya cerradas cubren solo la ventana local visible (los 50 cierres más recientes). Una vista vacía no demuestra que no haya copias remotas antiguas.

Si el PC se apaga, el envío local se detiene. Puede quedar una copia parcial en el equipo. La reanudación necesita una confirmación explícita y volver a validar permiso, paquete y estado local. Este informe no autoriza apagar equipos ni modifica permisos.

Las propuestas vencidas se separan de las pendientes. La vista global incluye el prefijo del proyecto junto a cada elemento; `/equipos enviar ver <id>` debe ejecutarse con ese proyecto seleccionado. No se muestran nombres de host, rutas, claves ni contenido del usuario.
