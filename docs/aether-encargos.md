# Encargos que llegan solos hasta el final

**Un encargo es trabajo de uno o varios agentes que Aether lleva hasta el final sin que tengas que estar pendiente.** Lanza a los agentes, los sigue, junta sus ramas, comprueba el resultado, corrige lo que falle y lo deja donde le dijiste. Sigue en marcha aunque cierres la ventana, y el chat queda libre para otra cosa.

¿Te vas por la noche y quieres ideas para revisar al volver? Eso es la [mesa de trabajo](aether-workbench.md), que nunca integra por su cuenta.

## Pedir uno

Escribe en el chat qué tiene que hacer cada agente, dónde termina el trabajo y dónde se comprueba:

```text
En tienda, lanza tres agentes para el buscador, los pagos y los temas.
Cuando terminen intégralos en develop y compila en la nube.
```

1. Aether responde con quién hace qué, y empieza en ese momento.
2. Si falta algo que solo tú sabes, lo pregunta en esa misma respuesta. Los agentes trabajan mientras tanto.
3. Al terminar cuenta en el chat qué quedó hecho, en qué commit, qué se comprobó y qué quedó fuera.

**Tu mensaje es el permiso, y cubre solo lo que dice.** Lo que no dijiste se resuelve así:

| Si no dijiste… | Aether… |
|---|---|
| En qué rama termina | Te lo pregunta antes de integrar. También vale «en una rama aparte» |
| Dónde se comprueba | Elige la nube si pediste compilar y hay una máquina preparada para ese proyecto; si no la hay, te pregunta. Si solo son pruebas, usa este PC. Lo dice al empezar |
| Qué agente hace cada parte | Elige según la tarea y la cuota que te queda |
| Que lo publique | No hace push, ni abre un PR, ni crea una versión |

- Si no entiende del todo tus palabras, te muestra el plan y espera. «Sí» lo empieza y «no» lo descarta.
- Puedes reservarte un paso: «compila cuando yo te diga», «avísame antes de integrar».
- Lo que pegas o citas no autoriza nada. Solo cuenta lo que escribes tú.
- Si pides algo para después («y luego escribe las notas de la versión»), el chat lo hace cuando el encargo termina bien.
- Un encargo es de un proyecto. Para varios proyectos pide uno por cada uno: avanzan a la vez y un bloqueo en uno no frena a los demás.

## Seguirlo y cambiarlo

