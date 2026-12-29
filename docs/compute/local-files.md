# Archivos locales de Compute

`/compilar archivos <id>` vuelve a comprobar, sin red ni ejecución, los binarios retenidos de una ejecución. Lee el recibo local validado y compara tamaño y SHA-256 de los nombres de producto conocidos con los archivos presentes. También vuelve a comprobar las copias Linux transferidas cuando hay una identidad de nodo válida y un recibo de transferencia local.

El resultado distingue faltante, modificado, inseguro/ilegible y archivo extra. Los nombres o contenidos inesperados no se imprimen. Los resultados de smoke se describen como ejecución de plataforma solo cuando el recibo enlaza la prueba con esa misma plataforma; `format_only` se presenta como inspección estática y los casos restantes como no disponibles/no ejecutados.

Por sistema, el resumen separa los bytes locales que coinciden de los bytes del ZIP de Actions y muestra la identidad corta del último artefacto conocido, más su estado de caducidad según el último registro local. Los 14 días son una retención solicitada, no una garantía ni una consulta en vivo. Solo aparece una carpeta cuando está vinculada al intento y hay archivos locales coincidentes; nunca se muestran rutas inseguras o de archivos extra.

Si se han comprobado los diez binarios de los recibos originales de una ejecución cerrada y los ZIP no figuraban como vencidos, verás una indicación para revisar manualmente la retención en GitHub. Antes, confirma y respalda los recibos y registros del proveedor. Una copia posterior al cierre no cambia esa evidencia original. Compute no borra nada ni declara que sea seguro eliminarlo.

Una coincidencia local solo confirma que esos bytes coinciden con su recibo guardado. No certifica integración, no consulta GitHub ni el equipo Linux, no restaura un artefacto borrado y nunca ejecuta ni abre una interfaz de un binario.

Para descargas de la VM, la carpeta se muestra solo si los cinco programas coinciden y no hay entradas desconocidas. También puedes [preguntar desde el chat](ask.md#encontrar-una-entrega-con-la-vm-apagada).

En una descarga Linux interrumpida, el contador de bytes parciales incluye solo los bloques consecutivos que vuelven a coincidir con sus huellas y con el manifiesto del intento. Puede aparecer incluso antes de que termine el primer archivo. No cuenta como binario recuperado: aún falta comprobar la huella final. Si los fragmentos son ilegibles o contradictorios, el comando lo indica sin modificarlos.

Las descargas de `release-windows` se guardan separadas de las copias Linux. Antes de publicar un `.exe` final, Compute comprueba de forma estática que sea un ejecutable PE/AMD64; al reutilizar una copia vuelve a comprobar el formato y la huella. Esto no es una firma ni demuestra que el programa sea seguro o que se haya ejecutado en Windows.
