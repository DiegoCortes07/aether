# Aether usa tu computador en tiempo real

Pídelo con tus palabras («abre Spotify y pon mi lista de favoritos») y confírmalo con un «okey». Aether ve tu pantalla y maneja tu ratón y tu teclado en Windows 11: hace clic, escribe, se desplaza y cambia de aplicación hasta terminar. Puedes corregirlo mientras trabaja y detenerlo en cualquier momento.

> [!IMPORTANT]
> Mientras el control está abierto, el modelo recibe **imágenes de tu pantalla**, con todo lo que se vea en ella. Cierra antes lo que no quieras compartir con su proveedor.

## Empezar

1. Escribe `/computer motor` para ver qué modelo mirará la pantalla. Con una clave de API de Anthropic, DeepSeek, OpenAI o Gemini (`/key`) funciona sin elegir nada, y cada paso gasta de esa cuenta. Sin clave, elige tu plan: `/computer motor neon` (Antigravity) o `/computer motor go` (OpenCode Go).
2. Pide algo en el chat, como se lo dirías a una persona: «abre el bloc de notas y escribe la lista de la compra», «usa mi computador para buscar un vuelo a Lima», «mándale un mensaje a Ana por WhatsApp».
3. Aparece una tarjeta con lo que va a hacer. Responde «okey», «sí» o «dale» con el teclado y empieza; «no» lo descarta. Si la frase era para el chat, envíala otra vez y le llega a él.

### Qué ves mientras trabaja

La **barra de Aether** sobre el escritorio dice la acción de cada momento. El chat muestra las últimas y en qué está:

```text
✓ Abrí spotify
✓ Hice clic en Spotify · 2 veces
✓ Escribí 21 caracteres en Spotify
● Mirando tu pantalla y dando el siguiente paso
```

- **✓** se hizo y **✕** no se pudo. Dice en qué programa, nunca qué texto escribió ni el título de la ventana.
- **◆** significa que espera: tu respuesta, que sueltes el ratón o que le digas «sigue».
- Al terminar queda una línea, `12 acciones en tu computador · 34,2 s`, y debajo su respuesta. Si cierras el control a medias, queda solo la línea. Con el control aún abierto, `/computer` muestra las últimas acciones.

Estas filas cambian cuando el modelo vuelve a mirar la pantalla, no durante cada acción. Tampoco tienen animación ni segundos: si la terminal está a la vista, Aether tomaría ese movimiento por un efecto de lo que hizo.

Si se atasca, Aether vuelve a mirar la pantalla, revisa qué ventanas hay abiertas y cambia de estrategia. Frena los clics repetidos y las idas y vueltas entre dos ventanas, aunque una animación siga moviéndose. Si no avanza, te pide un dato o deja la tarea sin terminar. Puedes orientarlo con algo concreto: «es la ventana del monitor 2».

### Corregirlo y pedirle más

Mientras trabaja, lo que escribas es para él: corrígelo sin más («no, el segundo»). Cuando termina, el chat vuelve a ser el de siempre. Durante dos minutos, una orden que solo puede ser para el computador («abre Spotify», «haz clic en…») sigue sin preguntar; cualquier otra, como «abre el navegador», muestra su tarjeta. Después el control se cierra.

Puedes referirte a lo anterior («ahora el siguiente»). Los pedidos anteriores sirven de contexto, no se vuelven a ejecutar como parte del nuevo encargo.

Si lo que pediste ya está hecho, Aether puede describir lo que ve sin volver a escribir el texto ni tocar otra ventana. Si pediste **ejecutar** una orden, una salida antigua no basta: el texto y el Enter deben llegar a la misma consola, aunque haya que volver a enfocarla.

Al abrir una aplicación, Aether comprueba que aparezca su ventana y quede al frente. Si no consigue identificarla, interrumpe los pasos que dependían de ella para no escribir en otro programa. Si un atajo falla, el modelo puede mirar qué pasó. Un rechazo de seguridad no se reintenta por esa vía.

En una orden como «abre el bloc, escribe lunes y guarda el archivo», abrir la ventana no basta. Aether pide al modelo un resultado por cada paso que reconoce y comprueba qué acciones llegaron al escritorio. Si solo vio que se abrió el bloc, o se escribió el texto pero falta el guardado, vuelve a mirar antes de continuar. Si sigue sin poder comprobarlo, lo dice en lugar de anunciar que terminó. La interpretación de las imágenes sigue dependiendo del modelo: comprueba el resultado si es importante.

