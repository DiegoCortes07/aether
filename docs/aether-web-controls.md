# Controles de búsqueda web

Consulta `/web` para ver el modo, el proveedor preferido y el último motivo local de decisión. La configuración guarda solo una referencia a un archivo de clave; Aether no pide, imprime ni copia el contenido de la clave en el chat.

## Uso rápido

| Acción | Comando |
|---|---|
| Ver estado seguro | `/web` o `/web status` |
| Modo automático en chat (predeterminado) | `/web modo auto` |
| Preguntar antes de buscar | `/web modo preguntar` |
| Buscar siempre (chat y misiones) cuando la política lo permita | `/web modo siempre` |
| No salir a internet | `/web modo local` |
| Elegir proveedor | `/web proveedor auto`, `/web proveedor exa` o `/web proveedor tavily` |
| Referenciar un archivo local de clave | `/web clave-archivo <ruta-absoluta>` |
| Quitar la referencia al archivo | `/web sin-clave` |
| Probar la conexión explícitamente | `/web probar` |

La prueba corre en segundo plano y no bloquea la entrada. No se ejecuta en modo plan, con `AETHER_OFFLINE=1` ni en modo local. La respuesta solo indica si la conexión fue útil; los diagnósticos crudos del proveedor y las claves no se muestran.

Después de elegir una respuesta, la banda de acciones ofrece «Buscar en internet»; Alt+W la activa. Para la respuesta más reciente también ofrece «Reintentar búsqueda» y «Cambiar de proveedor» (Alt+Shift+R y Alt+Shift+P). Si eliges una respuesta anterior, «Buscar en internet» solo prepara `Buscar en internet: <pregunta original>` en el borrador para que lo revises: no lo envía ni adjunta imágenes o contexto de voz. También se pueden enviar los textos exactos de decisión en el chat. Aether vuelve a validar la pregunta más reciente apta antes de actuar; no reenvía texto arbitrario ni cambia de proveedor en silencio.

En columnas estrechas, **◎ Web**, **⟳ Reintentar** y **⇄ Cambiar** abrevian las mismas acciones. Si solo caben los símbolos, **↻** sigue siendo regenerar texto y **⟳** reintenta la búsqueda web.

## Privacidad

- No pegues una clave en `/web`, `/key` ni en un mensaje. Configura un archivo local protegido por el sistema operativo y pasa solo su ruta absoluta.
- La ruta se procesa como argumento de comando local: no se añade al historial de mensajes, al transcript ni a los mensajes del modelo; Aether tampoco la repite en la respuesta.
- `/web` y `/status` no muestran la ruta ni el contenido del archivo.
- La configuración vive en el directorio privado de datos de Aether. Un archivo de configuración inválido falla cerrado a modo local.
