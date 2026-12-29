# Envío de código desde el chat

Antes de mostrar la tarjeta, Aether pregunta al nodo qué commits tiene (`sources`). Si ya tiene el commit elegido, no envía código. Si falta, solo usa como base un commit del espejo de Git, no uno recibido en un envío anterior. Sin base conocida, el paquete incluye todo el historial alcanzable, incluso archivos borrados. Si la inspección lo rechaza, no se envía.

La misma confirmación cubre el trabajo y el paquete mostrado. Aether vuelve a comprobar el equipo al confirmar. Antes de enviar, compara el paquete y el destinatario con lo aprobado. Si durante la preparación cambia la cuenta, la dirección, el puerto o el permiso del proyecto (incluso si se retira y se vuelve a conceder), se descarta el envío. Pide de nuevo el trabajo para revisar otra tarjeta.

## Si hay un envío pendiente

El chat no cancela una propuesta vigente ni descarta una transferencia que aún puedes reanudar. Antes de consultar de nuevo esa cuenta, resuelve el envío desde el proyecto que lo creó con `/equipos enviar lista` y `/equipos enviar ver <id>`. Si otra ventana está comprobando el equipo, espera a que termine antes de preparar el envío.

## Nodos anteriores

El chat necesita `sources` tanto para compilar como para usar agentes. Si falta, Aether no supone que la máquina tenga el commit ni envía todo el historial como alternativa. Actualiza el nodo con el instalador y vuelve a pedir el trabajo. La compatibilidad de las órdenes manuales con sus respectivas versiones del nodo no cambia.
