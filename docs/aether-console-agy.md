# Consola nativa de AGY en el chat

En un turno normal con proyecto local identificado, AGY recibe su herramienta nativa `run_command` junto con el servidor MCP de Aether. No tienes que abrir otra terminal, activar un modo ni copiar un código.

## Ejecución

1. La sesión ACP se inicia en la carpeta del proyecto y AGY recibe esa misma ruta con `--add-dir`. El perfil temporal vive en un directorio privado de Aether. Si no se indica `Cwd`, se usa la carpeta de la sesión; una ruta diferente no se acepta.
2. Aether comprueba el identificador de la sesión y de la llamada, los parámetros anunciados y los enviados con la solicitud de permiso. El título no es el comando. La espera de AGY antes de devolver el control no concede permiso para otra ejecución.
3. Una consulta rutinaria reconocida puede resolverse sin preguntar. Cuando hace falta autorización, la tarjeta del chat muestra la carpeta y el comando exactos. Solo se usa el permiso de una ejecución. Un rechazo, la cancelación o un cambio del comando no conceden ningún permiso.
4. El modelo recibe el resultado y puede seguir con la petición. Para trabajos largos, Aether ofrece [procesos supervisados](aether-chat-processes.md).

A veces AGY informa de una lectura que ya completó sin enviar una solicitud de permiso ACP. Aether distingue ese resultado de una autorización: solo reconoce consultas concretas de lectura, no las vuelve a ejecutar y no concede permiso para otra llamada.

No se reanuda ni se guarda el cursor de AGY en estos turnos. No se reutiliza un proceso del proveedor de otro turno. El permiso no alcanza a otras sesiones, comandos, misiones ni herramientas nativas.
