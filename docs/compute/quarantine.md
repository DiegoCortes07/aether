# Revisar un resultado remoto en cuarentena

Un resultado de agente se comprueba y se guarda como datos en una carpeta Git separada. Aether no lo ejecuta, no lo abre en el proyecto y no lo integra automáticamente.

## Qué comprueba Aether

- La identidad persistida de ejecución, proyecto, intento, `epoch`, especificación, commit base y SHA-256 del paquete.
- Que el commit recibido tenga exactamente el commit aprobado como único padre, y que el número de rutas y bytes coincida con el contrato.
- Nombres portables para Windows/Linux; blobs regulares dentro de los límites; sin Git LFS, enlaces simbólicos ni submódulos.
- El estado actual del proyecto: cambios preparados o locales, archivos nuevos e ignorados, incluidos conflictos entre ruta, padre e hija.

La carpeta se encuentra bajo `compute/quarantine/<run>` dentro de la carpeta local de datos de Aether. Es una copia privada para inspección manual; revisa los nombres, no ejecutes archivos recibidos ni asumas que el resultado está listo para integrar. Las colisiones, un `HEAD` movido o un estado local que cambie mientras se comprueba impiden tratar el informe como libre de riesgos.

## Límites

Esta comprobación no autoriza una integración, no modifica ramas, índice, worktree ni historial, y no activa hooks, filtros, reemplazos, submódulos ni configuraciones del repositorio recibido. El aviso de colisión refleja el estado leído durante la comprobación; vuelve a inspeccionar el proyecto antes de cualquier acción posterior. En Windows, la privacidad depende de la ACL heredada de la carpeta de datos protegida por usuario.

El paquete se conserva con el nombre Git derivado de su SHA-1 interno, dentro de `objects/pack`; Aether comprueba también el SHA-256 que acompaña a la descarga. La repetición de una recogida solo reutiliza el mismo paquete y su índice verificados. El commit debe constar en ese índice, no basta con que exista en el almacén local de la base. Cualquier archivo adicional, índice incompatible o identidad distinta detiene la revisión.

## Exportar un resultado como parche privado

Usa `/llevar parche <id> <huella del paquete>` para preparar un archivo local revisable a partir del paquete de un agente ya recibido. No integra el cambio: no modifica el checkout, el índice, las ramas ni referencias Git.

## Qué hace

1. Vuelve a validar el paquete, la ejecución, el commit base y el resultado recibido.
2. Genera un diff binario con OIDs completos, sin renombres, extensiones externas ni conversión de texto.
3. Lo publica, sin reemplazar bytes distintos, en `compute/exports/<id>/changes.patch`.
4. Informa el SHA-256 y la ruta del archivo; el contenido del parche no se incluye en el chat ni se abre automáticamente.

El mismo resultado puede exportarse otra vez si los bytes coinciden. Un archivo distinto ya presente se conserva y causa error. El límite de salida es 100 MiB; los cambios vacíos, inválidos, ambiguos o que contienen tipos Git no admitidos se rechazan. Un parche puede incluir bloques binarios; revísalo localmente antes de decidir si lo usas.

La exportación no aplica, autoriza ni acepta el resultado. El operador sigue siendo responsable de inspeccionar el archivo y de cualquier uso posterior.
