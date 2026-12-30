# Operaciones locales confirmadas

`run_operation` permite a Aether ejecutar un comando local de una línea cuando una tarea necesita una capacidad general que no cubre otra herramienta. Antes de ejecutarlo, Aether muestra el comando exacto, el intérprete y la carpeta; cada operación requiere la frase de confirmación peligrosa.

## Flujo rápido

1. Aether propone una carpeta absoluta existente y un comando de una línea.
2. Revisa el comando completo, la carpeta y el intérprete en la tarjeta.
3. Escribe la frase exacta solicitada para autorizar esta ejecución, o responde «no».
4. Aether devuelve el código de salida, la duración y la salida disponible. Un error no se presenta como verificación exitosa.

## Alcance y protecciones

| Elemento | Comportamiento |
| --- | --- |
| Intérprete | Windows PowerShell con `-NoProfile -NonInteractive -Command`; Unix usa `/bin/sh -c`. |
| Carpeta | Debe ser absoluta, local, existente y permitida por las raíces o proyectos conocidos de Aether. La ubicación canónica se vuelve a comprobar al autorizar. |
| Confirmación | No se omite por autonomía, perfil o repetición. El host pide la frase exacta de peligro para cada operación. |
| Entorno | El ejecutor conserva solo las variables permitidas por el ejecutor contenido existente y excluye la carpeta del proyecto de `PATH`. La entrada estándar no se hereda. |
| Ejecución | Tiene límite de tiempo, detención y contención del árbol de procesos existentes. No reintenta por sí sola. |
| Resultado | La salida combinada se limita y redacta; informa si se truncó. Un código distinto de cero, una detención o un tiempo agotado devuelve un error con diagnóstico. |

**Esto no es un sandbox.** El comando se ejecuta con los permisos del usuario; la confirmación no concede permisos nuevos ni aísla la red o los archivos. Revisa los efectos posibles antes de autorizar. Las políticas de proyecto Git-only y las restricciones de Aether siguen vigentes.

## Cuándo no usarlo

Usa la herramienta especializada de Aether cuando exista para la tarea (por ejemplo, agentes, Git, procesos, nube o edición). `run_operation` no convierte una tarea amplia en una tarea local: las misiones grandes siguen su flujo de delegación. Tampoco demuestra que el objetivo final se haya alcanzado; Aether debe interpretar el resultado y verificarlo por separado cuando corresponda.
