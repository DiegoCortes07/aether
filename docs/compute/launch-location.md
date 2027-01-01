# Lugar de inicio del agente

Al [pedir un agente](../aether-dispatch.md), elige **Este PC** o **Máquina virtual** si la [pantalla de inicio](../launch-picker.md) ofrece ambos lugares. Si solo ves el selector local, revisa [qué impide el envío](#si-no-aparece-máquina-virtual) antes de continuar.

La ventana muestra los dos lugares, uno debajo del otro, y el agente aparece dentro del que tienes elegido. `↑` y `↓` cambian de lugar, `←` y `→` cambian de agente sin perder el lugar, y un clic sobre un lugar lo elige. La línea **Dónde** dice en cada momento dónde trabajaría el agente, y el borde inferior, qué hace `Enter` en ese lugar. En una terminal baja o estrecha los dibujos dejan paso a dos filas con las mismas opciones. El [prototipo](../prototipos/lugar-de-inicio.html) enseña ambas formas con cada agente.

## Este PC

**Este PC** sigue el flujo existente: elige el agente, el modelo disponible localmente y, cuando corresponda, su esfuerzo o perfil. La selección local sigue siendo la opción inicial.

## Máquina virtual

Elige **Máquina virtual** y pulsa **Enter**. Con `←` y `→` puedes elegir Codex, Claude Code, Antigravity, OpenCode o Gentle Shell aunque no estén instalados en este PC. Elige **Usar configuración de la VM** para usar el modelo de esa cuenta, o elige un modelo y, si corresponde, su esfuerzo. Los perfiles de Gentle Shell guardados en este PC no se envían a la máquina.

**Fíjate en el pie de la pantalla.** Elegir el lugar solo inicia las comprobaciones de la VM. Cuando el pie dice **Enter lanza**, pulsarlo autoriza el envío de esa tarea con el agente y las opciones elegidas. AETHER no vuelve a preguntar «¿Lo hago?». Solo viaja el código del último commit, no los cambios sin confirmar. Si dice **Enter sigue**, [aún falta una decisión](#cuándo-se-pide-confirmación).

La lista muestra los agentes que admite AETHER, no las sesiones disponibles en tu cuenta. AETHER busca una máquina preparada para el agente elegido y conserva la carpeta y la tarea originales. Si no hay una cuenta apta, no cambia de agente ni inicia nada en tu PC.

Si eliges un modelo distinto al predeterminado de la máquina virtual o un esfuerzo explícito, el nodo de la máquina debe admitir opciones por encargo (`agent_launch_options`); si es anterior, AETHER no envía el trabajo y te indica ejecutar de nuevo el [instalador](vm-installer.md).

Los [modos de despacho](../launch-picker.md#modos-de-despacho) requieren un nodo que anuncie `agent_launch_mode`. Si falta esta capacidad, AETHER detiene el envío. Si hace falta una tarjeta de confirmación, muestra el modo junto al modelo y al esfuerzo. Antigravity recibe `/swarm` delante del encargo completo en un solo mensaje de entrada `stream-json`.

**Para leer el encargo, selecciona el agente en el radar y pulsa `h`.** No hace falta abrir su terminal ni volver a conectarse a la VM. Antes de iniciar el agente, AETHER guarda una copia privada en Markdown para esa ejecución. No crea una rama ni un worktree local para el inicio.

Si la misión lleva un handoff, verás el documento completo [adaptado a la VM](../aether-handoffs.md#en-la-máquina-virtual). Si solo enviaste una tarea breve, AETHER prepara el documento a partir de esa tarea y del commit de origen. El agente ya está en la nube: debe compilar y ejecutar las pruebas pertinentes allí, respetando las restricciones del encargo.

## Si no aparece Máquina virtual

La opción aparece solo cuando puede conservarse la solicitud completa. No se ofrece, y verás directamente el selector local con el motivo, si:

- hay imágenes compartidas o adjuntas;
- hay encargos en cola que empezarían con la misma elección;
- la tarea requiere una confirmación de riesgo adicional;
- el proyecto no tiene Git o ningún commit;
- el encargo depende de un cambio de AETHER que no está en un commit;
- el handoff pasa de 64 KB.

La máquina necesita un programa de Aether que reciba handoffs. Si es anterior, no se envía nada y se indica que ejecutes de nuevo el [instalador](vm-installer.md). Tampoco se envía si la carpeta cambió de commit desde que se propuso la misión: pídela otra vez.

## Cuándo se pide confirmación

Si la pantalla no alcanza a mostrar el inicio de la tarea o alguno de sus avisos, el pie dice **Enter sigue** y puedes revisar la tarjeta en el chat. Un riesgo adicional detectado al preparar el encargo o un reinicio de la VM requieren su propia autorización.

La elección solo vale para ese inicio. Los [envíos pedidos directamente en el chat](ask.md), las compilaciones y las demás operaciones de Compute conservan sus confirmaciones.
