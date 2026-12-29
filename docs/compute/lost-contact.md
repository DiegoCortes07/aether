# Si un equipo deja de responder

Un corte, una clave distinta o un permiso vencido **no demuestran que el proceso terminó**. No vuelvas a lanzar el encargo para averiguarlo. Si conservas acceso autorizado, usa `/compilar actualizar <id>` o `/llevar actualizar <id>`. Son consultas al mismo intento: no crean otro.

## Si no recuperas el contacto

1. Abre `/equipos baja <alias>` para ver qué impide retirar el registro local. Selecciona el proyecto correspondiente a cada intento. Las órdenes siguientes son locales; no necesitan una conexión ni reactivan permisos.
2. Espera a que venza el permiso **más dos minutos**. Esta espera es un límite para la decisión, no una prueba de parada.
3. Escribe `/equipos perdida <alias> <id completo>`. Revisa el proyecto, el commit, la cuenta de sistema y la huella original del servidor. Si no reconoces el destino, no confirmes.
4. Solo si perdiste el contacto, usa la línea de la tarjeta que termina en `declarar <fecha> <huella> puede-seguir`. Se conserva la última observación. Siguen bloqueados la baja y el reemplazo: no se libera el intento por falta de respuesta.

Se aplica a compilaciones Linux y encargos de agentes en equipos registrados. No se puede usar sobre una propuesta, un intento ya cerrado, una ejecución de Actions o una transferencia. Para esta última consulta `/equipos enviar ayuda`. Cada confirmación de pérdida vale 15 minutos para una sola revisión del intento y de la máquina. Una observación nueva invalida la tarjeta anterior.

Si otra ventana espera una respuesta del equipo, la confirmación local no se aplica por encima de ese intercambio. Una consulta en curso no impide pedir la cancelación. Espera la respuesta y vuelve a leer el estado y la tarjeta: el recibo puede haber llegado. No repitas el lanzamiento.

## Cómo resolverlo

- **Vuelve el contacto:** pide el estado al destino original. Si llega un recibo final válido antes del cierre local, se registra el resultado y también se conserva la declaración de pérdida. Si la huella cambió, no aceptes la nueva solo para poder consultar.
- **Has comprobado el fin por otro canal:** consulta de nuevo `/equipos perdida <alias> <id completo>`. Solo si sabes que el intento ya no puede seguir ejecutándose y no falta recoger nada, confirma la línea distinta que termina en `cerrar <fecha> <huella> verifique-fin`. El historial queda **incompleto por declaración del operador**, no como éxito, fallo de pruebas, suspensión ni cancelación demostrada. La reserva local se libera, no se inicia otro trabajo. Una ejecución nueva exige una propuesta y una aprobación nuevas.
- **No puedes comprobarlo:** no uses la segunda confirmación. Deja el seguimiento pendiente. Aether no puede certificar lo que sucede en una cuenta a la que ya no tiene acceso.

La [baja local](equipos.md) sigue siendo otra decisión. Ninguna de estas órdenes apaga o borra una VM, retira claves remotas, termina una sesión del proveedor ni descuenta cargos. En Google revisa también [VM, discos, IP, cortes y facturación](google.md).
