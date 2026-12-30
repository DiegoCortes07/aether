# Integrar ramas y resolver conflictos en el chat

Pide la integración en lenguaje natural. Si la tarjeta de integración muestra el subagente y su modelo, la decisión inicial cubre la resolución automática de conflictos de texto. No necesitas lanzar a otro agente, volver a confirmar cada bloque ni abrir una terminal.

- En una **integración verificada de ramas** Aether prepara una copia aislada. El subagente solo propone el texto de los bloques en conflicto. Aether verifica el candidato combinado antes de avanzar el destino.
- En una **fusión de una rama local en la actual** Aether comprueba ambas puntas y el estado de Git. Si hay conflictos de texto compatibles, intenta resolverlos [sin alterar el índice de trabajo](aether-merge-resolution.md). Esta fusión por sí sola no ejecuta las pruebas del proyecto.
- Si se requiere un juicio de producto, cambian las puntas, la política impide compartir el bloque o el texto no admite una resolución segura, el chat indica el impedimento. Una propuesta rechazada no autoriza repetir la acción por otro medio.

Los permisos de integración no incluyen publicar, pasar a otro proveedor ni modificar un destino diferente. Una fusión que ya estaba abierta en tu carpeta no es una previsualización de Aether: el modelo debe comprobar el estado real y conservar cualquier trabajo del usuario.
