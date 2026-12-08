# Cuándo anuncia Aether que un agente terminó su tarea

Un agente puede cerrar un turno y seguir trabajando. El panel y las notificaciones deben reservar «terminó su tarea» para una **declaración del agente raíz**, no para la ausencia de actividad.

## Causa del falso aviso

En la versión anterior al cambio, `src-tauri/src/tui/finished.rs:127-171` interpretaba la transición de trabajo a reposo, o el fin de una espera, como finalización; `src-tauri/src/tui/chat.rs:1555` dibujaba el aviso. Por separado, `src-tauri/src/notify/events.rs:68-75` convertía `TurnEnd` en `Finished` por duración o ediciones. Ninguna de esas observaciones expresa la intención del agente.

## Contrato

- **Declaración:** la última línea del mensaje del asistente raíz es exactamente `AETHER:TASK_DONE`. En misiones de rama se reconoce también la línea final existente `RAMA LISTA PARA INTEGRAR: sí`. No se leen como declaraciones los prompts, las salidas de herramientas ni los mensajes de subagentes.
- **Veto:** si Aether observa una pregunta, un permiso o trabajo dependiente pendiente, no anuncia el fin. Cuando se despeja la espera no recupera una declaración rechazada. La actividad posterior revierte el estado de terminado; un aviso ya entregado no se puede retirar.
- **Alcance:** Claude, Codex, Gentle Shell, Antigravity y OpenCode comparten el contrato de eventos. Si el adaptador no entrega texto fiable, la captura está apagada o el agente no declara fin, no hay aviso de finalización. No se activa la captura de texto para detectar esta marca.
- **Qué significa:** la declaración informa que el agente da por terminada su tarea. No es un comprobante de que las pruebas pasaron ni una autorización para integrar.

Se descartaron el silencio, la duración del turno, las ediciones y el cierre de la terminal: también ocurren en pausas o interrupciones. Ante evidencia insuficiente, Aether conserva el estado observado.
