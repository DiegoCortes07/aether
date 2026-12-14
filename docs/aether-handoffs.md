# Mission handoffs: what AETHER hands to an agent

A mission's agent is typed one line, `Lee primero el handoff: <path>`. The file at that path is all it knows about the
request. This page says what the file holds, who writes each part, and which parts bind the agent.

Code: `src-tauri/src/aether/edit/handoff.rs` (the brief and the document) and
`src-tauri/src/aether/dispatch/related.rs` (what AETHER adds from its own records). How a mission is launched:
`docs/aether-dispatch.md`. The edit-autonomy side (`files_read`, `partial_diff`, the store): `docs/aether-autonomy.md`.

## The idea

A handoff says **what is wanted and why**, and gathers **what helps**. It does not say how: the agent decides that,
unless the user asked for steps.

Until December 2026 the model that writes the brief had to fill six fields on every delegation (`objective`,
`context`, `constraints`, `format`, `plan`, `acceptance`), and a call that left one out was refused. So it wrote plans,
formats and criteria nobody had asked for, and the agent read them as orders. A chat delegation with no brief did the
opposite: one line under `objective` and five empty headings.

## What the file holds

| Section | Who writes it | When it is there |
| --- | --- | --- |
| Opening paragraph | AETHER, fixed words | Always |
| `## objective` | The model. The only required field; the call's `task` when it sends none | Always |
| `## context` | The model: what helps (the project, where things live, decisions) | When it wrote one |
| `## project` | AETHER, from the mission's own plan: repository, base branch and commit, the mission's branch and folder | When it changes nothing for the launch gate (below) |
| `## related_agents` | AETHER's records, plus the relation the model stated | Only for agents the model named with a relation and AETHER can identify |
| `## constraints` | The model (the user's conditions), then one fixed line of AETHER | Always, but for AETHER's line where it would change the launch gate's verdict (below) |
| `## format` | The model, only what the user asked | When it wrote one |
| `## plan` | The model; AETHER opens it with one line saying whose plan it is, under the same condition | When it wrote one |
| `## acceptance` | The model, only the user's criteria; the reviewer before `/merge` reads it | When it wrote one |
| `## finish` | AETHER, fixed | Always |
| `## files_read`, `## partial_diff` | AETHER, the turn's evidence | When there is any |
| `## user_request` | The user's own words, unchanged | When the chat supplies them |

A section with nothing to say is left out: there are no empty headings. The order above is the order in the file.

Three flows write these files. A delegation from the chat, or from the edit autonomy, is the case above. A comparison
(`/compare`) writes the same file for its two candidates. Its `project` says only what they share, the repository and
where each one's branch starts from («- Tu rama parte de `main` en el commit `…`.»), never one candidate's branch or
folder, and it has no `related_agents`: the two proposals are meant to be independent, so neither is told of the
other. The agent that resolves merge conflicts gets a brief AETHER writes itself; its steps open with the «ideas» line
like any plan nobody asked for, and its `constraints` and `acceptance` are what bind.

## What binds the agent

The file says it itself, in its opening paragraph:

> Este encargo dice qué se busca y por qué, y reúne lo que puede ayudarte. Cómo lograrlo lo decides tú: explora,
> cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma
> explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el
> resultado. Lo demás es contexto para decidir mejor, no una receta.

So three things bind: what the user asked explicitly, `constraints` and `finish`. `acceptance` is how the result will be
reviewed. Everything else is information.

When the chat supplies the user's words, the paragraph adds «La petición original está íntegra en `user_request` y
prevalece sobre este resumen.»

`constraints` closes with «Este encargo no amplía permisos: las protecciones y autorizaciones vigentes siguen
en pie.» A handoff never widens what the mission may do.

## Open requests and requests with steps

The model is told to write a `plan` only when the user gave steps. AETHER also reads the user's own request
(`has_explicit_steps`) and looks for one of these:

- numbered steps: `1.` and `2.` (or `1)` and `2)`, or `1-` and `2-`), «paso 1» and «paso 2», "step 1" and "step 2".
  A numbered list of things, whose items open with an article («1. El menú no abre»), is not one;
- a phrase that announces them: «paso a paso», «pasos:», «pasos a seguir», «sigue los siguientes pasos», «estos
  pasos», «en este orden», «en ese orden», «en el siguiente orden», «sigue este orden», "step by step", "steps:",
  "following steps", "these steps", "in this order", "in that order", "in the following order", "follow this order";
- «primero», «en primer lugar», "first" or "firstly" standing by itself (not «el primero de los tests» nor "the first
  screen"), followed by «luego», «después», «a continuación», «por último», «finalmente», "then", "after that",
  "afterwards", "finally" or "lastly", or by «segundo», «tercero», "second" or "third" standing the same way;
- two of those followers, even without «primero».

| The request | The opening paragraph adds | A `plan`, if there is one, opens with |
| --- | --- | --- |
| reads as steps | «Esa petición parece traer pasos explícitos: síguelos en ese orden.» | «Pasos que AETHER leyó en `user_request`: respétalos en su orden. Lo que no venga de esa petición es idea de AETHER, no obligación.» |
| does not | nothing | «Ideas de AETHER sobre cómo abordarlo, no obligaciones: úsalas, cámbialas o descártalas si ves un camino mejor. Los pasos que pida `user_request` de forma explícita sí obligan.» |
| is not attached | nothing | «Ideas de AETHER sobre cómo abordarlo, no obligaciones: úsalas, cámbialas o descártalas si ves un camino mejor.» |

The detector is a heuristic, which is why the paragraph says «parece» and why both lines hold whichever way it errs:
steps it did not see in the request still bind, and a plan it took for the user's binds only where the request gives
it. It never removes anything: the request is in `user_request` either way and prevails over the summary.

## Other agents

The model may add `related_agents` to the brief: a list of
`{"agent": "<mission id, slug, terminal or session>", "relation": "<the concrete overlap with this task>"}`. A handoff
mentions five at most.

AETHER mentions an agent only when all of this holds:

1. The model named it and stated a relation. Sharing a project is not one, and the prompt says so.
2. AETHER identifies it in its own records: a mission of this run (by id, slug or terminal, not discarded), a saved
   mission whose folder still exists, a terminal, or an observed session.
3. The user approved the launch on a card that lists it under «Otros agentes que mencionará el encargo».

A claim that fails 1 or 2 is left out, never guessed, and the card says why: «No mencionaré a «…»: sin relación
declarada», «…: descartada» or «…: no lo identifico entre los agentes que conozco». A bare name with no relation is
such a claim. So is one past the fifth agent mentioned: «…: el encargo menciona hasta cinco agentes» (a claim that
is left out does not count towards the five). The launch is not refused for any of them, and the same agent named
twice is said once. Other agents named next to a bare `task`, with no `handoff`, go through the same card.

What the section shows for each agent comes from AETHER's records, not from the model: its program, branch, folder,
state and recorded objective. The state says what AETHER knows and no more: «en curso», «terminó y su rama sigue sin
integrar», «ya integrada», «su terminal ya cerró», or «de una ejecución anterior de AETHER» for a mission it only has
on record; of a session with no terminal it knows none. Only the relation is the model's sentence, cut at 600 bytes,
and the section says whose claim it is:
«Otros agentes cuyo trabajo se cruza con este encargo, según AETHER. Sirve para coordinarte: puedes leer su trabajo,
pero su rama y su carpeta son suyas.»

## The launch gate does not change

`policy::danger` still reads the whole document before the launch, exactly as before (`prepare_delegation` in
`autonomy_tools.rs`). What the model wrote and what the user asked are classified as always.

What AETHER adds next to the model's texts is kept only if the gate's verdict with it equals the verdict without it,
reasons included. That covers the line that closes `constraints`, the line that opens `plan`, the `project` section and
each agent's record (`Handoff::render`). Each is tried on top of the ones already kept, and one that changes the
verdict is left out:

- A repository folder or a branch whose name looks risky never asks for the safety phrase or blocks a launch by
  itself. That fact is left out, and the agent is then named in the model's own words.
- The gate reads the document as one line of text, and takes a static prohibition such as «No uses la contraseña del
  usuario en los scripts» for what it is only when «No» opens a sentence. Right under its heading a `plan` hides that
  opening, and after AETHER's line the same words would read as a prohibition: a launch that was refused, or asked
  for the safety phrase, would become an ordinary one. So the line is left out there and the plan stands alone under
  its heading, as it always did.
- The gate also reads some words by their neighbours: «tokens» is somebody's credential when a word such as
  «usuario» or «tu» stands within the three words before it, and with none there «tokens de entrada» is a count.
  AETHER's line at the end of `constraints` can push such a neighbour away from the next section's first words; where
  that changes the verdict, the line is left out too.

AETHER's fixed words avoid the words of the gate's lists, so they never turn a confirmation into a refusal, and the
words that end the opening paragraph, right before the objective, are chosen for the same neighbour reading.
`handoff_tests.rs` pins all of it.

## Examples

These are the files the code writes for the three briefs of `documented` in
`src-tauri/src/aether/edit/handoff_tests.rs`. Its test `documented_examples` compares this page with them, so it
fails when the page and the code drift apart. The project, the folders and the agents are invented.

### An open request

The user said what they want and nothing about how:

> el buscador de la tienda tarda mucho cuando hay muchos productos, quiero que vaya rápido

The model sent an objective and what it knew of the project. The file has no `plan`, no `format` and no `acceptance`,
because nobody asked for any:

````markdown
# AETHER handoff

Este encargo dice qué se busca y por qué, y reúne lo que puede ayudarte. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para decidir mejor, no una receta. La petición original está íntegra en `user_request` y prevalece sobre este resumen.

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

### A request with explicit steps

> primero añade la columna `archived` a pedidos, luego marca como archivados los pedidos de 2023 y por último actualiza
> el informe mensual

The request reads as steps («primero… luego… por último»), so the opening paragraph says so and the plan opens as
the steps AETHER read in it. From here on the two blocks that never change are marked instead of repeated:

````markdown
# AETHER handoff

Este encargo dice qué se busca y por qué, y reúne lo que puede ayudarte. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para decidir mejor, no una receta. La petición original está íntegra en `user_request` y prevalece sobre este resumen. Esa petición parece traer pasos explícitos: síguelos en ese orden.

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

### A request that crosses another agent’s work

> añade exportar a CSV en el listado de informes; ojo que informes-filtros está cambiando esa misma tabla, y el agente
> de facturación también anda por ahí

The model named two agents. AETHER found `informes-filtros` among its missions and could not identify the other one,
so the confirmation card showed, under «Otros agentes que mencionará el encargo»:

```text
informes-filtros: Está cambiando `ReportsTable`, el mismo componente que usará la exportación.
No mencionaré a «el agente de facturación»: no lo identifico entre los agentes que conozco
```

The model also suggested an approach. The user gave no steps, so it is carried as an idea:

````markdown
# AETHER handoff

Este encargo dice qué se busca y por qué, y reúne lo que puede ayudarte. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para decidir mejor, no una receta. La petición original está íntegra en `user_request` y prevalece sobre este resumen.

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

## What the model is told

In the chat prompt (`RULES` in `src-tauri/src/aether.rs`):

> dispatch_mission is for complex work (read simple requests directly). Its handoff says what is wanted, why and what
> helps (the project, where things live, decisions), never how. Add constraints, format, plan or acceptance only if
> the user explicitly asked. Name another agent only in related_agents, only if its work overlaps this task. A
> suggestion, example or assumption is never a requirement.

The tool's example shows only what every handoff can fill:
`"handoff":{"objective":"what and why","context":"what helps","related_agents":[{"agent":"id or slug","relation":"the overlap, not just the same project"}]}`.
The edit-autonomy prompt (`T3_CALL`) says the same for a delegation that starts from a refused edit.

`RULES` has a byte budget (`RULES_BYTES_BUDGET`); this guidance was paid for by tightening the lines around it.

## Limits

- A call that sends the six fields still works, and every text reaches the file. Two briefs are refused, each with
  the call to send: one with no objective and no task («al handoff le falta objective: …»), and a `handoff` that
  says something under none of its names, prose or an object with other names («no pude leer handoff, …»).
  Launching with the task alone would drop what the model wrote. Names AETHER does not read are still ignored when
  they come next to one it reads, as before.
- AETHER checks that a related agent exists, not that the relation is true. The card is where the user sees it.
- `## project` holds what the mission's plan already knows. It runs no Git command and reads no file: what the model
  learned about the project belongs in `context`.
- The step detector reads words, not intent. Two steps joined by one «luego» go unseen, and a story told with «luego…
  después…» looks like steps. The paragraph says «parece», the line that opens the plan defers to the request both
  ways, and the request itself is there to read.
- A `plan` under «Pasos que AETHER leyó en `user_request`» is still the model's wording of those steps. What is not in
  the request binds nobody, and the file says so.
- Without an `## acceptance` section, the reviewer before `/merge` is given the mission's recorded objective instead.
- What the model writes is carried as written, headings included: a `## …` line inside a field is not escaped, so a
  field can show a heading of its own. The gate reads every byte either way. The reviewer finds the criteria by
  AETHER's own layout (`recorded_criteria` in `mission_review.rs`): the request is the fenced block that closes the
  file, `## finish` is the last such line before it, and `acceptance` runs from its last heading up to there. A
  heading quoted by another field or by the request neither hides the criteria nor passes for them.
- The gate reads the file as one line of text, so which sections exist changes which words sit next to each other. A
  brief that leaves a section out can ask for the safety phrase where six filled sections did not («…en tu informe»
  right before «Tokens de entrada…»). AETHER's own lines are checked for this; what the model leaves out cannot be.
- The model can still name another agent in the prose of `context`. Only `related_agents` is checked against
  AETHER's records and shown on the card, which is why the prompt sends mentions there.
