# Detener agentes desde el chat

«Detén a todos los agentes», «Detén también a todos los agentes» y variantes como «Para todas las terminales» no detienen terminales ni solicitan una aprobación en bloque. AETHER consulta la lista actual del host de Radar y pregunta a cuál incluir. Muestra la referencia exacta `t-ID`, el nombre del agente y, si Radar observó actividad en la sesión vinculada a esa terminal, el último estado de trabajo observado. Estar activa o no emitir texto no demuestra que una terminal esté trabajando o en reposo. Si no hay datos vinculados, el estado es desconocido. Esta consulta no verifica el árbol de trabajo: «cambios sin commitear: desconocidos» no significa que esté limpio. No se leen pantallas ni archivos de los agentes ni se ejecuta Git.

1. Escribe `incluye t-ID` usando una referencia de la lista. No se aceptan nombres aproximados, múltiples referencias ni agentes aparecidos después de la consulta.
2. AETHER vuelve a consultar el host. Si el agente sigue disponible, muestra la tarjeta de parada para esa única terminal. Escribe `sí` para confirmar o `no` para cancelar. Una aprobación hablada no ejecuta esta parada.
3. Si quieres detener otro agente, pide una lista nueva. No se guarda una cola de paradas. Mientras esté abierta la aclaración, `sí`, `todas` o `hazlo con todos` no eligen a nadie; escribe `no` para salir sin detener a nadie. Si caduca, pide una lista nueva.

Las terminales terminadas, protegidas, ocultas o sin agente no se incluyen. Un fallo de consulta no utiliza una lista anterior. La parada conserva las comprobaciones ordinarias de propietario y permisos y su auditoría. Para un agente ya identificado, `/stop <agente>` conserva su funcionamiento habitual. Este flujo no es la parada de la actividad propia de AETHER.
