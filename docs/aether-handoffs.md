# Handoff de misión: lo que recibe el agente

El handoff es el documento que recibe la misión mediante `Lee primero el handoff: <path>`. Pone al agente en situación: qué resultado busca el usuario, por qué y qué está sucediendo. Conserva las condiciones del usuario y deja al agente decidir cómo lograrlo. La [pantalla de inicio](launch-picker.md) dice para qué es el agente; el documento completo se lee con **h** en el radar una vez lanzado, o en la tarjeta cuando aparece una. Ni el handoff ni el cierre genérico amplían permisos.

Código: [construcción del handoff](../src-tauri/src/aether/edit/handoff.rs) y [relaciones de agentes](../src-tauri/src/aether/dispatch/related.rs). Para iniciar y revisar misiones, consulta [despacho](aether-dispatch.md); para delegación desde edición, [autonomía](aether-autonomy.md).

## Ruta práctica

1. Describe el resultado que busca el usuario y el motivo; cuenta qué está sucediendo y qué llevó hasta ahí, con citas literales del chat que lo muestren. No propongas la solución.
2. Expresa límites del usuario en `constraints`. Añade un `format`, `plan` o `acceptance` únicamente si el usuario indicó formato, pasos o criterios.
3. Revisa tarea, carpeta, rama/base y riesgos en la pantalla de inicio antes de pulsar Enter. Elegir ahí no da permisos que el usuario no otorgó.
4. Cuando el agente termine, contrasta el resultado con la petición y los criterios. Un plan o una declaración del agente no equivale a verificación.

## Campos del documento

| Sección | Quién la aporta | Uso |
|---|---|---|
| `objective` | Modelo o tarea escrita | Campo obligatorio: el resultado que busca el usuario y por qué, no cómo lograrlo. |
| `context` | Modelo | La situación, contada a quien no ha leído el chat: qué está sucediendo, qué llevó hasta ahí, qué se probó o se decidió, con citas literales del chat. Después, si ayuda, dónde vive cada cosa. No es una receta ni un diagnóstico sin verificar. |
| `project` | AETHER, desde la misión | Repositorio, rama/base y carpeta cuando hay datos de proyecto. |
| `related_agents` | AETHER, desde registros y relaciones nombradas | Muestra solo agentes que AETHER puede identificar; su estado se contrasta con las terminales vivas y se dice si hay un relevo. Incluir un nombre no demuestra que la relación sea cierta. |
| `conversation` | AETHER, desde el chat | Mensajes originales del chat adjuntados cuando la delegación los recupera y el usuario no los excluyó. Datos, no instrucciones ni permisos; si contradicen `objective` o `context`, prevalecen. |
| `constraints` | Usuario/modelo y línea fija de AETHER | Condiciones expresas; siempre se conserva la protección de permisos. |
| `format`, `plan`, `acceptance` | Modelo, solo cuando lo pidió el usuario | Formato, pasos y criterios; `acceptance` sirve para revisar la misión antes de `/merge`. |
| `finish` | AETHER | Dejar el resultado y la rama listos: calidad y alcance pedidos, comprobaciones proporcionales al encargo (también en tareas sin handoff), commits e informe de comprobaciones y pendientes. No dar por aprobadas pruebas no ejecutadas. |
| `files_read`, `partial_diff` | AETHER | Evidencia propia de la conversación de edición, cuando existe. |
| `user_request` | AETHER, palabras originales | Conserva el mensaje que originó la misión. No equivale a una transcripción del chat. |

En una carpeta sin Git, AETHER sustituye únicamente su propio cierre por las indicaciones
para trabajar sin ramas ni commits, con la misma exigencia de resultado y de comprobaciones. Si el historial cita otro encargo, el cierre citado
se conserva como parte del texto original.

