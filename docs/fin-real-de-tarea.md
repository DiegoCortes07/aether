# Fin real de tarea
Separar la actividad observada de la declaración de fin. Trabajo exclusivo en esta rama.

## Specs
S1. «fin de turno, idle repetido, subagentes vivos, proceso en segundo plano o pregunta pendiente NO producen «terminó su tarea»»
S2. «una señal explícita de fin sí produce exactamente un aviso; reanudar tras el fin revierte el estado»
S3. «Cubrir todos los programas (claude, codex, gentle-shell, agy, opencode) con degradación clara cuando un programa no pueda emitir la señal.»
S4. «sin cambios no relacionados.»

## Tasks
T1 S1-S3 · inline · diseño, contrato de señal y lanzamiento · pendiente
T2 S1-S2 · worker · proyección de estado del panel · pendiente
T3 S1-S2 · worker · notificaciones de escritorio · pendiente
T4 S1-S4 · inline + verify · verificación rápida y completa · pendiente

## Log
L1. Lee primero el handoff: C:\Users\diego\AppData\Local\agent-radar\aether/handoffs\a7fbe1.md
L2. Causa: src-tauri/src/tui/finished.rs:127-171 interpreta pasar de working a idle (o quedarse sin pendientes) como fin; src-tauri/src/tui/chat.rs:1555 anuncia que terminó la tarea. Por separado, src-tauri/src/notify/events.rs:68-75 convierte TurnEnd en Finished por duración o ediciones. Ninguna observación expresa intención.
L3. Protocolo: línea final exacta AETHER:TASK_DONE en un mensaje del asistente raíz, nunca en un prompt, salida de herramienta o texto citado en mitad de una respuesta. Para misiones con línea final obligatoria se acepta también la línea existente exacta RAMA LISTA PARA INTEGRAR: sí. La marca declara fin, no éxito de las pruebas. Si no hay texto fiable, no hay anuncio. La actividad posterior invalida la declaración y no se promociona una pausa al desaparecer una espera. Se descartan el silencio, el cierre de terminal y el diff como pruebas de fin.