La [lista de encargos](aether-tui.md#lista-de-encargos) se abre con **Ctrl+T** y tacha cada paso cuando termina. En el chat basta con decirlo:

| Escribe | Qué pasa |
|---|---|
| `cómo va el encargo` | Cuenta los pasos hechos, en qué está y lo que espera de ti |
| `pausa el encargo` · `sigue con el encargo` | No empieza nada nuevo hasta que digas que siga. Los agentes que ya trabajan terminan lo suyo |
| `cancela el encargo` | Se acaba ahí, y detiene también la comprobación en curso. Lo hecho queda en sus ramas. Las terminales de los agentes no se cierran solas |
| `mejor déjalo en main` · `compila en este PC` | Cambia lo que todavía no ocurrió |
| `dile al de los pagos que use la API nueva` | Se lo pasa a ese agente |
| `súmale un agente para el tema oscuro` | Lo agrega al mismo encargo |
| `sigue sin el de los pagos` | Deja fuera esa parte |

Con varios abiertos, nombra el encargo por su título. Si no queda claro cuál es, Aether pregunta.

## Lo que arregla sin preguntarte

Cada problema tiene **tres intentos**. Si no sale, ese encargo queda en espera y explica qué probó y qué necesita de ti. Los demás siguen.

| Problema | Qué hace |
|---|---|
| Un agente se cae o deja de responder | Lo reabre con su conversación, o lanza otro con el trabajo que ya estaba hecho |
| Se acaba la cuota | Sigue con otra cuenta u otro programa que ya tengas configurado |
| Dos ramas chocan | Un agente resuelve el choque y se comprueba otra vez |
| Cambias el destino o llegan commits mientras se comprueba | Si el resultado no incluye la punta del destino, Aether vuelve a juntar las ramas y a comprobar. No reemplaza esos commits, aunque la rama no esté abierta. |
| Se agota el tiempo de una comprobación | Aether informa del límite que alcanzó. No da la prueba por aprobada ni manda a reparar el código por ese motivo. |
| Falla una prueba o la compilación | Un agente la corrige y se comprueba otra vez |
| La máquina de la nube está apagada o el envío falla | La prende y reintenta. Puede generar costo en Google Cloud |

Además de las pruebas, otro modelo compara lo que entregó cada agente con lo que se le pidió. Si falta algo, el agente lo completa antes de integrar.

## Cuándo te pregunta

Solo cuando hace falta una decisión tuya. Contesta con el número de la opción o con tus palabras.

- Falta la rama de destino o el lugar donde comprobar.
- Un agente te hizo una pregunta.
- El proyecto no tiene comprobaciones, y habría que integrar sin ellas.
- La rama de destino no tiene commits de los que parte este trabajo, e integrarlo los llevaría también.
- Cerraste la terminal de un agente o cancelaste una comprobación. No la reabre por su cuenta.
- Se agotaron los tres intentos.

Si solo tú puedes resolverlo y no es una pregunta (guardar cambios sin confirmar en la rama de destino, iniciar sesión en Google), lo dice una vez y sigue solo cuando esté hecho.

## Si cierras Aether o se apaga el PC

- **Al cerrar la ventana** un proceso aparte, sin ventana, sigue con los encargos. Se cierra solo cuando no queda ninguno.
- **Al reiniciar** retoma donde iba en cuanto inicias sesión. Para eso deja un acceso directo «Aether encargos» en tu carpeta de Inicio, solo mientras haya un encargo abierto. En Linux necesita una sesión de escritorio. En macOS no hay arranque automático: sigue cuando abres Aether.
- **Los avisos no salen de Aether.** Si estaba cerrado, los lees al abrirlo. Lo que pediste para después del encargo también se hace entonces, porque necesita el chat.

Cada paso se guarda antes de darlo. Por eso un corte a mitad de camino no repite una integración ni lanza dos veces al mismo agente.

## Comprobar en la nube

Dos entregas del mismo proyecto pueden avanzar en paralelo si no comparten ramas de origen ni de destino. La máquina puede poner las compilaciones en cola. Consultar el estado no interrumpe a quien ya sigue una entrega. Si pides detener una y hay varias abiertas, Aether te muestra sus identificadores y te pregunta cuál. Elegirla no sustituye la confirmación de parada.

Hace falta una [máquina preparada](compute/ask.md) y que el proyecto traiga `scripts/verify.mjs`. Con «compila en la nube» Aether puede prender la máquina y actualizar en ella sus propias herramientas; cuenta cada cosa que hizo. Nunca crea accesos de Google por su cuenta.

- Una máquina de Google a la que le queda poco antes de apagarse no se reinicia, porque otro podría estar usándola. El encargo espera a que se apague y la prende de nuevo.
- Si falta tu revisión del gasto (`/gasto manual`), lo dice y espera.
- Un fallo de la nube nunca trae la compilación a este PC.

En los proyectos [solo Git](cloud-local-policy.md) nada se ejecuta en este PC: las ramas se juntan con Git y la comprobación va a la nube.

## Límites

| Límite | Valor |
|---|---|
| Agentes por encargo | 12 |
| Intentos por problema | 3 |
| Proyectos por encargo | 1 |
| Compilar en la nube | Solo proyectos con `scripts/verify.mjs` |
| Agentes lanzados por el encargo | Siempre en este PC; en la nube va la comprobación |

## Para quien cambia el código

| Pieza | Dónde |
|---|---|
| Qué es un encargo y sus reglas | `src-tauri/src/aether/orders/model.rs` |
| Qué hacer en cada vuelta, sin efectos propios | `orders/driver.rs` |
| Lo que un mensaje permite | `orders/words.rs` |
| El chat: empezar, responder, pausar | `orders/start.rs`, `orders/chat.rs` |
| Agentes, Git, comprobaciones y nube | `orders/crew.rs`, `orders/trees.rs`, `orders/checks.rs`, `compute/auto/delivery/for_order.rs` |
| El proceso aparte y el arranque con el PC | `orders/worker.rs`, `orders/carry.rs`, `orders/logon.rs` |
| Lo guardado | `src-tauri/src/persistence/orders.rs` |

El modelo solo reparte el trabajo entre agentes y dice a qué encargo se refieren unas palabras. Dónde termina, dónde se comprueba y si se compila lo lee el programa de lo que escribiste (`Grant`), nunca de un argumento del modelo.
