# Panel del coordinador

El monitor del coordinador muestra la última lectura disponible de la cola global y de los recursos. Es informativo: no cambia permisos, no lanza ni cancela verificaciones y no sustituye las comprobaciones completas de cierre.

## Qué muestra

- Perfil activo, trabajos en curso frente a la capacidad, CPU y memoria/disco disponibles cuando esos valores se observaron.
- Agente, estado, clase ligera/pesada y espera aproximada de cada solicitud de la cola.
- El panel se oculta cuando la cola está vacía. Las columnas estrechas abrevian memoria y disco libres en GiB (`R`, `D`) y el identificador de agente. Para ver la cola completa usa `aether-worktrees coordinate status`.

Los nombres que parezcan rutas se omiten. El monitor no presenta proyectos, comandos ni rutas. El muestreo ocurre en un único hilo de fondo, como máximo una vez cada dos segundos; dibujar y redibujar solo lee la copia en memoria. Pulsaciones, pegado y acciones deliberadas del mouse notifican actividad por el mismo hilo, con un máximo de una escritura cada dos segundos. Movimiento del puntero, repintados y foco de ventana no cuentan como actividad.

## Espacio disponible

En el diseño clásico, el monitor ocupa la parte superior del panel derecho de AETHER y deja el resto para el chat. En «Riel · Órbita» aparece al final de la columna derecha solo si queda espacio después del planeta y las cuotas. En terminales estrechos o bajos se oculta para conservar el chat y las cuotas.

El monitor es de solo lectura. Los perfiles y las decisiones de admisión se configuran en el coordinador, no desde este panel.
