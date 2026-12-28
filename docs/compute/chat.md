# Compute desde el chat

Las órdenes de Compute se escriben directamente en el chat, sin pasar la petición al modelo. Selecciona una sesión del proyecto en el radar. Si no hay ninguna, usa una ruta local absoluta dentro de tus raíces de trabajo: `/compilar @"C:\Proyectos\Mi aplicación" full`. Repite el prefijo en las órdenes siguientes mientras no tengas un proyecto seleccionado.

## Pruebas y binarios de Windows y Linux

1. `/compilar` lista los trabajos abiertos y los últimos 50 cerrados de ese proyecto. `/compilar full` prepara la comprobación de HEAD sin tocar la red. Si hay cambios sin confirmar, usa `/compilar full <SHA de 40 caracteres> en github` para excluirlos expresamente. No se publica nada.
2. Revisa el proyecto, repositorio, commit, control, límites y consumo de cuota. La declaración de bloqueo de cargos **no** es una estimación: [antes de autorizar GitHub](actions.md). El envío solo se hace al escribir la orden de confirmación de la tarjeta, con tu nombre de usuario de `gh`, nunca una clave. Vence en 15 minutos y no se reutiliza.
3. `/compilar ver <id>` lee el registro local. `/compilar actualizar <id>` comprueba el estado en GitHub. Puedes cerrar Aether entre consultas. Si se corta la respuesta, vuelve a consultar: no lo vuelvas a lanzar.
4. `/compilar recoger <id> <huella> windows` descarga solo la copia de Windows; usa `linux` o `todos` para las otras opciones. Comprueba la ruta de salida y las huellas. Los ejecutables no están firmados y **no** se abren. Si una prueba falla, los archivos disponibles siguen siendo recuperables. Un fallo previo requiere un recibo de la base en el mismo entorno. [Qué se comprueba](artifacts.md).
5. `/compilar cancelar <id> <huella>` abandona una propuesta o pide parar su intento. `/compilar cerrar <id> <huella>` solo cierra resultados incompletos si el proveedor ya terminó. No se borra nada en GitHub.

El ID admite un prefijo no ambiguo de al menos ocho caracteres. La huella es la de la petición exacta, no el commit. Ninguna orden inicia una compilación local como alternativa. Ni recibir un binario ni ver la marca «verificada» equivale a autorizar una publicación o una integración.

## Otras órdenes

- `/equipos`: equipos, identidad SSH y permisos. No pegues claves privadas en el chat.
- `/gasto`: límites de máquinas. Se distingue de `/cost` (modelos) y `/budget` (sus topes).
- `/llevar` y `/ausencia`: continuidad en una máquina de confianza; no son permisos para alquilar recursos.

`/comp` sigue completando `/compact` y `/computer` conserva su función.
