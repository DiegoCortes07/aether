# Reanudar una sesión nativa sin duplicar contexto

Un **cursor** identifica el punto en que una CLI dejó una conversación. Sirve para evitar que el siguiente turno incluya de nuevo lo que esa sesión ya recibió. Es distinto del chat local que eliges con `/resume`.

## Ejemplo: Codex → Claude → Codex

1. Conversas con Codex en un chat guardado. AETHER puede conservar una referencia a la sesión y al último turno válido.
2. Cambias a Claude en el mismo chat. Claude recibe la [proyección de la charla](portable-conversation.md), no el identificador de Codex.
3. Al regresar a Codex, AETHER comprueba el ámbito y el tramo que falta. Si la referencia sigue siendo válida y el tramo coincide en contenido y orden con el final del historial, puede enviar solo la diferencia junto con el contexto vigente.
4. Sin una coincidencia verificable usa la proyección local acotada. Que se vuelva a enviar más contexto no implica que se haya perdido tu chat.

## Cuándo se descarta el atajo

El vínculo se restringe al chat guardado, proveedor, modelo, perfil, proyecto, destino de trabajo y política efectiva, incluidas las raíces autorizadas. Los adjuntos y las entradas privadas o volátiles pueden excluir la reanudación. Un cambio de permisos o destino no debe heredar contexto oculto bajo las reglas anteriores.

- **Codex y Claude Code:** el cursor se toma antes de utilizarlo. No se presupone que una sesión cubre un tramo que no coincide con la conversación local.
- **AGY y OpenCode:** para omitir el historial sobre ACP no basta con que exista un identificador: debe funcionar `session/load` y verificarse la reproducción de la respuesta anterior. OpenCode no continúa como sesión nativa una respuesta antigua del protocolo JSON.
- **API:** las llamadas usan contexto proyectado, no el cursor de una CLI.

Para desactivar esta continuidad, arranca Aether con `AETHER_NATIVE_CHAT_MEMORY=off`. El valor por defecto equivale a `scoped`. Al procesar el vínculo con la opción desactivada, AETHER invalida su reutilización y descarta las referencias del chat. No borra los archivos de la CLI ni desactiva la transcripción normal. Confirmaciones, cancelación y medición siguen siendo por turno.

Código: [vínculo y diferencia de historial](../src-tauri/src/aether/chat_session.rs), [Codex](../src-tauri/src/assistant_codex_native.rs), [Claude](../src-tauri/src/assistant_claude_native.rs), [AGY](../src-tauri/src/assistant_agy_native.rs) y [OpenCode](../src-tauri/src/assistant_opencode_native.rs).
