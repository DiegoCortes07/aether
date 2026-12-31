# Compute desde el chat

Selecciona el agente de la nube en el radar y pulsa **Enter** en «Riel · Órbita» u **o** en la interfaz clásica. También puedes elegir **n → Nube**. Aether abre la terminal del encargo exacto: comprueba el proyecto, la máquina y el permiso. Si ya no está disponible, no abre otra sesión en su lugar.

Mientras el agente trabaja en automático, ves sus pasos sin interrumpirlo. **Ctrl+]** vuelve al radar; **Ctrl+C** sale de la vista de observación, no cancela el encargo. Solo si quieres tomar el control, pulsa **Intro** y confirma con **sí**. Eso interrumpe el modo automático y continúa la misma conversación.

Si el nodo ofrece pasos en vivo, Aether empieza a consultarlos desde que acepta el encargo, sin esperar al siguiente informe de estado. La terminal de observación consulta el registro cada segundo y el radar, aproximadamente cada dos segundos; si una lectura falla, el radar espera seis segundos. La red puede añadir demora. Los pasos son mensajes del agente, no una confirmación de éxito.

Si ves «Se perdió actividad anterior», el radar y la terminal continúan desde el primer registro completo que aún se conserva. El aviso no indica éxito ni fallo. Al reabrir una terminal, Aether busca el inicio del mensaje reciente aunque sea grande.

Una lectura fallida mientras el agente trabaja no cierra la vista. Si el agente termina con error y la última página no se puede leer, la terminal lo intenta dos veces más, comprobando en cada intento que sigues autorizado para esa misma sesión. Si aún no puede leerla, te avisa antes de cerrar.

Para usar tu máquina hablando, [pídelo en el chat](ask.md). Esta página es la referencia de las órdenes que hacen cada paso por separado.

Las órdenes de Compute se escriben directamente en el chat, sin pasar la petición al modelo. Selecciona una sesión del proyecto en el radar. Si no hay ninguna, usa una ruta local absoluta dentro de tus raíces de trabajo: `/compilar @"C:\Proyectos\Mi aplicación" full`. También sirve una raíz de trabajo si ella misma es el repositorio Git. Repite el prefijo en las órdenes siguientes mientras no tengas un proyecto seleccionado.

## Pruebas y binarios de Windows y Linux

1. `/compilar` lista los trabajos abiertos y los últimos 50 cerrados de ese proyecto. `/compilar full` prepara la comprobación de HEAD sin tocar la red. Si hay cambios sin confirmar, usa `/compilar full <SHA de 40 caracteres> en github` para excluirlos expresamente. No se publica nada. Si varias ramas contienen el mismo commit, puedes elegir la que acredita su publicación: `/compilar full <SHA> en github desde <rama>` (nombre sin `origin/`). No cambia el commit que se compila.

   Para localizar ejecuciones de un commit antiguo fuera de esa ventana, escribe `/compilar buscar <SHA completo> [página]`. Acepta un SHA de 40 caracteres hexadecimales en minúscula, devuelve 20 registros por página dentro del proyecto seleccionado y permite copiar `/compilar ver <id>`. Incluye estados abiertos y propuestas vencidas; solo lee el historial local, no necesita que el objeto Git siga en el checkout, no consulta proveedores y no reintenta nada.
2. Revisa el proyecto, repositorio, commit, control, límites y consumo de cuota. Actions solo acepta una validación nueva de un commit ya publicado en un repositorio que GitHub confirme como privado. La declaración de bloqueo de cargos **no** es una estimación: [antes de autorizar GitHub](actions.md). El envío solo se hace al escribir la orden de confirmación de la tarjeta, con tu nombre de usuario de `gh`, nunca una clave. Vence en 15 minutos y no se reutiliza.
3. `/compilar ver <id>` lee el registro local. `/compilar actualizar <id>` comprueba el estado en GitHub. Puedes cerrar Aether entre consultas. Si se corta la respuesta, vuelve a consultar: no lo vuelvas a lanzar.
4. `/compilar recoger <id> <huella> windows` descarga solo la copia de Windows; usa `linux` o `todos` para las otras opciones. Comprueba la ruta de salida y las huellas. Los ejecutables no están firmados y **no** se abren. Si una prueba falla, los archivos disponibles siguen siendo recuperables. Un fallo previo requiere un recibo de la base en el mismo entorno. [Qué se comprueba](artifacts.md).
5. `/compilar cancelar <id> <huella>` abandona una propuesta o pide parar su intento. `/compilar cerrar <id> <huella>` solo cierra resultados incompletos si el proveedor ya terminó. No se borra nada en GitHub.

Puedes comprobar en vivo esa propuesta sin iniciarla: `/compilar comprobar <id> <huella> <usuario-gh> <sin-pago|bloqueo-cero>`. Requiere la misma declaración y cuenta; lee GitHub, pero no reclama la propuesta ni guarda permiso, no envía una ejecución y no comprueba la facturación. El envío requiere después la orden distinta `/compilar confirmar ...`.

El ID admite un prefijo no ambiguo de al menos ocho caracteres. La huella es la de la petición exacta, no el commit. Ninguna orden inicia una compilación local como alternativa. Ni recibir un binario ni ver la marca «verificada» equivale a autorizar una publicación o una integración.

Con el recibo guardado, [`/compilar recursos <id>`](measurements.md) muestra tiempos y muestras del equipo de ejecución por etapa. Sin ID, `/compilar recursos` muestra el historial de este PC, no el del servidor.

### Si se cortó la conexión

