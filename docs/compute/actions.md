# Autorizar una validación en GitHub

Compute separa la propuesta local de la ejecución. Al proponer no accede a GitHub ni intenta iniciar sesión. Para que funcione el envío, el propietario debe haber integrado el [flujo manual](validation.md) y su controlador en la rama predeterminada protegida y publicado el commit por su cuenta.

Si varias ramas contienen el mismo commit, la propuesta prefiere una cuya punta sea ese commit y, en caso de empate, la predeterminada. Para elegir otra usa, por ejemplo, `/compilar full <SHA> en github desde release/estable`. Sin SHA exige un HEAD limpio. El nombre no sustituye al SHA ni cambia la rama de control. La referencia local de `origin` debe contener el commit; si no, se rechaza la propuesta sin probar otra rama. Compute no actualiza las referencias ni publica nada. Al comprobar o confirmar, GitHub tiene que devolver la misma punta y, si difiere del candidato, acreditar que lo contiene. Si se movió, revisa las referencias fuera de Compute y prepara otra propuesta.

La autorización se refiere a **un proyecto, un destino y una petición**. Elige la cuenta con la que ya usas `gh` y confirma la huella de la propuesta en los próximos 15 minutos. Compute usa la sesión guardada de `gh` para github.com, no tokens de variables de entorno ni un inicio de sesión interactivo. Nunca pegues un token. La propuesta es local y todavía no conoce la visibilidad. Al confirmar, GitHub debe identificar el destino como **privado** (`private: true` y `visibility: private`). No se envía una ejecución nueva si es público, interno o no se puede comprobar. El flujo también exige un evento de repositorio privado antes de reservar un ejecutor. La autorización no cubre cambiar la visibilidad después ni publicar ramas.

Además debes declarar una de estas condiciones:

- `sin-pago`: la cuenta responsable de la facturación no tiene un medio de pago que permita cargos.
- `bloqueo-cero`: configuraste y comprobaste que GitHub detenga el uso antes de cobrar, incluido el almacenamiento. Una alerta de presupuesto no sirve.

Si no puedes confirmar una de estas condiciones, no lances el trabajo. La declaración es tuya: Compute no inspecciona la facturación ni presupone minutos gratis. Un trabajo consume cuota y puede ocupar almacenamiento aunque no haya cargos.

Antes de autorizar, puedes escribir `/compilar comprobar <id> <huella> <usuario-gh> <sin-pago|bloqueo-cero>`. Esta consulta usa la misma sesión existente de `gh` y solo hace las comprobaciones GET de cuenta, destino privado, flujo/control protegido y commit publicado que volverá a ejecutar el lanzamiento. Muestra la rama y punta observadas; si cambian la propuesta o su vigencia durante la consulta, no presenta un resultado. No reserva ni modifica nada, no guarda tu declaración, no crea un intento y no envía una solicitud de ejecución. La salida distingue la cuenta y destino observados; la facturación **no** se verifica y el lanzamiento real repite todas las comprobaciones. La declaración sigue siendo responsabilidad tuya.

Tras la confirmación se comprueba la sesión, la identidad del repositorio, la instalación y el contenido exacto del flujo y sus tres archivos de control (`runner.mjs`, sus pruebas y `scripts/check-glibc.mjs`). También se verifica la protección de la rama predeterminada, la punta de la rama publicada y, si es anterior, que el commit solicitado pertenezca a ese historial. No se aceptan URLs ni órdenes de usuario como rutas de API.

La aplicación registra la autorización y reserva un único intento **antes** de solicitar la ejecución. Un corte después de reservar puede dejar un envío sin confirmar: busca ese mismo intento, no lo repitas. La ejecución del proveedor apunta al commit de **control** y valida el commit **candidato** indicado en la petición. Un resultado del proveedor sin recibos no valida por sí solo las dos plataformas.

Antes y después de preparar dependencias, probar, compilar y recoger, el runner vuelve a comprobar el `HEAD` exacto y que Git no vea cambios indexados, tracked o untracked no ignorados en el candidato. Los artefactos de compilación ignorados (`target/`) no cuentan como cambios de fuente. Si la comprobación falla o no se puede completar, el recibo queda fallido/incompleto, los nombres de pruebas se vuelven desconocidos y no se atribuyen binarios al commit. Esto evita confundir una modificación local del checkout durante un paso con evidencia del SHA solicitado; no es un sandbox para código hostil.

