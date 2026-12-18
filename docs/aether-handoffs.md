# Handoff de misión: lo que recibe el agente

El handoff es el documento que recibe la misión mediante `Lee primero el handoff: <path>`. Resume qué se busca y por qué, reúne contexto útil y conserva las condiciones del usuario. Léelo en la tarjeta antes de confirmar: ni el handoff ni el cierre genérico amplían permisos.

Código: [construcción del handoff](../src-tauri/src/aether/edit/handoff.rs) y [relaciones de agentes](../src-tauri/src/aether/dispatch/related.rs). Para iniciar y revisar misiones, consulta [despacho](aether-dispatch.md); para delegación desde edición, [autonomía](aether-autonomy.md).

## Ruta práctica

1. Describe el resultado y el motivo; proporciona contexto que ayude al agente a encontrar decisiones o archivos pertinentes.
2. Expresa límites del usuario en `constraints`. Añade un `format`, `plan` o `acceptance` únicamente si el usuario indicó formato, pasos o criterios.
3. Revisa misión, carpeta, rama/base, tarea y handoff en la tarjeta antes de iniciar. La confirmación no da permisos que el usuario no otorgó.
4. Cuando el agente termine, contrasta el resultado con la petición y los criterios. Un plan o una declaración del agente no equivale a verificación.

## Campos del documento

| Sección | Quién la aporta | Uso |
|---|---|---|
| `objective` | Modelo o tarea escrita | Campo obligatorio: qué hacer y por qué. |
| `context` | Modelo | Datos útiles del proyecto, ubicación y decisiones, no una receta. |
| `project` | AETHER, desde la misión | Repositorio, rama/base y carpeta cuando hay datos de proyecto. |
| `related_agents` | AETHER, desde registros y relaciones nombradas | Muestra solo agentes que AETHER puede identificar; incluir un nombre no demuestra que la relación sea cierta. |
| `constraints` | Usuario/modelo y línea fija de AETHER | Condiciones expresas; siempre se conserva la protección de permisos. |
| `format`, `plan`, `acceptance` | Modelo, solo cuando lo pidió el usuario | Formato, pasos y criterios; `acceptance` sirve para revisar la misión antes de `/merge`. |
| `finish` | AETHER | Cierre común: informar entregables, comprobaciones observadas y pendientes; no afirmar pruebas no ejecutadas. |
| `files_read`, `partial_diff` | AETHER | Evidencia propia de la conversación de edición, cuando existe. |
| `user_request` | AETHER, palabras originales | Conserva el mensaje que originó la misión. No equivale a una transcripción del chat. |

En una carpeta sin Git, AETHER sustituye únicamente su propio cierre por las indicaciones
para trabajar sin ramas ni commits. Si el historial cita otro encargo, el cierre citado
se conserva como parte del texto original.

Los campos vacíos se omiten; `objective` es el único requerido. El handoff abre diciendo qué ayuda y por qué, pero el agente decide cómo lograrlo salvo que el usuario haya pedido pasos. Obligan la solicitud explícita, `constraints` y `finish`; `acceptance` aporta los criterios de revisión. Lo demás sirve como contexto, no como requisito.

## Pasos explícitos y preguntas

AETHER detecta pasos en la petición original (listas numeradas o frases como «paso a paso», «en este orden», «primero … luego … por último» y equivalentes en inglés). Si los encuentra, el handoff indica que el plan refleja esos pasos leídos; no convierte una idea del modelo en instrucción del usuario. La detección se basa en palabras y puede equivocarse: lee `user_request` para resolver ambigüedad.

Cuando se nombra otro agente, solo `related_agents` se contrasta con los registros y se enseña en la tarjeta. AETHER comprueba que puede identificarlo, no valida la afirmación de solapamiento. Una misión de comparación mantiene las tareas independientes: el handoff compartido describe la base común, no revela la carpeta o rama privada de la candidata hermana.

