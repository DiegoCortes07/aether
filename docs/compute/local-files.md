# Archivos locales de Compute

`/compilar archivos <id>` vuelve a comprobar, sin red ni ejecución, los binarios retenidos de una ejecución. Lee el recibo local validado y compara tamaño y SHA-256 de los nombres de producto conocidos con los archivos presentes. También vuelve a comprobar las copias Linux transferidas cuando hay una identidad de nodo válida y un recibo de transferencia local.

El resultado distingue faltante, modificado, inseguro/ilegible y archivo extra. Los nombres o contenidos inesperados no se imprimen. Los resultados de smoke se describen como ejecución de plataforma solo cuando el recibo enlaza la prueba con esa misma plataforma; `format_only` se presenta como inspección estática y los casos restantes como no disponibles/no ejecutados.

Una coincidencia local solo confirma que esos bytes coinciden con su recibo guardado. No certifica integración, no consulta GitHub ni el equipo Linux, no restaura un artefacto borrado y nunca ejecuta ni abre una interfaz de un binario.
