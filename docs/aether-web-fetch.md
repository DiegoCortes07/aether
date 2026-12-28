# Lectura web segura en Aether

`web_fetch` lee una página pública para aportar su texto y una cita al turno normal del chat. La lectura no se ejecuta si Aether está sin conexión o la preferencia web está en «solo local».

## Recorrido

1. Aether valida la URL sin DNS durante la propuesta; solo acepta las reglas de salida de `egress.rs`.
2. Al ejecutar, resuelve el host y comprueba que todas las direcciones sean públicas.
3. La conexión HTTPS queda fijada a esas direcciones comprobadas. No usa proxy, cookies, credenciales ni sigue redirecciones.
4. Solo acepta `text/html` o `text/plain`, con un límite de 256 KiB y tiempos de espera acotados. Las respuestas y errores no exponen diagnósticos crudos al modelo.
5. El contenido se reduce a texto visible y una cita con el título y la URL admitida.

## Límites

- Solo se admiten URLs HTTPS literales del mensaje del usuario o procedentes de las fuentes estructuradas de `web_search` en ese mismo turno (hasta 2 páginas por turno).
- La validación de propuesta no resuelve nombres ni inicia solicitudes.
- Las redirecciones se rechazan en vez de seguirlas; cada destino tendría que pasar la política de salida de nuevo.
- No se procesan archivos, páginas binarias ni contenido de más de 256 KiB.
- La cancelación se comprueba antes de resolver y después de leer; una solicitud en curso queda acotada por el tiempo de espera de red.
