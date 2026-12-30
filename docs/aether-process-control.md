# Control de procesos desde Aether

`stop_process` permite al modelo proponer la detención de un proceso que Aether registró en esta conversación. La propuesta siempre requiere una confirmación explícita del usuario; el identificador no es un PID y no permite controlar programas ajenos.

## Uso

1. Consulta `background_status` para conocer los identificadores activos, por ejemplo `p3`.
2. El modelo puede proponer `stop_process` con `{ "id": "p3" }`.
3. Revisa la tarjeta y confirma o rechaza. Si confirmas, Aether vuelve a comprobar que sigue siendo el mismo proceso activo de esta conversación antes de pedir que se detenga.

Si el proceso terminó, cambió de conversación o ya se está deteniendo, la propuesta caduca y no actúa sobre otro proceso. Para volver a intentarlo, consulta el estado actual y genera una propuesta nueva.

## Alcance y límites

- Solo acepta el identificador completo `pN` de un proceso vivo que Aether haya registrado para la conversación actual.
- No acepta PID del sistema operativo, coincidencias parciales ni argumentos adicionales.
- Una entrada del registro sin conversación asociada no se puede detener con esta herramienta.
- La solicitud cooperativa se envía al propietario del proceso. Aether conserva la contención y limpieza del hijo; esta herramienta no ejecuta un `kill` del sistema ni conserva referencias fuertes que prolonguen la vida del proceso.
- `/kill`, `/processes` y `background_status` conservan su comportamiento actual. La confirmación de `stop_process` es independiente de una solicitud textual posterior.
