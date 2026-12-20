# Control de una ventana en Windows

Computer Use está desactivado hasta que autorices una ventana visible, no elevada. Empieza después de elegir proveedor/modelo y salir de `/plan`. No actives acceso con contraseñas, datos de pago o contenido que no quieras compartir con el proveedor.

## Autorizar una ventana

1. Escribe `/computer window pick` y cambia a la ventana deseada dentro de cuatro segundos; o especifica un HWND que ya conozcas: `/computer window 0x1234`.
2. Regresa a AETHER y revisa la vista previa local: aplicación, título no confiable, identidad, modelo, capacidades y aviso de retención.
3. Teclea `/computer allow <código>` dentro de 60 segundos. El código aleatorio es de un uso; ningún modelo, MCP o respuesta JSON puede autorizar por ti.
4. Verifica `/computer status` y el indicador del compositor. Para cerrar de inmediato usa `/computer off` o `Ctrl+Alt+Shift+Backspace`.

La concesión caduca a los 180 segundos, 20 observaciones, cinco acciones confirmadas o dos imágenes distintas. Cambiar proveedor, modelo, conversación, cancelar o entrar en plan mode la revoca. No persistimos la concesión. Una acción aceptada puede producir efectos que no se pueden deshacer; comprueba la aplicación al terminar.

## Capacidades opcionales

Añade opciones al comando de selección y revisa la tarjeta antes de permitir:

- Sin opciones: árbol de accesibilidad (AX) acotado; no entrega píxeles ni permite entrada.
- `images`: el modelo puede solicitar captura de la ventana después de AX. Actualmente la ruta de imagen para herramienta está limitada a DeepSeek API directo `deepseek-flash` y modelos Claude reconocidos en Anthropic API; CLIs, gateways compatibles y Codex/OpenAI Chat Completions son solo AX.
- `actions`: propone una acción semántica sobre ID observado: `invoke`, `toggle`, `set_value`, `select` o `scroll` vertical. Cada acción necesita confirmación individual. `set_value` acepta texto literal no secreto de tu solicitud.
- `actions click`: clic izquierdo opcional con coordenadas relativas al cliente. Tras confirmar, enfoca tú la ventana y pon el puntero en el punto indicado antes de cinco segundos; AETHER no mueve puntero ni escribe atajos globales.

En los primeros 32 controles del árbol AX, `computer_observe` indica entre corchetes las acciones detectadas por UI Automation, por ejemplo `[invoke,toggle]`. Son pistas: no conceden permisos ni garantizan que la acción funcione. Si no aparecen, el control aún podría admitir acciones.

El modelo ve AX y, si se autorizó y pidió, los píxeles de esa ventana; aplican las políticas de retención del proveedor. La respuesta podría repetir contenido y persistir como texto del chat. Controles de contraseña se excluyen, pero eso no garantiza que otras etiquetas/píxeles no revelen secretos. Oculta el material confidencial antes de autorizar.

## Límites y cancelación

Solo se inspecciona el HWND autorizado; el worker valida identidad en cada operación, se ejecuta aislado y tiene plazo breve. Árbol AX máximo: profundidad 8, 160 nodos y 10 KiB; captura PNG hasta 1280 × 720 y 384 KiB. Captura vacía, fallida o bloqueada devuelve resultado AX con `captureBlocked`; no captura escritorio como alternativa. Puede no haber resultados si la app no expone UI Automation o si el escritorio está protegido.

Si el título/identidad cambia, falla auditoría, la combinación de permisos no es válida o no se registra el atajo de emergencia, el acceso se bloquea. Nunca eleves AETHER para eludirlo. Interrumpe con el atajo o `/computer off`, selecciona y autoriza de nuevo si el contexto cambió. Una cancelación no revierte un comando aceptado.

Fuente: [comando y permiso](../src-tauri/src/aether/computer/policy.rs), [captura/identidad de ventana](../src-tauri/src/aether/computer/window.rs), [registro de comandos](../src-tauri/src/tui/commands.rs).

Diseño, límites propuestos y visión de la sesión autónoma: [Computer Use en Aether](computer-use-en-aether.md).
