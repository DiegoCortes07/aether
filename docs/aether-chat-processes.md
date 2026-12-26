# Ver y detener procesos del chat

Usa **`/processes`** o escribe «qué procesos están activos». Cada operación en curso tiene un identificador como `p1`, una descripción y el tiempo transcurrido. El identificador pertenece a esta instancia de AETHER, no al sistema operativo.

| Quiero… | Escribo… |
|---|---|
| Ver la lista mientras el chat trabaja | `/processes` |
| Consultar la salida reciente de un proceso local | `/processes p1` |
| Detener exactamente ese trabajo | `/kill p1` o «cancela el proceso p1» |
| Detener un servidor sin recordar su identificador | «mata el servidor»; si hay varios, elige uno de los identificadores que muestra el chat. |

Estos controles no inician una conversación con el modelo, no responden a una confirmación pendiente y no aceptan un PID externo. No uses `/stop`: ese comando es para agentes.

## Probar un proyecto sin abrir otro agente

1. Escribe «Levanta el servidor de mi tienda con npm run dev» o «Compila el proyecto con cargo build --release». Si hay varios proyectos, indica el nombre o la carpeta.
2. Revisa el **comando**, la **carpeta** y el **programa** en la confirmación. Solo una aprobación escrita en el mismo chat lo inicia. El proyecto debe estar autorizado, fuera del modo plan y permitir ediciones y ejecución local.
3. AETHER anuncia el identificador y el PID. Que el proceso haya arrancado no significa que el puerto ya responda: mira `/processes p1` para ver la salida. Al terminar, el chat informa del resultado.

| Proyecto | Servidor | Compilación |
|---|---|---|
| npm, pnpm, Yarn o Bun | Scripts `dev`, `start`, `serve` y `preview`. Ejemplo: `npm run dev -- --port 5173`. | Script `build` |
| Node.js | `node server.js`, `node server.mjs`, `node app.js`, `node index.js` | — |
| Rust | `cargo run` o `cargo run --release` | `cargo build`, `--release` o `--workspace` |
| Go | `go run .` | `go build`, `go build .`, `go build ./...` |
| .NET | `dotnet run` | `dotnet build`, con `-c Debug` o `-c Release` opcional |
| Archivos estáticos | `python -m http.server 8000` (solo 127.0.0.1) | — |

No se aceptan cadenas de shell, redirecciones ni rutas arbitrarias de ejecutables. Los scripts del proyecto **sí ejecutan código con tus permisos** y deciden qué puertos abrir. Usa solo proyectos de confianza. El servidor estático comparte el contenido de la carpeta: elige una carpeta pública sin secretos.

Solo hay una operación de fondo por repositorio a la vez. El proceso sigue vivo aunque termine el turno. Cerrar AETHER detiene los procesos locales del chat. No guarda un registro completo de su salida ni la envía automáticamente al modelo.

## Publicar ramas

Pide «sube la rama mejoras a origin, sin PR». La publicación sigue revisando el destino, los commits salientes, las rutas sensibles y tu confirmación. Una vez autorizada, el chat te da el identificador de la operación. Puedes detenerla durante los pasos de Git; no se muestran las salidas de autenticación.

**Cancelar no equivale a deshacer.** Si Git ya envió cambios o creó una PR, detener el proceso no los retira. Comprueba el estado del remoto antes de repetir la operación.
