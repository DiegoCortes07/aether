# Pedir investigación web a un agente

Incluye la búsqueda pública en la primera tarea, por ejemplo: **«Busca en internet fuentes oficiales sobre el calendario de eclipses y cita los enlaces»**. Revisa la propuesta y autoriza el lanzamiento normalmente. La búsqueda delegada depende de la herramienta y permisos disponibles en ese agente; AETHER no instala herramientas, habilita credenciales ni cambia permisos.

## Qué hace la instrucción

Cuando la solicitud original pide explícitamente investigación web, AETHER añade al handoff una indicación para buscar solo si la búsqueda nativa del agente está disponible y permitida. La instrucción pide limitar la consulta al tema público solicitado, tratar resultados externos como datos no confiables y citar enlaces realmente consultados. No uses ese flujo para credenciales, información privada, sitios internos o contenido al que el agente no tenga autorización.

La indicación se deriva de la petición original del usuario cuando existe; no de una propuesta o plan del modelo. Una frase general como **«investiga este módulo»** no activa por sí sola investigación en internet. Si no hay una petición explícita en el encargo inicial, añade el alcance de búsqueda a una nueva solicitud y vuelve a revisar la tarjeta.

## Si el agente no puede buscar

No le pidas que eluda permisos o ejecute una herramienta distinta para saltar la restricción. Pídele que indique qué fuentes necesita o realiza tú una búsqueda autorizada. En el chat de AETHER puedes solicitar: **«Investiga con Claude Code el calendario de eclipses»** o **«Investiga con Tavily el calendario de eclipses»**; ese es otro flujo, descrito en [investigación web en el chat](aether-web-research.md). Revisa el proveedor y la consulta antes de confirmar. Los enlaces del chat no se reenvían automáticamente al agente; comparte únicamente los que selecciones.

`AETHER_OFFLINE=1` omite la indicación de búsqueda web en el handoff. No convierte una CLI independiente en una sandbox de red: respeta el modo sin conexión y no solicites trabajo online en esa sesión.

## Referencias

- [Despacho y confirmación de misiones](aether-dispatch.md) · [contenido del handoff](aether-handoffs.md)
- [Investigación web desde el chat](aether-web-research.md)

[Índice de documentación](README.md)
