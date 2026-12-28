# Autorizar una validación en GitHub

Compute separa la propuesta local de la ejecución. Al proponer no accede a GitHub ni intenta iniciar sesión. Para que funcione el envío, el propietario debe haber integrado el [flujo manual](validation.md) y su controlador en la rama predeterminada protegida y publicado el commit por su cuenta.

La autorización se refiere a **un proyecto, un destino y una petición**. Elige la cuenta con la que ya usas `gh` y confirma la huella de la propuesta en los próximos 15 minutos. Nunca pegues un token. La declaración adicional se aplica incluso si no se conoce la visibilidad del repositorio:

- `sin-pago`: la cuenta responsable de la facturación no tiene un medio de pago que permita cargos.
- `bloqueo-cero`: configuraste y comprobaste que GitHub detenga el uso antes de cobrar, incluido el almacenamiento. Una alerta de presupuesto no sirve.

Si no puedes confirmar una de estas condiciones, no lances el trabajo. La declaración es tuya: Compute no inspecciona la facturación ni presupone minutos gratis. Un trabajo consume cuota y puede ocupar almacenamiento aunque no haya cargos.

Tras la confirmación se comprueba la sesión, la identidad del repositorio, la instalación y el contenido exacto del flujo y sus dos archivos de control. También se verifica la protección de la rama predeterminada, la punta de la rama publicada y, si es anterior, que el commit solicitado pertenezca a ese historial. No se aceptan URLs ni órdenes de usuario como rutas de API.

La aplicación registra la autorización y reserva un único intento **antes** de solicitar la ejecución. Un corte después de reservar puede dejar un envío sin confirmar: busca ese mismo intento, no lo repitas. La ejecución del proveedor apunta al commit de **control** y valida el commit **candidato** indicado en la petición. Un resultado del proveedor sin recibos no valida por sí solo las dos plataformas.

### Tras un corte

`/compilar actualizar <id>` usa la misma cuenta de `gh`. Si falta el identificador del proveedor, busca un único título con el ID, intento y commit. Se rechazan respuestas truncadas o ambiguas, más de 1.000 candidatos, otro actor, repositorio, rama, revisión de control, evento o flujo y las reejecuciones desde la página de GitHub. Si no aparece ningún intento, el resultado sigue siendo desconocido. **No se reenvía**. No uses el botón de reejecución de GitHub para recuperar una solicitud.

`/compilar cancelar <id> <huella>` descarta una propuesta local sin tocar GitHub. Para una ejecución enviada, confirma primero a qué intento pertenece; guarda la petición de parada antes de pedir la cancelación. Vuelve a consultar: el trabajo puede haber terminado antes de que llegue la petición. Actualizar nunca reenvía ni la ejecución ni la cancelación. Los resultados parciales ya guardados sobreviven a un corte.
