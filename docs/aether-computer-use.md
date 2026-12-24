# Control de una ventana en Windows

> Para que Aether use todo el escritorio en tiempo real, ve a [Aether usa tu computador](aether-desktop.md). Esta guía trata de otra cosa: dar acceso a **una sola ventana** y confirmar cada acción.

Computer Use está desactivado hasta que autorices una ventana visible, no elevada. Empieza después de elegir proveedor/modelo y salir de `/plan`. No actives acceso con contraseñas, datos de pago o contenido que no quieras compartir con el proveedor.

## Elegir el modelo

Consulta `/computer models`. Para cambiar de modelo usa `/computer model flash`, `/computer model opus` o `/computer model astra`. **La elección se guarda para el chat y revoca el acceso anterior**. No activa Computer Use ni comprueba que tengas saldo o acceso a la API. Revisa las [rutas, las capturas admitidas y cómo actualizar la lista](computer-use-modelos.md).

## Autorizar una ventana

1. Escribe `/computer window pick` y cambia a la ventana deseada dentro de cuatro segundos; o especifica un HWND que ya conozcas: `/computer window 0x1234`.
2. Regresa a AETHER y revisa la vista previa local: aplicación, título no confiable, identidad, modelo, capacidades y aviso de retención.
3. Teclea `/computer allow <código>` dentro de 60 segundos. El código aleatorio es de un uso; ningún modelo, MCP o respuesta JSON puede autorizar por ti.
4. Comprueba el indicador **CU** al pie del chat. Muestra el tiempo restante y, si hay espacio, las acciones consumidas o las lecturas AX cuando no se permiten acciones. Para cerrar de inmediato usa `/computer off` o `Ctrl+Alt+Shift+Backspace`.

En la interfaz de riel, pulsa **CU** para consultar el estado. En cualquier interfaz, escribe `/computer status`. El informe local identifica la aplicación, la ventana y el modelo; muestra los límites usados y si están permitidos las capturas y el clic. Es una instantánea, no una nueva lectura de la ventana. El indicador se actualiza mientras el acceso siga activo.

El acceso dura como máximo 180 segundos. Hay límites independientes: 20 observaciones, cinco acciones confirmadas y dos imágenes distintas. Cada intento consume su cuota de lectura o acción aunque la operación falle. Agotar una cuota no reinicia las demás. Cambiar proveedor, modelo, conversación, cancelar o entrar en plan mode la revoca. No persistimos la concesión. Una acción aceptada puede producir efectos que no se pueden deshacer; comprueba la aplicación al terminar.

![Estado local, uso de las cuotas y botón CU con el atajo de emergencia debajo](computer-use-estado.png)

*Terminal de prueba, con una ventana simulada. El informe no incluye el título ni el contenido de la ventana.*

## Capacidades opcionales

Añade opciones al comando de selección y revisa la tarjeta antes de permitir:

- Sin opciones: árbol de accesibilidad (AX) acotado; no entrega píxeles ni permite entrada.
- `images`: el modelo puede solicitar captura de la ventana después de AX. Actualmente la ruta de imagen para herramienta está limitada a DeepSeek API directo `deepseek-flash` y modelos Claude reconocidos en Anthropic API; CLIs, gateways compatibles y Codex/OpenAI Chat Completions son solo AX.
- `actions`: propone una acción semántica sobre ID observado: `invoke`, `toggle`, `set_value`, `select` o `scroll` vertical. Cada acción necesita confirmación individual. `set_value` acepta texto literal no secreto de tu solicitud.
- `actions click`: clic izquierdo opcional con coordenadas relativas al cliente. Tras confirmar, enfoca tú la ventana y pon el puntero en el punto indicado antes de cinco segundos; AETHER no mueve puntero ni escribe atajos globales.

En los primeros 32 controles del árbol AX, `computer_observe` indica entre corchetes las acciones detectadas por UI Automation, por ejemplo `[invoke,toggle]`. Son pistas: no conceden permisos ni garantizan que la acción funcione. Si no aparecen, el control aún podría admitir acciones.

El modelo ve AX y, si se autorizó y pidió, los píxeles de esa ventana; aplican las políticas de retención del proveedor. La respuesta podría repetir contenido y persistir como texto del chat. Controles de contraseña se excluyen, pero eso no garantiza que otras etiquetas/píxeles no revelen secretos. Oculta el material confidencial antes de autorizar.

## Prueba manual de solo lectura

1. Usa una ventana de prueba sin datos personales y con algún botón que reconozcas. Comprueba qué proveedor va a recibir sus etiquetas. Una consulta real puede consumir cuota.
2. Ejecuta `/computer window pick` **sin opciones**. Si el destino y los permisos son correctos, autoriza con el código de la vista previa.
3. Pide: «Observa la ventana una vez y dime qué botones reconoces. No realices acciones». Compara el resultado con la aplicación. En `/computer status` deben figurar lecturas AX consumidas, sin acciones, capturas ni clic.
4. Ejecuta `/computer off` y consulta el estado de nuevo. El indicador debe desaparecer y el estado debe indicar que no hay acceso.

## Límites y cancelación

Solo se inspecciona el HWND autorizado; el worker valida identidad en cada operación, se ejecuta aislado y tiene plazo breve. Árbol AX máximo: profundidad 8, 160 nodos y 10 KiB; captura PNG hasta 1280 × 720 y 384 KiB. Captura vacía, fallida o bloqueada devuelve resultado AX con `captureBlocked`; no captura escritorio como alternativa. Puede no haber resultados si la app no expone UI Automation o si el escritorio está protegido.

Si el título/identidad cambia, falla auditoría, la combinación de permisos no es válida o no se registra el atajo de emergencia, el acceso se bloquea. Nunca eleves AETHER para eludirlo. Interrumpe con el atajo o `/computer off`, selecciona y autoriza de nuevo si el contexto cambió. Una cancelación no revierte un comando aceptado.

Fuente: [comando y permiso](../src-tauri/src/aether/computer/policy.rs), [captura/identidad de ventana](../src-tauri/src/aether/computer/window.rs), [registro de comandos](../src-tauri/src/tui/commands.rs).

Diseño, límites propuestos y visión de la sesión autónoma: [Computer Use en Aether](computer-use-en-aether.md).
