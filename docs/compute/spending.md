# Gasto local y simulación segura

`/gasto` mantiene un ledger local en `runs.db`. No consulta cuentas, credenciales, precios actuales, saldos de proveedores ni instancias; ningún comando activa gasto real. El único proveedor implementado es `Fake`, que crea recursos simulados en la base local.

## Sintaxis

- `/gasto` o `/gasto status`: muestra topes, créditos manuales y simulaciones.
- `/gasto help`: muestra la gramática completa.
- `/gasto limit global USD <micro-unidades>` y `/gasto limit provider:fake USD <micro-unidades>`: configura topes brutos. Cada importe es un entero en millonésimas de la moneda (`1000000` = `1.000000`).
- `/gasto quote <proveedor> <oferta> <horas> <micro/h> <fijo-micro> <MONEDA>`: calcula una estimación local con aritmética entera. No valida que exista la oferta ni que la tarifa sea actual.
- `/gasto simulate <id-simulación> <oferta> <horas> <micro/h> <fijo-micro> <MONEDA> <fin-ms-UTC>`: crea una simulación local Fake con id idempotente y fecha límite explícita. Requiere un tope global para la moneda; el tope global y el de proveedor se reservan atómicamente contra el bruto, sin descontar créditos. El alcance máximo es 24 horas.
- Añade `full` al final de `simulate` para exigir cobertura manual completa. Si no cabe, la transacción revierte antes de crear siquiera el recurso Fake.
- `/gasto reconcile <id-simulación>`: reconcilia la simulación local. No reintenta crear recursos ni sustituye una respuesta incierta.
- `/gasto stop <id-simulación>`: detiene solo el recurso Fake local. No detiene recursos reales.
- `/gasto recovery`: inspecciona topes brutos, filas inciertas, límites vencidos, reservas retenidas y recursos Fake huérfanos. Es solo lectura; muestra coste bruto, plazo, causa y caminos manuales.
- `/gasto recovery reconcile <id-simulación>` y `/gasto recovery stop <id-simulación>`: acciones explícitas sobre una única identidad Fake. La primera solo consulta el token idempotente; la segunda libera cobertura únicamente tras constatar o confirmar una parada Fake.
- `/gasto credit <proveedor> <concesión> <MONEDA> <micro> <vence-ms-UTC> <cobertura>`: registra una concesión ingresada manualmente como `pending`; no se cuenta como saldo disponible.
- `/gasto confirm-credit <concesión> <cargos-incluidos-hasta-ms-UTC>`: registra confirmación manual y una primera lectura fechada usando el importe de la concesión. El corte puede ser pasado; el crédito no reduce el tope bruto ni equivale a una consulta de factura.
- `/gasto credit-reading <concesión> <saldo-micro> <corte-ms-UTC>`: registra otra lectura manual, fechada e idempotente por concesión/corte. Una lectura de más de 24 horas no es utilizable; los saldos pendientes, vencidos o atrasados nunca se cuentan.
- `/gasto settle <id-simulación> <concesión> <id-factura> <micro> <cargos-incluidos-hasta-ms-UTC>`: registra una factura manual con id único, libera su reserva únicamente al liquidar y descuenta el cargo solo si el corte de la lectura todavía no lo incluye. Repetir el mismo id/datos no duplica el cargo; el mismo id con datos distintos se rechaza.
- `/gasto stop-all`: detiene solo recursos Fake locales. No es una orden para Google.
- `/gasto google-plan <horas> <máquina-micro/h|?> <GPU-micro/h|?> <disco-activo-micro/h|?> <disco-retenido-micro/h|?> <salida-micro|?> <fin-ms-UTC>`: arma un plan offline con partes separadas y fecha final de revisión, hasta 72 h. `?` produce un total desconocido, no un precio cero ni actual.
- `/gasto google-readback <id-manual>`: devuelve una lista de comprobación manual sin consultar la nube.
- `/gasto manual crear taller +2h`: prepara un registro con todos los estados desconocidos. Cambia `taller` por un alias sin secretos. El corte es un plazo para revisar, no un temporizador: se fija al generar el borrador y la confirmación muestra el instante exacto en milisegundos UTC. También se admite `+Nh` al revisar.
- `/gasto manual ayuda` y `/gasto manual lista [página]`: muestran la gramática o las obligaciones informadas por la persona, sin modificar el registro de obligaciones. `/gasto manual` abre la lista ordenada por corte, con las obligaciones abiertas primero y hasta 50 elementos por página.
- `/gasto manual crear <alias> <corte-ms-UTC> <running|stopped|unknown> <active|retained|none|unknown> <reserved|released|unknown> <open|checked|unknown>`: prepara un registro de VM manual. Copia y vuelve a escribir la confirmación exacta que se muestra para guardarlo.
- `/gasto manual revisar <alias> <revision> <corte-ms-UTC> <vm> <discos> <ip> <cargos>`: prepara una nueva revisión mediante estados que comprobaste fuera de Aether. Confirma con el comando exacto del borrador; una revisión antigua no puede sobrescribir datos nuevos.
- `/gasto manual cerrar <alias> <revision>`: solo prepara el cierre cuando el último registro dice `stopped`, `none`, `released` y `checked`. El usuario debe revisar por separado VM, discos, IPs y cargos; vuelve a confirmar explícitamente para marcarla cerrada.

