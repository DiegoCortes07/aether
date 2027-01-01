# La pantalla de inicio de un agente

Cuando [pides un agente en el chat](aether-dispatch.md), revisa primero **Dónde** y luego el **pie de la pantalla**. Elegir un lugar no lanza al agente. El pie indica cuándo vas a autorizar el trabajo.

1. **Lugar y agente.** Si ves **Este PC** y **Máquina virtual**, cambia de lugar con **↑/↓** y de agente con **←/→**. La selección inicial es local. Si solo aparece el selector local, revisa el motivo antes de seguir: [cuándo se ofrece la VM](compute/launch-location.md#máquina-virtual).
2. **Modelo y opciones.** El modelo pedido o recomendado aparece marcado. En la VM puedes elegir **Usar configuración de la VM**; no se copian los perfiles locales de Gentle Shell. Si eliges un modelo, las opciones siguientes dependen del programa.
3. **Confirmación.** Revisa el resumen antes de pulsar **Enter**. Si no quieres iniciar el trabajo, cancela con **Esc** fuera de la búsqueda.

| Si el pie dice… | Al pulsar Enter… |
|---|---|
| **Enter sigue** | Pasas al siguiente paso o a una [tarjeta de confirmación](#cuándo-sigue-preguntando-el-chat). |
| **Enter lanza** | Aceptas el inicio que ves, incluido el envío si elegiste una VM. No esperes otro «sí». |
| **Enter autoriza y lanza** | Autorizas también el riesgo que la pantalla describe. |

## Teclas del selector

| Tecla | Qué hace |
|---|---|
| ←/→ | Cambia de agente |
| ↑/↓ | Mueve la selección |
| Tab | Filtra por familia o proveedor |
| / | Busca |
| M | Activa o desactiva el modo disponible en el último paso |
| Enter | Ejecuta la acción indicada en el pie |
| Esc | Sale de la búsqueda; fuera de ella, cancela el inicio |

## Qué dice antes de lanzar

Antes de autorizar el inicio, comprueba estos datos:

- **Para qué**: la tarea del agente.
- **Dónde**: su rama y carpeta propias, con el commit del que parte, o la carpeta en la que trabajará directamente.
- **Además**: imágenes que se comparten, el historial del chat si va en el encargo, otros agentes que el encargo menciona, o que la carpeta quedará guardada.
- **También lanza**: los demás agentes del mismo mensaje que empiezan con esta elección. Uno que no nombra su modelo usa el que elijas, y solo si es para el mismo agente.
- **Riesgo**: por qué la tarea es peligrosa. Enter la autoriza y el pie lo dice.

Los textos largos se abrevian y terminan en «…»: la tarea, a diez líneas; la carpeta y cada agente que también se lanza, a dos; la nota sobre otros agentes, a 300 caracteres. Los riesgos y lo demás que va con el encargo salen siempre enteros.

Para leer el [encargo completo](aether-handoffs.md) después del lanzamiento, selecciona el agente en el radar y pulsa **h**. También funciona para [agentes en una VM](compute/launch-location.md): no hace falta reconectar.

## Qué puedes elegir en cada agente

| Agente | Qué revisar |
|---|---|
| Codex | Modelo y esfuerzo, si el modelo lo permite. |
| Claude Code | Modelo y esfuerzo. El modo opcional `/ultracode` requiere un modelo compatible con `xhigh`. |
| Antigravity | La variante del modelo ya incluye el esfuerzo. Con una tarea inicial puedes marcar `/swarm`. |
| OpenCode | El modelo debe existir en la configuración de OpenCode. No hay selector de esfuerzo. |
| Gentle Shell | En este PC puedes elegir un [perfil local](aether-gentle-shell-profiles.md). |

Si Aether rechaza una opción, lee el aviso sobre la lista y corrige la selección. Para enviar opciones explícitas o un modo a una VM, comprueba también [qué admite el nodo](compute/launch-location.md#máquina-virtual).

## Modos de despacho

Pulsa **M** o haz clic en la casilla del modo. Si estás buscando, sal de la búsqueda con **Esc** antes de pulsar **M**. Comprueba la marca **✓** y el modelo o nivel seleccionado antes de pulsar **Enter**. La elección solo afecta al despacho. El `/effort` del chat de Aether sigue igual.

### Antigravity y `/swarm`

Al despachar una tarea, marca **/swarm** en la lista de modelos de Antigravity. Puedes elegir cualquier variante de esfuerzo del catálogo. Por ejemplo, si eliges `gemini-4-neon-low`, Aether conserva ese identificador y envía `/swarm` seguido de la tarea en un único mensaje. Si la tarea apunta a un handoff, conserva la referencia. Para abrir una sesión sin tarea inicial se omite la casilla.

La versión de Antigravity instalada en el destino debe reconocer el comando en el canal de entrada utilizado. La tarjeta identifica el modo solicitado. No confirma que Antigravity haya creado subagentes.

### Claude Code y `/ultracode`

Elige un modelo que admita `xhigh`. En el paso **Esfuerzo**, marca **/ultracode** y elige cualquiera de los niveles disponibles o «por defecto». Claude puede organizar el trabajo con varios subagentes y consumir más cuota.

- Aether usa `claude --effort ultracode` (Claude Code 2.1.203 o posterior). Su nivel inicial habitual es `xhigh`. Si eliges otro nivel, Aether establece `CLAUDE_CODE_EFFORT_LEVEL` solo para ese proceso. Esta combinación requiere un host de terminal actualizado en el PC.
- Claude informa del nivel de esfuerzo. La tarjeta distingue el nivel observado de la solicitud de `/ultracode`. Si los workflows están desactivados en Claude Code, Aether no puede confirmar la activación del modo.

Dentro de la sesión, `/effort ultracode off` lo apaga (Claude Code 2.1.284 o posterior). Fuente: [configuración de modelos de Claude Code](https://code.claude.com/docs/en/model-config).

## Cuándo sigue preguntando el chat

La elección autoriza lo que la pantalla mostró, y nada más. Aparece la tarjeta de siempre, con su «sí» o su `AUTORIZO PELIGRO`, cuando:

- La terminal es tan baja que algo de lo anterior no cupo: un agente que también se lanza, lo que va con el encargo, un riesgo. El pie dice «Enter sigue».
- El encargo depende de otra decisión, por ejemplo si conservas o deshaces un cambio que Aether hizo en tu carpeta.
- Eliges escribiendo en el chat en vez de usar la pantalla: un «sí» toma lo marcado y pasa a la tarjeta. Por voz nunca se autoriza un inicio.

En esa tarjeta puedes escribir **cambiar modelo** para volver a la pantalla.

El límite de tiempo, las reglas de carpetas y el registro de auditoría no cambian. Tampoco los comandos que escribes tú, como `/new`.

## Si se abre mientras escribes

La pantalla se abre sola en cuanto Aether prepara el inicio. Durante medio segundo no acepta teclas, y cada letra que sigas escribiendo vuelve a contar ese tiempo. Así, un Enter que era para el chat no lanza ni cancela nada.