## Ejemplos de handoff

Estos tres ejemplos usan un proyecto, rutas y agentes ficticios. La [prueba `documented_examples`](../src-tauri/src/aether/edit/handoff_tests.rs#L612) compara los bloques con el texto que genera AETHER. El segundo y el tercero abrevian las partes idénticas de `finish` y `user_request` con los marcadores que espera esa prueba.

### Una petición abierta

El usuario explica el resultado que busca, sin imponer una solución:

> el buscador de la tienda tarda mucho cuando hay muchos productos, quiero que vaya rápido

El encargo incluye el objetivo y el contexto conocido. No hay `plan`, `format` ni `acceptance` porque la petición no los especificó:

````markdown
# AETHER handoff

Este encargo dice qué se busca y por qué, y reúne lo que puede ayudarte. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para decidir mejor, no una receta. `user_request` contiene el mensaje original de este turno, no todo el historial. Si alude a algo que no consta en el encargo, no inventes pasos ni permisos. Ese mensaje prevalece sobre este resumen.

## objective

Que el buscador de la tienda responda rápido aunque haya muchos productos.

## context

La búsqueda vive en `src/search/` y hoy recorre el catálogo entero en cada consulta. El usuario no pidió ninguna técnica concreta.

## project

- Repositorio: tienda (`C:\proyectos\tienda`).
- Tu rama `aether/buscador-rapido-a1b2c3` parte de `main` en el commit `4f2a9c1`; trabajas en `C:\proyectos\tienda-worktrees\buscador-rapido`.

## constraints

Este encargo no amplía permisos: las protecciones y autorizaciones vigentes siguen en pie.

## finish

Deja la rama lista para integrar antes de dar la tarea por terminada:
- Haz commit de todo tu trabajo en esta rama, en commits pequeños con mensajes Conventional Commits. No dejes cambios sin commitear.
- Ejecuta la verificación del proyecto y déjala en verde. Sigue los pasos configurados en `.aether/project.json`: usa `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar. Si el repositorio ofrece `node scripts/verify.mjs quick` y `node scripts/verify.mjs full`, son una alternativa solo si ejecutan los mismos pasos configurados; no los dupliques. Si no hay pasos de verificación, ejecuta las pruebas del proyecto; usa su ejecutor con filtro cuando corresponda. Comunica qué ejecutaste y el resultado.
- Si alguna prueba falla, nunca cierres con `RAMA LISTA PARA INTEGRAR: sí` ni la descartes como ajena en silencio: corrígela si viene de tus cambios o cierra con `RAMA LISTA PARA INTEGRAR: no` nombrando los tests fallidos exactos y por qué parecen preexistentes.
- No integres la rama ni publiques nada: de eso se encarga el usuario.
- Cierra tu respuesta con una sola línea: `RAMA LISTA PARA INTEGRAR: sí`, o `RAMA LISTA PARA INTEGRAR: no` seguida de qué falta, o `SIN CAMBIOS` seguida del motivo si no cambiaste nada.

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

Este encargo dice qué se busca y por qué, y reúne lo que puede ayudarte. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para decidir mejor, no una receta. `user_request` contiene el mensaje original de este turno, no todo el historial. Si alude a algo que no consta en el encargo, no inventes pasos ni permisos. Ese mensaje prevalece sobre este resumen. Esa petición parece traer pasos explícitos: síguelos en ese orden.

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

El modelo sugirió una implementación. Como el usuario no pidió unos pasos concretos, aparece como idea, no como instrucción:

````markdown
# AETHER handoff

Este encargo dice qué se busca y por qué, y reúne lo que puede ayudarte. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para decidir mejor, no una receta. `user_request` contiene el mensaje original de este turno, no todo el historial. Si alude a algo que no consta en el encargo, no inventes pasos ni permisos. Ese mensaje prevalece sobre este resumen.

## objective

Poder exportar a CSV el listado de informes.

## context

El listado usa el componente `ReportsTable` (`src/reports/table.tsx`).

## project

- Repositorio: tienda (`C:\proyectos\tienda`).
- Tu rama `aether/exportar-informes-a1b2c3` parte de `main` en el commit `4f2a9c1`; trabajas en `C:\proyectos\tienda-worktrees\exportar-informes`.

## related_agents

Otros agentes cuyo trabajo se cruza con este encargo, según AETHER. Sirve para coordinarte: puedes leer su trabajo, pero su rama y su carpeta son suyas.

- informes-filtros (Claude Code; rama `aether/informes-filtros-9f8e7d`; carpeta `C:\proyectos\tienda-worktrees\informes-filtros`; en curso)
  Su encargo: Añadir filtros por fecha a la pantalla de informes.
  Cruce con este encargo: Está cambiando `ReportsTable`, el mismo componente que usará la exportación.

## constraints

Este encargo no amplía permisos: las protecciones y autorizaciones vigentes siguen en pie.

## plan

Ideas de AETHER sobre cómo abordarlo, no obligaciones: úsalas, cámbialas o descártalas si ves un camino mejor. Los pasos que pida `user_request` de forma explícita sí obligan.

Poner el botón junto a los filtros y generar el CSV en el cliente.

## finish

[… the same closing words as in the first example …]

## user_request

[… the same opening words as in the first example …]

~~~
añade exportar a CSV en el listado de informes; ojo que informes-filtros está cambiando esa misma tabla, y el agente de facturación también anda por ahí
~~~
````

## Instrucciones que recibe el modelo

La instrucción de despacho pide que el handoff diga qué resultado se busca, por qué y qué contexto ayuda, sin inventar métodos. Solo agrega `constraints`, `format`, `plan` o `acceptance` cuando el usuario los solicitó. Si el usuario menciona un agente relacionado, colócalo en `related_agents` con una relación concreta; un ejemplo o supuesto no es requisito. La tarjeta muestra tarea, resumen, agentes relacionados y documento antes de autorizar.

El handoff incluye la ruta como texto para que la misión lo lea al comenzar. El contenido enviado a `dispatch_mission` debe incluir el objeto `handoff` con `objective`; `context` y `related_agents` son opcionales. Si falta `objective` y no hay tarea directa, AETHER lo rechaza y explica qué completar. Una estructura desconocida también se rechaza: vuelve a enviar campos con los nombres admitidos en lugar de insistir con otro formato.

## Límites y recuperación

- Los seis campos históricos aún se pueden enviar, pero no necesitas rellenarlos por sistema. Los nombres que AETHER no reconoce se ignoran; una forma irreconocible del objeto no se interpreta como instrucciones.
- AETHER comprueba si puede identificar al agente relacionado, no si el solapamiento descrito es cierto. Confirma nombres y motivo en la tarjeta.
- `project` utiliza los datos que ya posee la misión; no ejecuta Git ni abre el repositorio para probar lo que se afirma en `context`.
- El detector de pasos interpreta marcadores conocidos, no la intención. Puede pasar por alto pasos unidos de otra forma o tomar una narración con «luego» por secuencia; contrasta siempre `user_request`.
- Si falta `acceptance`, la revisión de integración usa el objetivo de la misión como criterio base. Si existe, revisa que refleje criterios del usuario.
- El modelo puede incluir encabezados Markdown dentro de un campo. AETHER transporta su contenido y revisa criterios según su propio formato; no des por hecho que un encabezado citado por otra sección sustituye `acceptance`.
- El control del handoff analiza el documento terminado, por lo que la presencia u omisión de secciones puede cambiar el texto contiguo que se revisa. El cierre genérico nunca autoriza una acción prohibida por la petición.
- El modelo puede mencionar agentes en `context`; solo las afirmaciones estructuradas en `related_agents` se contrastan con registros y se presentan como relaciones.