El ledger de `/gasto manual` es una lista de compromisos reportados localmente, no evidencia de Google ni un monitor de facturación. Usa un alias propio; no pegues IDs de recursos, claves, sesiones ni credenciales. El corte vencido significa que corresponde revisar, nunca que la VM se detuvo o dejó de facturar. Los registros no se cierran ni expiran solos. `stop` y `stop-all` siguen afectando únicamente a Fake.

El estado de créditos distingue importe registrado, reservado y disponible. Las lecturas tienen un corte en milisegundos UTC. Reservas activas se restan hasta que se liquida una factura; una factura con cobertura posterior al corte se resta una sola vez, mientras que una lectura más nueva que ya la incluye no la vuelve a restar. Una lectura de más de 24 horas, una concesión pendiente o vencida, o una concesión sin confirmación manual tiene disponible cero. No se infiere saldo para un proveedor sin una concesión manual válida. Las reservas de créditos nunca reducen el tope bruto.

## Límites y comportamiento

El registro y las reservas usan transacciones SQLite serializadas, de modo que simulaciones concurrentes comparten el mismo tope y crédito disponible. Una creación Fake incierta conserva su reserva hasta reconciliar, liquidar o detener el recurso Fake; no se repite ni reemplaza automáticamente. Si falta la identidad Fake o no hay prueba de parada, `recovery`, `stop` y `stop-all` conservan la reserva incierta. Un stop confirmado y una factura tardía se concilian por identidad, sin contar dos veces el mismo recibo. Una fecha límite vencida se informa para revisión, pero no detiene nada por sí sola ni representa una garantía de parada de un proveedor real.

`/gasto recovery` nunca inspecciona una cuenta ni cambia datos. Para una fila incierta, ejecuta `/gasto recovery reconcile <id>` para buscar solo el recurso Fake idempotente, o `/gasto recovery stop <id>` para la parada local explícita. Si una fila está huérfana o falta identidad, el informe explica por qué no se puede liberar cobertura. `stop-all` sigue siendo una operación explícita y limitada a Fake; no implica borrar ni detener una VM externa.

Google y los demás proveedores reales permanecen inactivos. `google-plan` requiere precios ingresados manualmente para VM, GPU, disco activo, disco retenido y salida; no comprueba si la GPU ya está incluida, no consulta tarifas actuales y no activa el plan. `stop-all` solo actúa sobre Fake. Si el usuario creó una VM manualmente en Google, debe comprobar fuera de Aether el estado, los cargos, la cobertura, la fecha límite, discos, IPs y parada. Aether no afirma que esa VM exista, no la controla y no puede prometer que haya sido detenida. Usa `/equipos` para revisar capacidad de máquinas, `/cost` para comparar costes de modelos y `/budget` para sus límites.

Un ID no basta para liberar una reserva. Si la identidad de Fake, el proveedor, la oferta o la fecha de fin no coinciden, se conserva la reserva y se indica la discrepancia. Una simulación nueva no reutiliza un ID huérfano.
