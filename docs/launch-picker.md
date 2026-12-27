# La pantalla de inicio de un agente

Cuando pides un agente en el chat, Aether abre una pantalla para elegir **agente, modelo y esfuerzo** (y perfil, en Gentle Shell). Esa pantalla es la única confirmación: al pulsar **Enter** en el último paso, Aether crea la rama si hace falta, abre el agente y le entrega su tarea. El chat no vuelve a preguntar.

| Tecla | Qué hace |
|---|---|
| ←/→ | Cambia de agente |
| ↑/↓ | Mueve la selección |
| Tab | Filtra por familia o proveedor |
| / | Busca |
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

## Ultracode en Claude Code

Con Claude Code, **ultracode** aparece bajo los niveles de esfuerzo, justo antes de «por defecto». Elígelo para que Claude planifique por su cuenta workflows con varios subagentes; gasta más cuota que un esfuerzo normal. Si lo pides en el chat («lanza Claude con Opus en ultracode»), comprueba en la pantalla que está marcado antes de lanzar.

- Aether inicia el agente con `claude --effort ultracode`: la sesión empieza en `xhigh` con el modo activo. Requiere Claude Code 2.1.203 o posterior.
- Solo aparece en los modelos que admiten `xhigh`. Opus 4.6 y Sonnet 4.6, por ejemplo, no lo ofrecen.
- Claude informa del nivel, no del modo. Por eso la tarjeta de la misión dice «muy alto (ultracode pedido)». Si desactivaste los workflows en Claude Code, la sesión arranca sin ultracode y Aether no puede saberlo. Y si `CLAUDE_CODE_EFFORT_LEVEL` o un límite de esfuerzo imponen otro nivel, Aether avisa de que la sesión no corre en lo aprobado, aunque el modo siga activo.
- Vale para los agentes que lanzas, no para el `/effort` del chat de Aether.

Dentro de la sesión, `/effort ultracode off` lo apaga (Claude Code 2.1.284 o posterior). Fuente: [configuración de modelos de Claude Code](https://code.claude.com/docs/en/model-config).

## Cuándo sigue preguntando el chat

La elección autoriza lo que la pantalla mostró, y nada más. Aparece la tarjeta de siempre, con su «sí» o su `AUTORIZO PELIGRO`, cuando:

- La terminal es tan baja que algo de lo anterior no cupo: un agente que también se lanza, lo que va con el encargo, un riesgo. El pie dice «Enter sigue».
- El encargo depende de otra decisión, por ejemplo si conservas o deshaces un cambio que Aether hizo en tu carpeta.
- Eliges escribiendo en el chat en vez de usar la pantalla: un «sí» toma lo marcado y pasa a la tarjeta. Por voz nunca se autoriza un inicio.

En esa tarjeta puedes escribir **cambiar modelo** para volver a la pantalla.

El modo plan, el límite de tiempo, las reglas de carpetas y el registro de auditoría no cambian. Tampoco los comandos que escribes tú, como `/new`.

## Si se abre mientras escribes

La pantalla se abre sola en cuanto Aether prepara el inicio. Durante medio segundo no acepta teclas, y cada letra que sigas escribiendo vuelve a contar ese tiempo. Así, un Enter que era para el chat no lanza ni cancela nada.