### Tras un corte

`/compilar actualizar <id>` usa la misma cuenta de `gh`. Si falta el identificador del proveedor, busca un único título con el ID, intento y commit. Se rechazan respuestas truncadas o ambiguas, más de 1.000 candidatos, otro actor, repositorio, rama, revisión de control, evento o flujo y las reejecuciones desde la página de GitHub. Si no aparece ningún intento, el resultado sigue siendo desconocido. **No se reenvía**. No uses el botón de reejecución de GitHub para recuperar una solicitud.

`/compilar cancelar <id> <huella>` descarta una propuesta local sin tocar GitHub. Para una ejecución enviada, confirma primero a qué intento pertenece; guarda la petición de parada antes de pedir la cancelación. Vuelve a consultar: el trabajo puede haber terminado antes de que llegue la petición. Actualizar nunca reenvía ni la ejecución ni la cancelación. Los resultados parciales ya guardados sobreviven a un corte.

### Recuperar resultados

1. Consulta con `/compilar actualizar <id>`: solo lee datos del intento, sus trabajos y los metadatos de sus archivos. Un resultado verde de Actions no sustituye las comprobaciones de las descargas.
2. Usa `/compilar recoger <id> <huella> windows`, `linux` o `todos`. Cada descarga nueva va a una carpeta nueva bajo los datos privados de Compute; no se instala ni se ejecuta nada. Se puede recoger un sistema sin esperar al otro. Una prueba fallida no impide recuperar los binarios que sí se produjeron. Al pedir `todos`, Compute revalida con SHA-256 una copia local completa de cada sistema y reutiliza solo las que coinciden exactamente, sin confiar solo en el recibo ni en la carpeta. Si pides `windows` o `linux` explícitamente, fuerza una descarga nueva de ese sistema.
3. Comprueba la ruta y el resultado por sistema con `/compilar ver <id>`. Para aprobar hacen falta ambos trabajos correctos, recibos completos y las pruebas de arranque de los cinco binarios por sistema. Un encabezado de archivo válido no prueba el arranque. [Límites e integridad](artifacts.md).
4. Si el proveedor ya terminó y no se pueden recuperar los archivos, `/compilar cerrar <id> <huella>` cierra solo el registro local como **incompleto**. No cancela el trabajo ni borra archivos. Los archivos de GitHub caducan según su retención (14 días solicitados); Compute no los elimina por su cuenta.

## Si hay otra ventana abierta

Para el mismo intento se atiende una sola consulta, recogida o petición de cierre incompleto a la vez. Si no se puede obtener acceso exclusivo, no se intenta una segunda descarga. Revisa la carpeta de Compute y usa `/compilar ver <id>` para consultar el último estado guardado. Cerrar una ventana libera su bloqueo; no borres el archivo de coordinación. Esto no impide pedir una cancelación ni trabajar con otro intento.

## Volver a recoger después del cierre

Si falta una copia local, repite `/compilar recoger <id> <huella> windows` o pide `linux` con los mismos permisos y la misma cuenta. Mientras el archivo siga disponible, la descarga usa una carpeta nueva; no se sobreescribe ni se elimina la anterior. Se conserva en el registro local la ruta más reciente de cada sistema, ligada al intento de Actions y al identificador, tamaño y SHA-256 del artefacto. Si cambian estos datos, Compute se detiene.

`/compilar ver <id>` diferencia la copia posterior del recibo usado para el veredicto. [`/compilar archivos <id>`](local-files.md) comprueba la copia más reciente sin conectarse. Aunque un artefacto llegue tarde, una ejecución cerrada como incompleta sigue incompleta: una nueva descarga no modifica el resultado, no valida la integración y nunca relanza el trabajo.

## Si el PC se queda sin espacio

Antes de pedir cada ZIP, Compute exige al menos **712 MiB libres comprobables** (100 MiB de archivo, 100 MiB expandidos y 512 MiB de reserva). Si no hay espacio suficiente o no se puede medir, la ficha indica qué plataforma falta. No vuelvas a compilar: tras liberar espacio, recupera solo ese sistema con `/compilar recoger <id> <huella> windows` o `linux`. Los recibos ya guardados se conservan. Esta comprobación no reserva espacio frente a otras aplicaciones ni evita las consultas previas de cuenta y metadatos.