| Lo que muestra `/compilar ver <id>` | Qué hacer |
|---|---|
| Envío sin confirmar | Comprueba el título indicado en Actions. Usa la misma cuenta y `/compilar actualizar <id>`. Si no se identifica un único intento, no lo lances otra vez. |
| Falló el paso de pruebas y sigue la compilación | Espera los recibos. El nombre de una etapa no identifica por sí solo la prueba ni el origen del fallo. |
| Hay una plataforma lista | Usa la orden de recogida de esa plataforma. No necesitas esperar a que acabe la otra. |
| GitHub terminó pero falta un archivo | Vuelve a consultar: el listado puede llegar después del resultado. El flujo solicita conservarlo 14 días. Si hay una fecha, es la última comunicada por GitHub, no una garantía de disponibilidad. |
| Trabajo cerrado | Aún puedes pedir otra copia mientras GitHub conserve el archivo. Ni un resultado tardío ni una nueva descarga cambian el veredicto cerrado. |

Las etapas y los vencimientos son datos de la última consulta, no información en vivo. `ver` no se conecta ni descarga nada.

## Una receta en tu Linux

En una propuesta Linux vigente, `/compilar comprobar <id> <huella> <usuario> equipo` autoriza **una consulta SSH** antes de decidir. Envía la receta, los identificadores del proyecto e intento y el SHA, sin código, historial ni aprobación de ejecución. El nodo consulta el repositorio local, las versiones y cachés del proyecto, el espacio, la ocupación y systemd (incluida una sonda transitoria de aislamiento). No compila, no reserva plaza, no crea máquinas ni confiere permisos. Un fallo de clave bloquea el equipo.

El resultado es una observación, no un recibo de pruebas ni una garantía de capacidad. El inicio vuelve a comprobar los requisitos y sigue exigiendo una orden **distinta**: `/compilar confirmar …`. Si no responde, no se intenta otra ruta. Consulta los [requisitos de preparación](readiness.md).

Selecciona el mismo proyecto que al [autorizar el equipo](equipos.md). No hace falta GitHub. El nodo necesita el commit exacto en el espejo local o [en cuarentena](equipos.md#enviar-código-sin-publicar-ramas) y las dependencias para trabajar sin red. No se elige a sí mismo, otro servidor ni este PC si falta algo.

- [`/compilar destinos [full|release]`](placement.md) muestra las máquinas autorizadas y duraciones comparables, sin conectarse ni reservar.
- `/compilar full [SHA] en taller`: pruebas de Linux. `/compilar release [SHA] en taller`: solo los binarios. Son trabajos distintos, cada uno requiere confirmación. Omite el SHA solo con una copia limpia.
- La tarjeta indica qué cuenta SSH, clave pública del servidor, referencia de identidad y límites se usarán. Revisa que coincidan antes de escribir `/compilar confirmar <id> <huella> <usuario-linux> equipo`. La autorización vale para esa solicitud, no para otra versión ni para otra máquina. El nodo usa la política que ya tiene. No se envían tus archivos ni se contratan recursos. Si la VM está encendida, **su facturación y apagado siguen a tu cargo**.
- `/compilar ver <id>` consulta el historial sin conexión. `/compilar actualizar <id>` pide estado al mismo equipo. Un corte no se interpreta como un rechazo. Si no hay prueba del resultado, ni se libera el intento ni se repite el trabajo. `/compilar cancelar <id> <huella>` pide parar; vuelve a consultar para confirmar el final. Estos estados no certifican otras plataformas ni permiten integrar.

Al terminar `release` con éxito, usa `/compilar recoger <id> <huella> linux` para [recibir las cinco copias](transfers.md). Repite la misma orden tras un corte. No vuelve a compilar.

Si el equipo ya emitió un recibo final, `/compilar espacio <id> <huella> <usuario> equipo` autoriza una [consulta del almacenamiento de ese intento](storage.md) por SSH. No se borran datos. No deduzcas que el espacio se libera al cerrar el trabajo.

Con ambos resultados de GitHub completos, `/compilar entrega <id>` muestra un [resumen para validación externa](delivery.md) del HEAD limpio actual. Para entregar también los binarios, usa `/compilar entrega <id> archivos`: exige que las cinco copias de cada plataforma sigan intactas en este PC. Ninguna de las dos órdenes consulta al proveedor, integra código o sustituye la decisión del operador.

## Otras órdenes

- `/equipos`: equipos, identidad SSH y permisos. `/equipos enviar ayuda`: envío independiente de un commit a un equipo autorizado. No pegues claves privadas en el chat.
- `/gasto`: límites de máquinas. Se distingue de `/cost` (modelos) y `/budget` (sus topes).
- [`/llevar` y `/ausencia`](continuity.md): encargo nuevo a un agente y último estado conocido. La orden opcional `/llevar comprobar …` consulta el equipo antes de enviar el resumen. No alquila equipos, no migra una sesión ni sustituye a `/llevar confirmar …`.

`/comp` sigue completando `/compact` y `/computer` conserva su función.

`/compilar avisar <id>` prepara un [aviso a la misión local](author.md) con las pruebas nuevas frente a la base. Revisa la misión y el texto antes de autorizar el intento. No envía el registro ni vuelve a ejecutar las pruebas.

## Comprobar las descargas después de reiniciar

`/compilar archivos <id>` lee las copias de Windows o Linux y vuelve a calcular sus huellas sin contactar GitHub ni el nodo. Distingue una copia ausente o modificada de un fallo en origen. Consulta [archivos locales](local-files.md).
