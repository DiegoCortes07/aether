# Control de procesos desde Aether

`stop_process` detiene un proceso que Aether registró en esta conversación. En el chat interactivo actúa con tu petición, sin tarjeta; en el modo supervisado propone y espera tu confirmación.

La misma herramienta cierra un programa de tu PC con su `pid` y su `name`: lee [Cerrar un programa](aether-equipo.md#cerrar-un-programa). Lo que sigue trata de los procesos del chat.

## Uso

1. Consulta `background_status` para conocer los identificadores activos, por ejemplo `p3`.
2. El modelo puede proponer `stop_process` con `{ "id": "p3" }`.
3. En el modo supervisado, revisa la tarjeta y confirma o rechaza. Antes de pedir que se detenga, Aether vuelve a comprobar que sigue siendo el mismo proceso activo de esta conversación.

Si el proceso terminó, cambió de conversación o ya se está deteniendo, la propuesta caduca y no actúa sobre otro proceso. Para volver a intentarlo, consulta el estado actual y genera una propuesta nueva.

## Alcance y límites

- `id` solo acepta el identificador completo `pN` de un proceso vivo que Aether haya registrado para la conversación actual.
- No acepta coincidencias parciales, ni `id` junto con `pid` y `name`.
- Una entrada del registro sin conversación asociada no se puede detener con esta herramienta.
- La solicitud cooperativa se envía al propietario del proceso. Aether conserva la contención y limpieza del hijo; para un proceso del chat no se usa un `kill` del sistema ni se conservan referencias fuertes que prolonguen la vida del proceso.
- `/kill`, `/processes` y `background_status` conservan su comportamiento actual. La confirmación de `stop_process` es independiente de una solicitud textual posterior.
