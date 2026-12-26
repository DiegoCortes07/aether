# Ver y detener procesos del chat

Usa **`/processes`** o escribe «qué procesos están activos». Cada operación en curso tiene un identificador como `p1`, una descripción y el tiempo transcurrido. El identificador pertenece a esta instancia de AETHER, no al sistema operativo.

| Quiero… | Escribo… |
|---|---|
| Ver la lista mientras el chat trabaja | `/processes` |
| Consultar la salida reciente de un proceso local | `/processes p1` |
| Detener exactamente ese trabajo | `/kill p1` o «cancela el proceso p1» |
| Detener un servidor sin recordar su identificador | «mata el servidor»; si hay varios, elige uno de los identificadores que muestra el chat. |

Estos controles no inician una conversación con el modelo, no responden a una confirmación pendiente y no aceptan un PID externo. No uses `/stop`: ese comando es para agentes.

## Publicar ramas

Pide «sube la rama mejoras a origin, sin PR». La publicación sigue revisando el destino, los commits salientes, las rutas sensibles y tu confirmación. Una vez autorizada, el chat te da el identificador de la operación. Puedes detenerla durante los pasos de Git; no se muestran las salidas de autenticación.

**Cancelar no equivale a deshacer.** Si Git ya envió cambios o creó una PR, detener el proceso no los retira. Comprueba el estado del remoto antes de repetir la operación.