| Quiero | Escribe |
|---|---|
| Empezar sin tarjeta | `/computer abre spotify y pon mi lista de favoritos` |
| Que todo lo que diga sea para el escritorio | «usa mi computador» y «okey», o `/computer on` |
| Más tiempo | `/computer on 1h`, también con el control ya abierto (30 minutos si no lo dices, dos horas como máximo) |
| Terminar | `/computer off` |

Si Aether no reconoce que hablas del computador, empieza por ahí («usa mi computador para…») o termina con «con computer use». Lo que parece una petición sobre código, como «agrega soporte para el mouse», va al chat.

«Abre una terminal», «abre PowerShell» y «abre el símbolo del sistema» también muestran la tarjeta. Si acabas de terminar otra tarea, la nueva orden sigue necesitando tu visto bueno. «¿Cómo abro una terminal?» y «abre la terminal de mi agente» se quedan en el chat.

## Detener

| Tecla o comando | Qué hace |
|---|---|
| Mover el ratón o pulsar una tecla | Aether suelta el control al instante y espera a que termines. |
| **Esc** dos veces | Detiene la tarea. El control sigue abierto. |
| **Ctrl+Alt+Shift+Retroceso** | Cierra el control desde cualquier aplicación. |
| **Ctrl+X** en el chat, `/computer para` | Detiene la tarea. Si hay otro agente usando el control, le retira el permiso. |
| Escribir «para» en el chat | Lo mismo. Si el chat también está trabajando, corta su turno, como Ctrl+X. |
| `/computer pausa` y `/computer sigue` | Lo deja quieto y lo reanuda. |
| `/computer off` | Cierra el control. |

El control también se cierra solo cuando se acaba el tiempo, tras 10 minutos sin usarse (dos si lo abriste para una sola tarea) o si algo falla.

## Lo que te pregunta antes

Aether se detiene y espera tu permiso antes de **enviar, pagar, borrar, publicar o instalar**. También si llega ahí con el teclado o arrastrando algo a la papelera. Confirma con **Ctrl+Alt+Enter** o escribiendo «sí» en el chat; **Esc** lo descarta. Sin respuesta en 90 segundos no lo hace. Ni la voz ni el modelo pueden confirmar.

Nunca opera, aunque se lo pidas:

- campos de contraseña y gestores de contraseñas;
- ventanas de administrador;
- la propia ventana de Aether, las terminales que ya tenías abiertas y las de otros agentes.

> [!WARNING]
> Estas reglas reconocen los controles por su nombre y su tipo. Una aplicación que no describa bien sus botones puede escapar a ellas. No lo dejes solo con algo que no puedas deshacer.

## Abrir una terminal

Con «abre una terminal» o «abre el símbolo del sistema», Aether abre **CMD en una consola nueva y visible**. También puedes pedir «abre PowerShell» (Windows PowerShell) o «abre pwsh» (PowerShell 7 instalado en su carpeta habitual). «Windows Terminal» se interpreta como una petición de consola: usa CMD, no una pestaña de la aplicación Windows Terminal.

La consola arranca en tu carpeta de usuario, sin ejecutar un comando de inicio. Si vuelves a pedir la misma, la trae al frente. Solo reconoce las que abrió durante este control. Si Windows no permite identificar la ventana o si Aether está elevado, avisa y no usa otra en su lugar.

Prueba con «abre CMD, ejecuta ver y dime qué versión aparece». Lee la orden **completa en la barra** y comprueba dónde está el cursor. Confirma con **Ctrl+Alt+Enter** o «sí» escrito; **Esc** cancela. Si no ves la línea o no reconoces el contenido de la consola, no confirmes. Al escribir se añade a lo que ya estuviera en pantalla. No es un entorno aislado: la orden se ejecuta con tus permisos.

Se confirma cada entrada, incluso si es solo texto. Una línea y su Enter final pueden confirmarse juntos; un Enter pedido aparte vuelve a preguntar. No se aceptan varias líneas, pegado, tabulaciones, clics o atajos en esa consola. Si la orden no cabe entera en la barra, no se escribe. La vista previa no se añade al registro de acciones.

**No dejes trabajos largos en esa consola.** Está ligada al control del escritorio: al cerrarlo, también por tiempo agotado, se cierra la consola.

## Hablarle