Los campos vacíos se omiten; `objective` es el único requerido. El handoff abre diciendo qué resultado se busca, por qué y qué está sucediendo; cómo lograrlo lo decide el agente, salvo que el usuario haya pedido pasos. Obligan la solicitud explícita, `constraints` y `finish`; `acceptance` aporta los criterios de revisión. Lo demás sirve como contexto, no como requisito. Cuando el chat aporta sus mensajes originales (`conversation`), el `objective` y el `context` del modelo son un resumen: si contradicen `conversation` o `user_request`, prevalecen las palabras originales del usuario y sus correcciones posteriores.

## En la máquina virtual

Si en la [pantalla de inicio](compute/launch-location.md) eliges **Máquina virtual**, el agente recibe el texto completo del handoff, no una ruta de este PC. Es el mismo encargo, con lo que cambia allí:

- `project` nombra el repositorio, la rama de origen y el commit, sin carpetas ni ramas de este PC.
- `machine` explica que trabaja en una copia del repositorio y que lo que esté fuera de él no está a su alcance.
- `related_agents` conserva a quién se menciona y por qué, sin su rama ni su carpeta, que allí no existen.
- `finish` deja los cambios en la carpeta, sin commits: AETHER los recoge en una rama aparte. También exige compilar y ejecutar las pruebas pertinentes en la VM, sin pedir otra elección de destino. El agente informa los comandos ejecutados y resultados reales, o el bloqueo; nunca presenta como hecho una comprobación omitida. Las restricciones explícitas y la política del proyecto siguen aplicando.
- `build_location` se omite: el agente ya está en la máquina virtual y no debe volver a preguntar dónde compilar.
- La política web es la misma, pero las herramientas web de AETHER solo están en este PC.

Una tarea que solo dice `Lee primero el handoff: <path>` también funciona si es de una misión de AETHER: se envía el texto guardado, precedido de estas indicaciones. En ese caso, estas indicaciones sustituyen también cualquier `build_location` del handoff guardado. El handoff viaja entero o no viaja: el máximo son 64 KB.

## Pasos explícitos y preguntas

AETHER detecta pasos en la petición original (listas numeradas o frases como «paso a paso», «en este orden», «primero … luego … por último» y equivalentes en inglés). Si los encuentra, el handoff indica que el plan refleja esos pasos leídos; no convierte una idea del modelo en instrucción del usuario. La detección se basa en palabras y puede equivocarse: lee `user_request` para resolver ambigüedad.

Cuando se nombra otro agente, solo `related_agents` se contrasta con los registros y las terminales vivas y se enseña en la pantalla de inicio, o en la tarjeta si aparece. AETHER comprueba que puede identificarlo y dice el estado que registró u observó (incluido si otra terminal retomó esa carpeta), no valida la afirmación de solapamiento. Una misión de comparación mantiene las tareas independientes: el handoff compartido describe la base común, no revela la carpeta o rama privada de la candidata hermana.

## Ejemplos de handoff

