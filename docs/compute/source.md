# Qué commit usa Compute

Una propuesta consulta solo Git local. Sin un SHA explícito exige que la copia esté limpia, incluidos los archivos no seguidos. Si hay modificaciones, muestra el commit guardado para que puedas elegirlo deliberadamente. **No** se incluyen cambios sin confirmar. Si eliges el SHA, conserva la misma orden y destino. No pases de un equipo privado a Actions para resolver una advertencia de copia sucia. Para la entrega y el aviso al autor se sigue necesitando una copia limpia.

Las carpetas de trabajo que comparten el mismo directorio Git común usan un identificador de proyecto local. Copias distintas no heredan los permisos. Mover una copia puede exigir volver a asociarla. No se envía la ruta local al proveedor.

Para Actions se necesitan un único `origin` de github.com, la referencia local `origin/HEAD` y una rama de `origin` cuyo historial contenga el commit. Si faltan estas referencias, actualízalas por separado. Compute no hace `fetch`, `push` ni crea ramas. La referencia local **no basta** para ejecutar: el proveedor deberá confirmar esas identidades y el contenido del flujo tras tu autorización. Una URL con credenciales, otro host o una referencia ambigua no sirven.

Si varias ramas contienen el SHA, se prefiere una que lo tenga en la punta, con preferencia por la predeterminada en caso de empate. Puedes fijar otra referencia publicadora con `/compilar full <SHA> en github desde <rama>`. Escribe el nombre exacto, por ejemplo `release/estable`, sin `refs/` ni `origin/`. Si no contiene ese SHA, no se elige otra. Cuando la punta no es el candidato, la tarjeta muestra ambos SHA. El controlador sigue siendo el de la rama predeterminada protegida.

Si la rama de control o la rama publicada avanza, descarta la propuesta y prepara otra con las referencias actualizadas. El historial de un trabajo ya enviado se consulta por su identidad original, no por la rama actual.
