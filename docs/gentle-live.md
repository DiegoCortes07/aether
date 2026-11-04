# Observador transitorio de Gentle Shell

El observador recibe notificaciones de Pi, sin ejecutar herramientas ni enviar instrucciones. El destino de producción es fijo: `http://127.0.0.1:47821/hooks/pi-live`. No configura destinos remotos ni registra conversaciones. Su fuente TypeScript es independiente; la instalación pertenece a una tarea posterior. El colector acepta solo pares loopback, Host `127.0.0.1:47821`, JSON sin Origin y cuerpos de hasta 1 MiB; valida y vuelve a filtrar la trama antes de emitir `pi-live-event` a Tauri. No añade CORS ni autoriza acciones. La extensión solo observa sesiones en las que Pi la carga: la activación en procesos hijos no está demostrada.

El JSONL de origen sigue siendo el historial duradero y completo. La transmisión es de mejor esfuerzo: la cola admite 64 instantáneas y reemplaza actualizaciones pendientes del mismo flujo; al saturarse descarta las más antiguas. La interfaz de Pi indica desconexión o pérdidas cuando están disponibles. Cada petición tiene un límite de un segundo. Al cerrar o recargar se intenta enviar las instantáneas finales pendientes y una trama de cierre de la instancia anterior, con un plazo total de un segundo; después se cancelan sus recursos. Si el colector no responde pueden perderse datos finales y se avisa en la interfaz cuando está disponible; no se garantiza la entrega. No es una prueba de instalación, ni de cobertura de todos los subagentes.

## Interfaz de sesiones

El botón secundario **Detalles** muestra hasta 64 instantáneas recientes, sustituyendo cada actualización de un flujo. **Ver historial** selecciona la sesión si está en la lista actual; actualízala si falta. El historial se carga por páginas y la selección no envía datos al modelo. La ausencia de eventos no demuestra que una sesión esté parada: la cobertura es desconocida y puede requerir recargar Gentle Shell.

## Contrato `aether.pi-live/v1`

Cada POST contiene un objeto JSON, máximo 1 MiB, sin campos adicionales:

| Campo | Contrato |
|---|---|
| `schema` | Cadena literal `aether.pi-live/v1`. |
| `observerId` | UUID aleatorio por instancia de sesión observada. |
| `sessionId` | ID real de `ctx.sessionManager.getSessionId()`. |
| `parentSessionId` | Opcional; solo un ID real y autoritativo, nunca inferido. Esta versión no lo envía. |
| `cwd` | Directorio informado por Pi, hasta 4096 unidades UTF-16, sin controles. |
| `streamId` | ID estable dentro de la instancia para cada mensaje o llamada. |
| `sequence` | Entero positivo creciente por observador, asignado al enviar. |
| `kind` | `session`, `message` o `tool`. |
| `phase` | `start`, `update`, `end` o `shutdown`; `shutdown` solo para `session`. |
| `text` | Instantánea legible, no un delta; máximo 65536 unidades UTF-16. La instantánea final sustituye la anterior. Las unidades sustitutas Unicode aisladas se reemplazan por U+FFFD, también en el límite del recorte. |
| `toolName`, `toolCallId` | Obligatorios para `tool`, ausentes en los demás tipos. |
| `truncated` | Booleano; si se recortó el texto, incluye el marcador `[truncado]`. |

Los identificadores admiten hasta 256 caracteres ASCII alfanuméricos o `_.:/-`, sin segmentos `.` ni `..`. Las tramas son datos no confiables, no autorizaciones. `pi_live::parse(&str) -> Result<Frame, String>` valida el esquema, tamaños y campos y vuelve a aplicar `assistant::redact` al texto; no emite eventos ni accede a archivos. Las pruebas Rust están en `src-tauri/src/pi_live/tests.rs`.

El filtrado es de mejor esfuerzo, no una garantía contra todos los secretos. Se omiten firmas de transporte y bloques de imágenes conocidos; texto de razonamiento visible, argumentos y resultados se conservan cuando están disponibles. Pueden existir formatos desconocidos o secretos no reconocidos. La decisión de privacidad aceptó ese riesgo residual; el colector mantiene la segunda redacción y todas las instantáneas deben tratarse como contenido sensible.
