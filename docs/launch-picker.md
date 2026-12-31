# La pantalla de inicio de un agente

Cuando pides un agente en el chat, Aether abre una pantalla para elegir **agente, modelo, esfuerzo y modo** según el programa, y perfil en Gentle Shell. Al pulsar **Enter** en el último paso de un inicio local, Aether crea la rama si hace falta, abre el agente y le entrega su tarea. Si hace falta otra confirmación, el pie lo indica.

| Tecla | Qué hace |
|---|---|
| ←/→ | Cambia de agente |
| ↑/↓ | Mueve la selección |
| Tab | Filtra por familia o proveedor |
| / | Busca |
| M | Activa o desactiva el modo disponible en el último paso |
| Enter | Pasa al paso siguiente; en el último, lanza |
| Esc | Cancela: no se inicia nada |

El borde inferior dice siempre qué hará Enter: «Enter sigue», «Enter lanza» o «Enter autoriza y lanza».

## Qué dice antes de lanzar

Como no hay otra confirmación, la pantalla dice todo lo que decide ese Enter:

- **Para qué**: la tarea del agente.
- **Dónde**: su rama y carpeta propias, con el commit del que parte, o la carpeta en la que trabajará directamente.
- **Además**: imágenes que se comparten, el historial del chat si va en el encargo, otros agentes que el encargo menciona, o que la carpeta quedará guardada.
- **También lanza**: los demás agentes del mismo mensaje que empiezan con esta elección. Uno que no nombra su modelo usa el que elijas, y solo si es para el mismo agente.
- **Riesgo**: por qué la tarea es peligrosa. Enter la autoriza y el pie lo dice.

Los textos largos se abrevian y terminan en «…»: la tarea, a diez líneas; la carpeta y cada agente que también se lanza, a dos; la nota sobre otros agentes, a 300 caracteres. Los riesgos y lo demás que va con el encargo salen siempre enteros.

No cabe aquí el documento completo que recibe el agente. Una vez lanzado, léelo con **h** en el radar.

El modelo que pediste, o el recomendado, aparece marcado. Aether valida modelo, esfuerzo y perfil contra el catálogo antes de lanzar; si algo no existe, lo dice sobre la lista.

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
