# Recibir un commit sin publicar una rama

El nodo Linux solo acepta objetos Git cuando el operador añade `"allowImport": true` **al proyecto y a la cuenta correspondientes** en la [política de compilación](node.md) o la [de agente](agent.md). Si se omite o es falso, `put` se rechaza antes de crear archivos. Los permisos no se comparten entre cuentas. La presencia de `put` en `hello` no concede permiso.

## Qué recibe la máquina

Una petición `{"v":1,"op":"put","rid":…,"upload":{…}}` identifica `machine`, `role`, `project`, `commit`, `base` opcional, `run`, `sha256`, `bytes`, `expires_ms`, `offset`, `data` y `chunk_sha256`. La huella del paquete completo no sustituye la de cada bloque. Se usa Base64 estándar con relleno; máximo 512 KiB decodificados por bloque y 100 MiB por paquete. No se recibe un comando ni una ruta de destino.

Con [`sources`](node.md#protocolo-v1) el cliente averigua antes qué commits tiene la cuenta y envía solo los que faltan. Antes de enviar código, pregunta con un bloque vacío. Si se especifica una base, debe existir en el espejo local. La respuesta contiene `run`, `project`, `commit`, `sha256`, `bytes`, `next_offset` y `complete`. Al reanudar, se comprueba la identidad y se continúa en el último desplazamiento persistido. Si todos los bytes ya llegaron pero faltó la confirmación final, la consulta puede terminar de validar el paquete.

## Aislamiento y límites

- Cada cuenta mantiene su propia cuarentena privada. El nodo admite dos transferencias incompletas y hasta 200 MiB declarados en curso. El plazo del protocolo es como máximo una hora. Al recibir datos retira preparaciones incompletas caducadas; no elimina automáticamente las importaciones completadas.
- Se comprueba el SHA-256 antes de importar. Solo para envíos incrementales se copia el almacén de objetos del espejo local (sin enlaces, hasta 8 GiB y un millón de entradas) y se exige que la base sea antecesora. La copia puede tardar: el límite de 60 segundos por proceso Git **no** limita esa copia ni la suma de procesos. Reserva espacio también para la descompresión y los checkouts.
- Se usa un repositorio bare aislado, sin plantillas del usuario, hooks ni protocolos de red. Tras `index-pack --strict`, la comprobación del commit y su conectividad, se publica **solo dentro de la cuenta** por renombrado a `imports/<project>/<commit>.git`. No se modifican el espejo, sus referencias ni la copia del PC.
- Para la cuenta de agente, una transferencia válida de hasta 100 MiB puede superar el límite de 64 MiB **por archivo** de su unidad. Antes de publicar esa importación se vuelven a empaquetar solo los objetos alcanzables desde el commit pedido, con objetivo de 48 MiB por paquete. Si no caben (p. ej., un objeto indivisible demasiado grande), no se publica la copia. Se vuelve a comprobar la conectividad. La reanudación conserva la huella del paquete de transporte, no la de los archivos internos de Git. Reserva espacio para ambas representaciones durante este paso.
- Ni recibir ni confirmar la importación ejecuta el proyecto. El inicio de un trabajo requiere otra aprobación. La máquina, función, proyecto y commit deben coincidir para usar esa copia. Si se retira el permiso, la política vuelve a admitir únicamente el espejo administrado.

Las pruebas de protocolo, reanudación y Git aislado están escritas para Linux; quedan pendientes de ejecución en una máquina autorizada.
