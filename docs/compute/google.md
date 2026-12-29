# Preparar una VM Linux de Google sin activarla

Para poner en marcha una VM real, usa [un archivo y una línea](vm-installer.md): también le instala un apagado automático. Lo de esta página son cálculos y notas locales.

Aether solo prepara aquí un plan local. No se conecta a Google, no consulta la VM manual existente y no crea, renueva, detiene ni borra instancias. El usuario debe revisar la consola y la factura de Google fuera de Aether.

## Plan local

1. Revisa máquinas y capacidad con `/equipos`; compara los costes de modelos con `/cost`; consulta límites de modelos con `/budget`.
2. Prepara el cálculo local con `/gasto google-plan <horas> <máquina-micro/h|?> <GPU-micro/h|?> <disco-activo-micro/h|?> <disco-retenido-micro/h|?> <salida-micro|?> <fin-ms-UTC> [retencion <horas|?>]`.
3. Ingresa solo precios que hayas comprobado manualmente, todos en millonésimas de USD. Usa `?` cuando un precio o la retención sean desconocidos. Si falta un precio o la duración del disco retenido, el total no es estimable; jamás se muestra como cero ni como precio actual.
4. El plan calcula por separado `(VM + GPU + disco activo) × horas activas`, `disco retenido × horas de retención` y salida una vez. La salida no se multiplica por horas. Confirma si la GPU está incluida en el precio de VM antes de sumar ambas líneas. La fecha final acota la revisión humana: esta ruta no instala temporizadores ni promete una parada automática.

La retención es independiente del plazo activo de la VM. Agrega `retencion 12` para indicar 12 horas (el máximo del ensayo es 72), o `retencion ?` si no sabes cuánto conservarás el disco. `retencion 0` significa que ingresaste cero horas. Si omites esa parte, se conserva el significado anterior: el disco retenido se calcula por las mismas horas que la VM; el resultado lo identifica expresamente como supuesto, no como dato confirmado.

El plan no escribe en el registro de gasto ni genera una reserva, no despacha Fake ni autoriza gasto. Los importes son solo una estimación de los componentes ingresados: más retención, IP, almacenamiento, operaciones u otros cargos pueden aumentar el costo. Las simulaciones se despachan exclusivamente al proveedor Fake y tienen su propio tope bruto, fecha final e id de simulación.

## VM creada manualmente y lectura de huérfanos

`/gasto google-readback <id-manual>` es una lista de comprobación local; el id es una nota del operador, no una consulta. En la consola de Google, confirma por separado la instancia y su estado, discos activos o retenidos, direcciones IP y reservas, cargos/facturas, fecha límite y cualquier checkpoint o salida que deba conservarse.

Para conservar esos compromisos entre sesiones, usa `/gasto manual ayuda`, `/gasto manual crear taller +2h` (ejemplo para revisar en dos horas, sin apagado automático), `/gasto manual lista` y `/gasto manual revisar ...`. Cada borrador de creación o revisión devuelve una confirmación exacta; solo la confirmación explícita guarda el cambio y una revisión atrasada se rechaza. Registra únicamente alias locales y estados elegidos por ti, nunca IDs de recursos ni credenciales. Aether no conecta con Google ni certifica los datos. `/gasto manual cerrar <alias> <revision>` solo permite preparar un cierre tras registrar y revisar `stopped`, `none`, `released` y `checked`; confirma manualmente después de comprobar la consola y la factura. No hay cierre automático al vencer el corte.

Para enlazar esa declaración con una identidad SSH registrada, usa `/gasto manual vincular <declaración> <revisión> <equipo-registro>`. El borrador enseña el endpoint exacto, usuario, puerto, huella de host fijada y corte, junto con una confirmación que incluye revisiones y una huella de la intención. Solo una declaración abierta, revisada como `running`, sirve; una declaración no puede cubrir otro host, puerto o pin. Revisa cada vínculo por separado para cuentas de sistema dedicadas. El enlace es evidencia contable local, no permiso de gasto, conexión, sondeo ni verificación en vivo de Google. Cambiar el registro del equipo o revisar/cerrar la declaración exige volver a confirmar; nada se reemplaza en silencio.

Si encuentras un recurso aparentemente huérfano, guarda la evidencia, decide manualmente si preservar datos o detenerlo, y vuelve a leer el estado y los cargos después. No borres el único disco con resultados, no supongas que apagar la VM elimina el costo de almacenamiento y no sustituyas automáticamente una instancia. `/gasto stop-all` solo detiene simulaciones Fake; nunca toca Google.

## Ensayo local de dos cortes

`/gasto manual margen <alias> <revision> <fin-proveedor-ms-UTC|?> <fin-respaldo-ms-UTC|?> <min-recogida>` calcula un tope conservador a partir de dos horas que el operador ingresa manualmente. Ejemplo de forma (reemplaza las horas por valores UTC futuros que revisaste): `/gasto manual margen taller 2 500000 600000 2`. Solo acepta una declaración abierta, vigente, revisada como `running`, un corte futuro, dos horas futuras dentro del corte y un margen positivo. El tope de trabajo es la hora más temprana menos el margen de recogida; el tiempo se redondea hacia abajo a minutos completos. La hora posterior, sea del proveedor o del respaldo, no amplía la ventana. Dos horas iguales, un reloj anterior a la revisión o menos de un minuto de trabajo útil no permiten calcular una ventana válida.

Este ensayo no puede demostrar que los dos mecanismos sean independientes ni que vayan a detener algo. `?`, una declaración vencida, una hora fuera del corte o tiempo insuficiente nunca significa que el plan esté listo. Revisa fuera de Aether el apagado independiente, discos, IPs, cargos y la recogida de resultados. El comando es de solo lectura: no programa nada, no consulta proveedores y no autoriza ni activa gasto.

## Límites

- Ningún comando de este flujo usa credenciales, una API de proveedor o una CLI de nube.
- `fin-ms-UTC` acota el plan y obliga a revisar; no es una garantía de apagado remoto ni de límite de factura.
- Los cargos pueden llegar después de detener una VM. Mantén la reserva bruta y concilia lecturas manuales por corte e id de factura; no cuentes una factura repetida dos veces.
- Crédito promocional pendiente, vencido, sin lectura confirmada o con lectura de más de 24 horas tiene disponible cero. Aun confirmado, el crédito no reduce la reserva bruta del tope.