Con la [voz](aether-voz.md) activada, pulsa **F2** y dilo. La tarjeta se confirma con el teclado. Desde que le hablas, el micrófono queda abierto mientras el control te atiende: di lo siguiente sin pulsar nada. Si solo escribes, el micrófono no se abre. «Para», «espera» y «sigue» actúan al momento. **Ctrl+Shift+Espacio** empieza a escuchar desde cualquier aplicación. Lo que pidas en voz alta se responde en voz alta.

## Elegir el modelo

`/computer motor` muestra la lista y cuáles tienen clave. El orden automático usa el primero que esté listo. `/computer motor <alias>` lo fija, `/computer motor <motor>/<modelo>` usa otro que vea imágenes, y `/computer motor auto` vuelve al automático. No cambia el modelo del chat.

Los planes de Antigravity, OpenCode, Claude Code y Codex pasan por su propio programa en cada paso: no piden clave, pero tardan más que una API directa. El automático nunca los usa por su cuenta.

Una medición de cada uno, el 24 de diciembre de 2026, con «abre la calculadora y suma dos números». Los cuatro dieron el resultado correcto:

| Alias | Modelo | Tarea completa | Primera orden de cada paso |
|---|---|---|---|
| `haiku` | Claude Haiku 5.5, clave de Anthropic | 3,5 s | 1,2 s |
| `flash` | DeepSeek V4.1 Flash, clave de DeepSeek | 4,9 s | 1,9 s |
| `go` | DeepSeek V4.1 Flash, plan de OpenCode Go | 13 s | 6,5 s |
| `neon` | Gemini 4 Neon (high), plan de Antigravity | 28 s | 18 s |

Un modelo pequeño responde antes y suele bastar para tareas cortas. Uno más capaz acierta más en pantallas densas, pero cada paso tarda más. `/computer` muestra la mediana de la reacción en la sesión actual.

## Usarlo desde Claude Code, Codex u OpenCode

Otros agentes pueden usar el mismo control con su propio modelo y su propia suscripción:

1. Escribe `/computer connect claude` (o `codex`, `opencode`, `agy`). Aether ejecuta el comando con el que ese agente añade un servidor MCP. Cambia la configuración de ese programa.
2. Reinicia el agente.
3. Abre el control aquí con `/computer on` y pídele a él lo que necesites. La primera vez, Aether te pregunta si lo dejas. Cualquier parada tuya le retira el permiso, y para seguir tiene que pedírtelo otra vez.

El agente recibe dos herramientas: `computer_look`, que mira, y `computer_do`, que ejecuta una lista de pasos y devuelve cómo quedó la pantalla. Le valen las mismas reglas, las mismas teclas para detenerlo y las mismas preguntas. Sin un control abierto no puede hacer nada. Si no tienes un modelo con visión para Aether, `/computer on` abre el control solo para estos agentes y el chat sigue igual.

Para añadirlo a mano en otro cliente MCP, el programa es `aether-computer-mcp.exe --computer-mcp`, en la carpeta `bin` de los [datos de Aether](ARCHITECTURE.md#datos-locales). `/computer connect` lo deja ahí.

## Qué se guarda

El registro local anota cada acción con su tipo, el programa y el resultado. No guarda imágenes, títulos de ventanas ni lo que se escribió. Tus peticiones y las respuestas quedan en el historial del chat, como cualquier mensaje, salvo en las conversaciones que Aether no guarda.

## Si algo no va

| Mensaje o síntoma | Qué hacer |
|---|---|
| No hay un modelo con visión listo | Guarda una clave con `/key`, elige tu plan con `/computer motor`, o conecta un agente con `/computer connect`. |
| No escribe en un programa abierto como administrador | Windows no lo permite. Ábrelo sin permisos de administrador. |
| Sale la tarjeta y hablabas del código | Responde «no» y envía la frase otra vez. |
| No aparece la tarjeta | Añade «con computer use» a lo que pides, o usa `/computer <tarea>`. |
| Se detiene solo | Detectó tu mano en el ratón o el teclado. Suéltalos. |
| Falla los clics | Prueba un modelo más capaz con `/computer motor`. |

Para dar acceso a **una sola ventana** y confirmar cada acción, usa el [control de una ventana](aether-computer-use.md).

Código: [motor](../crates/aether-desktop/src/lib.rs), [sesión y permisos](../src-tauri/src/aether/pilot/mod.rs), [reglas de lo que no se toca](../crates/aether-desktop/src/risk.rs).
