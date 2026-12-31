# Lugar de inicio del agente

Al iniciar un agente desde la pantalla de elección, elige primero **Este PC** o **Máquina virtual**.

La ventana muestra los dos lugares, uno debajo del otro, y el agente aparece dentro del que tienes elegido. `↑` y `↓` cambian de lugar, `←` y `→` cambian de agente sin perder el lugar, y un clic sobre un lugar lo elige. La línea **Dónde** dice en cada momento dónde trabajaría el agente, y el borde inferior, qué hace `Enter` en ese lugar. En una terminal baja o estrecha los dibujos dejan paso a dos filas con las mismas opciones. El [prototipo](../prototipos/lugar-de-inicio.html) enseña ambas formas con cada agente.

## Este PC

**Este PC** sigue el flujo existente: elige el agente, el modelo disponible localmente y, cuando corresponda, su esfuerzo o perfil. La selección local sigue siendo la opción inicial.

## Máquina virtual

Elige **Máquina virtual** y pulsa **Enter**. Con `←` y `→` puedes elegir Codex, Claude Code, Antigravity, OpenCode o Gentle Shell aunque no estén instalados en este PC. Elige **Usar configuración de la VM** para usar el modelo de esa cuenta, o elige un modelo y, si corresponde, su esfuerzo. Los perfiles de Gentle Shell guardados en este PC no se envían a la máquina.

La lista muestra los agentes que admite AETHER, no las sesiones disponibles en tu cuenta. AETHER busca una máquina preparada para el agente elegido y conserva la carpeta y la tarea originales. Antes del envío, revisa la tarjeta de `cloud_machine` y confirma. Si no hay una cuenta apta, rechazas la tarjeta o la cierras, AETHER no cambia de agente ni inicia nada en tu PC.

Si eliges un modelo distinto al predeterminado de la máquina virtual o un esfuerzo explícito, el nodo de la máquina debe admitir opciones por encargo (`agent_launch_options`); si es anterior, AETHER no envía el trabajo y te indica ejecutar de nuevo el [instalador](vm-installer.md).

Los [modos de despacho](../launch-picker.md#modos-de-despacho) requieren un nodo que anuncie `agent_launch_mode`. Si falta esta capacidad, AETHER detiene el envío. La tarjeta de confirmación muestra el modo junto al modelo y al esfuerzo. Antigravity recibe `/swarm` delante del encargo completo en un solo mensaje de entrada `stream-json`.

Una misión con handoff lo lleva completo, [adaptado al lugar donde se va a leer](../aether-handoffs.md#en-la-máquina-virtual). La tarjeta muestra el texto exacto que recibirá el agente. En este PC no se crea ninguna rama, carpeta ni archivo de handoff para esa misión.

La opción aparece solo cuando puede conservarse la solicitud completa. No se ofrece, y verás directamente el selector local con el motivo, si:

- hay imágenes compartidas o adjuntas;
- hay encargos en cola que empezarían con la misma elección;
- la tarea requiere una confirmación de riesgo adicional;
- el proyecto no tiene Git o ningún commit;
- el encargo depende de un cambio de AETHER que no está en un commit;
- el handoff pasa de 64 KB.

La máquina necesita un programa de Aether que reciba handoffs. Si es anterior, no se envía nada y se indica que ejecutes de nuevo el [instalador](vm-installer.md). Tampoco se envía si la carpeta cambió de commit desde que se propuso la misión: pídela otra vez.

El trabajo en la máquina virtual es independiente del inicio local; el resultado se consulta y devuelve mediante el flujo de Compute. Esta opción no autoriza iniciar, compilar, transferir ni descargar trabajo sin las confirmaciones que ese flujo requiere.