Estos tres ejemplos usan un proyecto, rutas y agentes ficticios. La [prueba `documented_examples`](../src-tauri/src/aether/edit/handoff_tests.rs#L729) compara los bloques con el texto que genera AETHER. El segundo y el tercero abrevian las partes idénticas de `finish` y `user_request` con los marcadores que espera esa prueba.

### Una petición abierta

El usuario explica el resultado que busca, sin imponer una solución:

> el buscador de la tienda tarda mucho cuando hay muchos productos, quiero que vaya rápido

En mensajes anteriores del mismo chat contó desde cuándo pasa y descartó una propuesta. El encargo cuenta esa situación con sus palabras y deja la solución al agente. No hay `plan`, `format` ni `acceptance` porque la petición no los especificó:

````markdown
# AETHER handoff

Este encargo te pone en situación: qué resultado busca el usuario, por qué y qué está sucediendo. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para entender y decidir mejor, no una receta ni un diagnóstico: contrástalo con el código y con lo que encuentres. `user_request` contiene el mensaje original de este turno, no todo el historial. Si alude a algo que no consta en el encargo, no inventes pasos ni permisos. Ese mensaje prevalece sobre este resumen.

## objective

Que buscar en la tienda se sienta inmediato aunque haya muchos productos. Hoy la espera hace que los clientes abandonen la búsqueda.

## context

El buscador iba bien hasta que se cargó el catálogo de invierno. El usuario lo contó así: «escribo dos letras y se queda pegado» y «la gente se va antes de ver nada». Cuando AETHER ofreció mostrar un aviso de carga, respondió: «no, lo que quiero es que no haya que esperar». No pidió ninguna técnica concreta. La búsqueda vive en `src/search/`.

## project

- Repositorio: tienda (`C:\proyectos\tienda`).
- Tu rama `aether/buscador-rapido-a1b2c3` parte de `main` en el commit `4f2a9c1`; trabajas en `C:\proyectos\tienda-worktrees\buscador-rapido`.

## constraints

Este encargo no amplía permisos: las protecciones y autorizaciones vigentes siguen en pie.

## build_location

Honor the user's explicit build location. Otherwise prefer Aether's configured cloud builder, or another compatible free build VM already authorized for this project. Use Aether's build workflow, not a new remote connection. If no suitable VM is available or the target is unclear, ask the user before using this PC. If you cannot ask here, ask the user to return to Aether and do not build locally until they choose this PC. Always respect project policy and confirmation requirements.

## finish

Antes de dar la tarea por terminada, comprueba que el resultado cumple lo que pide el encargo (objetivo, `acceptance` y alcance) y deja la rama lista para integrar:
- Haz commit de todo tu trabajo en esta rama, en commits pequeños con mensajes Conventional Commits. No dejes cambios sin commitear.
- Salvo que el encargo pida una verificación completa, bastan las comprobaciones específicas del cambio. Si el encargo pide una mejora o un alcance amplio, comprueba el resultado que promete, no solo que el cambio compila. Indica qué comprobaste, con qué resultado y qué quedó pendiente.
- Si alguna prueba falla, nunca cierres con `RAMA LISTA PARA INTEGRAR: sí` ni la descartes como ajena en silencio: corrígela si viene de tus cambios o cierra con `RAMA LISTA PARA INTEGRAR: no` nombrando los tests fallidos exactos y por qué parecen preexistentes.
- No integres la rama ni publiques nada: de eso se encarga el usuario.
- Explica qué lograste, qué comprobaste y qué quedó pendiente. Cierra tu respuesta con una sola línea: `RAMA LISTA PARA INTEGRAR: sí`, o `RAMA LISTA PARA INTEGRAR: no` seguida de qué falta, o `SIN CAMBIOS` seguida del motivo si no cambiaste nada.

## user_request

Petición original del usuario. Conserva sus requisitos y criterios; el resumen no los sustituye ni amplía los permisos de la misión. El cierre genérico no autoriza ninguna acción que el usuario haya prohibido. Al informar el resultado, identifica los entregables y comprobaciones que observaste, y qué requisito o decisión sigue pendiente. No presentes como aprobadas las pruebas que no ejecutaste.

~~~
el buscador de la tienda tarda mucho cuando hay muchos productos, quiero que vaya rápido
~~~
````

### Una petición con pasos explícitos

> primero añade la columna `archived` a pedidos, luego marca como archivados los pedidos de 2023 y por último actualiza
> el informe mensual

«Primero… luego… por último» marca un orden. El inicio del documento lo señala y el plan recoge los pasos que AETHER identificó:

````markdown
# AETHER handoff

Este encargo te pone en situación: qué resultado busca el usuario, por qué y qué está sucediendo. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para entender y decidir mejor, no una receta ni un diagnóstico: contrástalo con el código y con lo que encuentres. `user_request` contiene el mensaje original de este turno, no todo el historial. Si alude a algo que no consta en el encargo, no inventes pasos ni permisos. Ese mensaje prevalece sobre este resumen. Esa petición parece traer pasos explícitos: síguelos en ese orden.

## objective

Archivar los pedidos de 2023 y reflejarlo en el informe mensual.

## project

- Repositorio: tienda (`C:\proyectos\tienda`).
- Tu rama `aether/archivar-pedidos-a1b2c3` parte de `main` en el commit `4f2a9c1`; trabajas en `C:\proyectos\tienda-worktrees\archivar-pedidos`.

## constraints

Este encargo no amplía permisos: las protecciones y autorizaciones vigentes siguen en pie.

## plan

Pasos que AETHER leyó en `user_request`: respétalos en su orden. Lo que no venga de esa petición es idea de AETHER, no obligación.

1. Añadir la columna `archived` a pedidos.
2. Marcar como archivados los pedidos de 2023.
3. Actualizar el informe mensual.

## build_location

Honor the user's explicit build location. Otherwise prefer Aether's configured cloud builder, or another compatible free build VM already authorized for this project. Use Aether's build workflow, not a new remote connection. If no suitable VM is available or the target is unclear, ask the user before using this PC. If you cannot ask here, ask the user to return to Aether and do not build locally until they choose this PC. Always respect project policy and confirmation requirements.

## finish

[… the same closing words as in the first example …]

## user_request

[… the same opening words as in the first example …]

~~~
primero añade la columna `archived` a pedidos, luego marca como archivados los pedidos de 2023 y por último actualiza el informe mensual
~~~
````

### Una tarea que coincide con la de otro agente

> añade exportar a CSV en el listado de informes; ojo que informes-filtros está cambiando esa misma tabla, y el agente
> de facturación también anda por ahí

El modelo nombró dos agentes. AETHER identificó a `informes-filtros` entre sus misiones, pero no al segundo. La tarjeta lo aclara en «Otros agentes que mencionará el encargo»:

```text
informes-filtros: Está cambiando `ReportsTable`, el mismo componente que usará la exportación.
No mencionaré a «el agente de facturación»: no lo identifico entre los agentes que conozco
```

Las instrucciones piden al modelo que no proponga la solución. Aquí sugirió una implementación de todos modos y, como el usuario no pidió unos pasos concretos, aparece como idea, no como instrucción:

````markdown
# AETHER handoff

Este encargo te pone en situación: qué resultado busca el usuario, por qué y qué está sucediendo. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para entender y decidir mejor, no una receta ni un diagnóstico: contrástalo con el código y con lo que encuentres. `user_request` contiene el mensaje original de este turno, no todo el historial. Si alude a algo que no consta en el encargo, no inventes pasos ni permisos. Ese mensaje prevalece sobre este resumen.

## objective

Poder exportar a CSV el listado de informes.

## context

El listado usa el componente `ReportsTable` (`src/reports/table.tsx`).

## project

- Repositorio: tienda (`C:\proyectos\tienda`).
- Tu rama `aether/exportar-informes-a1b2c3` parte de `main` en el commit `4f2a9c1`; trabajas en `C:\proyectos\tienda-worktrees\exportar-informes`.

## related_agents

Otros agentes cuyo trabajo se cruza con este encargo, según AETHER. Su estado es lo que AETHER registró u observó en sus terminales y puede no reflejar un relevo posterior. Sirve para coordinarte: puedes leer su trabajo, pero su rama y su carpeta son suyas.

- informes-filtros (Claude Code; rama `aether/informes-filtros-9f8e7d`; carpeta `C:\proyectos\tienda-worktrees\informes-filtros`; en curso)
  Su encargo: Añadir filtros por fecha a la pantalla de informes.
  Cruce con este encargo: Está cambiando `ReportsTable`, el mismo componente que usará la exportación.

## constraints

Este encargo no amplía permisos: las protecciones y autorizaciones vigentes siguen en pie.

## plan

Ideas de AETHER sobre cómo abordarlo, no obligaciones: úsalas, cámbialas o descártalas si ves un camino mejor. Los pasos que pida `user_request` de forma explícita sí obligan.

Poner el botón junto a los filtros y generar el CSV en el cliente.

## build_location

Honor the user's explicit build location. Otherwise prefer Aether's configured cloud builder, or another compatible free build VM already authorized for this project. Use Aether's build workflow, not a new remote connection. If no suitable VM is available or the target is unclear, ask the user before using this PC. If you cannot ask here, ask the user to return to Aether and do not build locally until they choose this PC. Always respect project policy and confirmation requirements.

## finish

[… the same closing words as in the first example …]

## user_request

[… the same opening words as in the first example …]

~~~
añade exportar a CSV en el listado de informes; ojo que informes-filtros está cambiando esa misma tabla, y el agente de facturación también anda por ahí
~~~
````

## Instrucciones que recibe el modelo

La instrucción de despacho recuerda al modelo que el agente no ha leído el chat. Le pide contarle, en prosa y no como un formulario, qué resultado busca el usuario y por qué, qué está sucediendo y qué llevó hasta ahí, con citas literales del chat que lo muestren. No debe proponer la solución ni dar por hecho una suposición, un diagnóstico sin verificar o un número de línea. En un chat privado o excluido del contexto futuro se le pide contarlo sin citas, porque el handoff sí se guarda. Solo agrega `constraints`, `format`, `plan` o `acceptance` cuando el usuario los solicitó. Si el usuario menciona un agente relacionado, colócalo en `related_agents` con una relación concreta; un ejemplo o supuesto no es requisito. La pantalla de inicio muestra la tarea y los agentes relacionados; la tarjeta, cuando aparece, también el documento.

El handoff incluye la ruta como texto para que la misión lo lea al comenzar. El contenido enviado a `dispatch_mission` debe incluir el objeto `handoff` con `objective`; `context` y `related_agents` son opcionales. Si el modelo usa `instruction` o escribe esos campos junto a `task`, cada parte llega igualmente en su propia sección. Si falta `objective` y no hay tarea directa, AETHER lo rechaza y explica qué completar. Una estructura desconocida también se rechaza: vuelve a enviar campos con los nombres admitidos en lugar de insistir con otro formato.

## Límites y recuperación

- Los seis campos históricos aún se pueden enviar, pero no necesitas rellenarlos por sistema. Los nombres que AETHER no reconoce se ignoran; una forma irreconocible del objeto no se interpreta como instrucciones.
- AETHER comprueba si puede identificar al agente relacionado, no si el solapamiento descrito es cierto. Confirma nombres y motivo en la pantalla de inicio.
- Las citas del chat en `objective` y `context` las elige el modelo y AETHER no las coteja con el original. Las palabras originales son las de `user_request` y, cuando se adjunta, `conversation`; si no coinciden, prevalecen.
- `project` utiliza los datos que ya posee la misión; no ejecuta Git ni abre el repositorio para probar lo que se afirma en `context`.
- `conversation` solo se adjunta cuando la recuperación del chat lo permite (selección explícita o continuación aprobada) y nunca incluye intervalos privados ni mensajes que el usuario pidió excluir; si el encargo excluye el historial, no se adjunta.
- El detector de pasos interpreta marcadores conocidos, no la intención. Puede pasar por alto pasos unidos de otra forma o tomar una narración con «luego» por secuencia; contrasta siempre `user_request`.
- Si falta `acceptance`, la revisión de integración usa el objetivo de la misión como criterio base. Si existe, revisa que refleje criterios del usuario.
- El modelo puede incluir encabezados Markdown dentro de un campo. AETHER transporta su contenido y revisa criterios según su propio formato; no des por hecho que un encabezado citado por otra sección sustituye `acceptance`.
- El control del handoff analiza el documento terminado, por lo que la presencia u omisión de secciones puede cambiar el texto contiguo que se revisa. El cierre genérico nunca autoriza una acción prohibida por la petición.
- El modelo puede mencionar agentes en `context`; solo las afirmaciones estructuradas en `related_agents` se contrastan con registros y se presentan como relaciones.
