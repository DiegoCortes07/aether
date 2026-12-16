# Conversar con un servidor local

Elige `/provider local` si el texto del chat debe ir a un servidor de este equipo. Aether no instala el modelo, no inicia el servidor y no necesita una clave. El servicio debe aceptar solicitudes compatibles con **Chat Completions**.

## Primera conexión

1. Inicia el servidor por separado y anota el nombre exacto de un modelo disponible.
2. Si el servicio escucha en `http://127.0.0.1:11434/v1`, abre Aether sin cambiar la URL. Para otro puerto, define la base **antes** de abrirlo.
3. En el chat, escribe `/provider local` y luego `/model nombre-del-modelo`. También puedes indicar el modelo al iniciar mediante `AETHER_LOCAL_MODEL`. No hay un modelo local predeterminado.
4. Envía una pregunta breve. Si falla, revisa el puerto, la ruta y el identificador en el servidor. No se deriva el chat a otro proveedor.

Ejemplo para un servicio en el puerto 1234. Sustituye `mi-modelo` por el nombre que te muestra el servicio.

```powershell
$env:AETHER_LOCAL_URL = 'http://127.0.0.1:1234/v1'
$env:AETHER_LOCAL_MODEL = 'mi-modelo'
aether
```

```sh
AETHER_LOCAL_URL=http://127.0.0.1:1234/v1 AETHER_LOCAL_MODEL=mi-modelo aether
```

Si descargaste el ejecutable sin npm, usa `aether-tui` en lugar de `aether`. Las variables no sustituyen la selección de `local` en `/provider`.

## Qué direcciones acepta

| Base | Resultado |
|---|---|
| `http://localhost:1234` | Se normaliza a `http://127.0.0.1:1234/v1/chat/completions`. |
| `http://[::1]:1234/v1` | Bucle local IPv6; se añade `/chat/completions`. |
| `http://127.0.0.1:1234/api/v1` | Se respeta la ruta base. No añadas tú el sufijo del chat. |
| HTTPS, red local, nombres de otras máquinas, credenciales, parámetros o fragmentos | Se rechazan antes del envío. |

Solo se admite HTTP en `127.0.0.1`, `localhost` o `[::1]`. Si indicas un puerto debe estar entre 1 y 65535. No se permiten segmentos `.` o `..` ni escapes con `%`.

## Hasta dónde llega el modo local

`auto` no selecciona este motor. El chat local no tiene alternativa en la nube y AETHER no le busca un lector remoto de imágenes. Esto no aísla tu servidor, los [agentes](aether-dispatch.md), los [servidores MCP](aether-mcp.md) ni otras operaciones que autorices. Comprueba cómo procesa y registra los mensajes el servicio elegido. El texto de esta ruta compatible es [volátil](portable-conversation.md).

Código: [validación de la base](../src-tauri/src/assistant_local.rs), [cliente compatible](../src-tauri/src/assistant_compat.rs) y [lector de imágenes](../src-tauri/src/assistant/image_reader.rs).
