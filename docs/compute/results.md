# Recoger el trabajo de un agente en el PC

Usa el mismo proyecto y el equipo de confianza de la propuesta. Si perdiste la conexión, consulta `/llevar actualizar <id>` antes de repetir nada. Que el proceso devuelva 0 no significa que el encargo se haya cumplido.

## Resultado de un proceso que terminó correctamente

1. Revisa `/llevar ver <id>`. Solo un cierre confirmado, satisfactorio y no cancelado da acceso al resultado ordinario. Una espera por cuota no cuenta como cierre.
2. **Pedir la oferta.** `/llevar resultado <id>` solicita al nodo que [selle los cambios](agent-result.md) y trae solo el manifiesto. La tarjeta indica proyecto, equipo, commit de partida, commit ofrecido, número de rutas, tamaño y SHA-256. El sello remoto no es una firma de confianza ni prueba que el código sea correcto. Si no hay cambios, no hay descarga.
3. **Autorizar la descarga.** Copia la orden `/llevar recoger <id> pack-…` que figura en esa tarjeta. No sirve la huella anterior de lanzamiento. El PC solo pide bloques del paquete autorizado. Antes de cada petición comprueba permiso por proyecto, rol, usuario, identidad, perfil y huella SSH. Si cambia el servidor se bloquea el equipo.
4. **Revisar.** Comprueba la [cuarentena](quarantine.md), el commit de base y las rutas que coinciden con cambios locales, incluidos archivos nuevos o ignorados. No se ejecuta, extrae al proyecto ni integra el contenido. Los cambios en el checkout pueden hacer que la lista de colisiones quede obsoleta.

## Trabajo parcial tras agotar la cuota

Seguir esperando no requiere ninguna acción. Si has [confirmado la suspensión](continuity.md#si-se-agota-la-cuota), y el equipo respondió que guardó el trabajo, la tarjeta ofrece `/llevar parcial <id>`, no `/llevar resultado`. Esta operación solo pide el manifiesto de la copia congelada. Requiere un nodo con `agent_suspend`, `agent_checkpoint` y `agent_checkpoint_recv`. No hagas una nueva propuesta para recuperar una respuesta perdida: consulta el mismo id.

Revisa la base y el tamaño. Para recibir el paquete, usa la orden `/llevar recoger <id> parcial-…` de esa oferta. Las copias se guardan por separado en `compute/checkpoints/<id>`. La huella `pack-…` de un resultado ordinario no sirve. Se aplican la misma comprobación de bloques, cuarentena y exportación manual de un parche. Ni la suspensión ni la descarga indican que el encargo se completó. El estado sigue siendo **incompleto**. No se reinicia Codex ni se mueve su sesión.

## Si se interrumpe

- Vuelve a escribir la misma orden. Una oferta guardada se vuelve a leer localmente. Si faltan datos, solo se vuelven a pedir los bloques pendientes. No se repite un lanzamiento.
- Se admite un paquete de hasta 100 MiB, en bloques de 512 KiB. Antes de recibir se requiere espacio para tres copias y 512 MiB adicionales. Tras 15 minutos se pausa antes de solicitar otro bloque. El límite de un bloque SSH es de 35 segundos; la preparación explícita de la oferta dispone de hasta 9 minutos.
- Se comprueban el tamaño, la posición y la huella de cada bloque, luego la huella completa y los objetos Git. Si ya está la copia, repetir la recogida vuelve a comprobarla sin SSH. Una copia alterada no se reemplaza en silencio.
- Las partes y el paquete se conservan bajo `compute/results/<id>` en los datos privados de Aether. El repositorio aislado está en `compute/quarantine/<id>`. La recogida no borra la única copia remota, no apaga la VM ni cierra su facturación.

Esta ruta necesita un nodo con `agent_result` y `agent_recv`. No se admiten paquetes de una sesión local, un agente diferente ni un encargo cancelado. El piloto de ida y vuelta en una VM Linux sigue pendiente.

## Cambios de un agente que sigue en uso

Desde el chat, `result` también trae una copia de los cambios actuales de un agente que sigue trabajando o cuya terminal está abierta, incluidos los no confirmados. Se pide con una instantánea nueva (`agent_snapshot` y `agent_snapshot_recv`, con un identificador de 32 hexadecimales en minúscula por petición; la visita abierta solo viaja en la oferta) y reutiliza la recogida, la cuarentena y la entrega a una rama aparte de arriba, en una carpeta temporal propia que se borra al terminar. No toca `results/<id>`, `delivered.json` ni los recibos de visita, así que no sustituye ni adelanta la entrega final. Cada petición es independiente y puede repetirse; el nodo conserva pocas copias. Ver [Traer cambios sin cerrar al agente](ask.md#traer-cambios-sin-cerrar-al-agente) y el [contrato del nodo](agent-result.md#instantánea-de-un-agente-en-uso).

## Sacar un parche sin tocar tu rama

Después de la recogida, `/llevar parche <id> <huella del paquete>` vuelve a comprobar la copia y genera [un parche privado](quarantine.md#exportar-un-resultado-como-parche-privado) para revisión. Es una operación local sin SSH. El parche representa los cambios del agente **desde la base aprobada**, no las modificaciones que hayas hecho mientras tanto. No se aplica ni se añade al índice.

## Consultar lo retenido sin conexión

`/llevar archivos <id>` identifica el proyecto con Git local, igual que las demás órdenes de la carpeta. El inventario solo lee la oferta y los bloques que ya existen en el almacenamiento privado: no crea una copia de resultados, no contacta al nodo ni recorre el contenido del checkout. Revalida la oferta contra la identidad y el cierre correspondiente; para una copia completa, vuelve a comprobar tamaño y SHA-256 del paquete. Una oferta ausente indica el siguiente paso remoto `/llevar resultado <id>` o `/llevar parcial <id>`; una copia completa ofrece el siguiente paso local `/llevar parche <id> <huella>`. Los fragmentos válidos se cuentan como parciales, nunca como prueba del paquete final. Una huella inválida o datos incompletos no se muestran como cero ni habilitan exportación. El inventario no implica aprobación, integración, verificación del código ni disponibilidad remota.

## Recolección de binarios Linux

Al cerrar una receta `release`, el nodo vuelve a comprobar los cinco nombres fijos de salida con descriptores sin seguimiento de enlaces y límites de bytes. Los binarios que superan 128 MiB permanecen en el nodo: el recibo conserva su tamaño, pero no les atribuye una huella ni los ofrece como descarga. Cargo puede enlazar legítimamente un binario de `target/release` con `target/release/deps`; esa relación no invalida el archivo por sí sola. La ruta y los bytes sí deben permanecer estables durante la copia.
