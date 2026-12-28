# Gasto local y simulación segura

`/gasto` mantiene un ledger local en `runs.db`. No consulta cuentas, credenciales, precios actuales, saldos de proveedores ni instancias; ningún comando activa gasto real. El único proveedor implementado es `Fake`, que crea recursos simulados en la base local.

## Sintaxis

- `/gasto` o `/gasto status`: muestra topes, créditos manuales y simulaciones.
- `/gasto help`: muestra la gramática completa.
- `/gasto limit global USD <micro-unidades>` y `/gasto limit provider:fake USD <micro-unidades>`: configura topes brutos. Cada importe es un entero en millonésimas de la moneda (`1000000` = `1.000000`).
- `/gasto quote <proveedor> <oferta> <horas> <micro/h> <fijo-micro> <MONEDA>`: calcula una estimación local con aritmética entera. No valida que exista la oferta ni que la tarifa sea actual.
- `/gasto simulate <token> <oferta> <horas> <micro/h> <fijo-micro> <MONEDA> <fin-ms-UTC>`: crea una simulación Fake con token idempotente y fecha límite explícita. Requiere un tope global para la moneda; el tope global y el de proveedor se reservan atómicamente contra el bruto, sin descontar créditos. El alcance máximo es 24 horas.
- `/gasto reconcile <token>`: reconcilia la simulación local. No reintenta crear recursos ni sustituye una respuesta incierta.
- `/gasto stop <token>`: detiene solo el recurso Fake local. No detiene recursos reales.
- `/gasto credit <proveedor> <concesión> <MONEDA> <micro> <vence-ms-UTC> <cobertura>`: registra una concesión ingresada manualmente como `pending`; no se cuenta como saldo disponible.
- `/gasto confirm-credit <concesión> <cargos-incluidos-hasta-ms-UTC>`: registra una confirmación manual del usuario. Solo una concesión vigente, confirmada y con cobertura que incluya el momento actual puede reservarse; el crédito no reduce el tope bruto ni equivale a una lectura de factura.

El estado de créditos distingue importe registrado, reservado y disponible. Concesiones pendientes, vencidas o con cobertura de cargos atrasada tienen disponible cero. No se infiere saldo para un proveedor sin una concesión manual válida.

## Límites y comportamiento

El registro y las reservas usan transacciones SQLite serializadas, de modo que simulaciones concurrentes comparten el mismo tope. Una creación Fake incierta conserva su reserva hasta reconciliar o detener el recurso Fake; no se repite ni reemplaza automáticamente. Una fecha límite vencida se informa para revisión, pero no representa una garantía de parada de un proveedor real.

Google y los demás proveedores reales permanecen inactivos. Si el usuario creó una VM manualmente en Google, debe comprobar fuera de Aether el estado, los cargos, la cobertura, la fecha límite y la parada. Aether no afirma que esa VM exista, no la controla y no puede prometer que haya sido detenida.
