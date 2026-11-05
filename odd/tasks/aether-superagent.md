# AETHER superagente: motor DeepSeek con respaldo AGY, contexto rápido y web
Plan: `docs/aether-superagent-plan.md`. Rama de trabajo: `feat/aether-engine` (apilada sobre #15). Entrega: stacked PRs to main. Runners: `cargo test` (src-tauri), `npm test`.
Base antes de empezar: cargo 599 passed; node 422 passed / 12 skipped / 0 fail.

## Specs
- S1 "Sí, hazlo como motor seleccionable con fallback a AGY, al igual que acepto que el contenido de mis proyectos vaya a deepseek, no quiero complicarnos la vida, si tomar las medidas de seguridad contra inyecciones y demas, pero porfavor, no necesitamos limitar todo." → E-01…E-12.
- S2 "que AETHER, a parte de tener acceso a todos los procesos que están ocurriendo en mi pc, pueda ser como un superagente, permitiendo acceder a informacion de mis proyectos de MANERA FACIL y rapida" → C-01…C-06.
- S3 "y si lo necesitara, tambien que vaya a internet, que vea datos de librerias, frameworks, actualizaciones de agentes de ia, DE TODO." → W-01…W-05.
- S4 "no limitarle la salida a internet pero si lo que puede hacer con ella, el ejecutar comandos que se vean sospechosos, o cosas asi" → G-01…G-06.
- Assumptions (not the user's words): `auto` engine = DeepSeek when a key exists, else AGY; the fallback is on by default; AETHER keeps no shell of its own (it only types into agent terminals); web access is on by default once the guards exist; the "Preguntar a AGY" cards keep AGY for now (only AETHER's own chat uses the selectable engine).

## Tasks
- T1 (S1) E-01…E-05 `DeepseekProvider` (request shape, no `tools`, response, errors) — inline — done (RED 16 failing; 16 pass; 7 mutations caught; NOT exercised against the live API)
- T2 (S1) E-06, E-07, E-12 engine setting, fallback orchestration, input limit — inline — done (cargo 645; mutations caught; the turn keeps the engine that worked and announces every hop)
- T3 (S1) E-08, E-09, E-10, E-11 indicator and selector UI, own spend, stable prefix, provider copy — inline — done (node 445 pass; cargo 646; mutations caught: hop notice, fallback flag, unknown-id guard, own-spend validation and card visibility)
- T4 (S4) G-01…G-06 provenance, tainted turns, dangerous-command classifier, egress filter, audit — pending
- T5 (S2) C-01…C-06 project cards, priority layer, local queries, pins, roots from chat — pending
- T6 (S3) W-01…W-05 structured sources, web_fetch, web_search, watchlist, switch — pending

## Log
- L1 (user, 2026-11-05) "pero yo si quisiera que tenga acceso a internet.. que pueda hacer multiples cosas, pero que ademas contenga la informacion de cada una de las cosas que sucede en mi pc, siento que tener tan pocas sesiones y proyectos es limitante, ademas, no me has hablado sobre que tenga acceso a las carpetas de los proyectos, para poder revisarlos."
- L2 (user) "mira,quiero que intentemos pensar bien sobre esto; mi objetivo es que AETHER, a parte de tener acceso a todos los procesos que están ocurriendo en mi pc, pueda ser como un superagente, permitiendo acceder a informacion de mis proyectos de MANERA FACIL y rapida, y si lo necesitara, tambien que vaya a internet, que vea datos de librerias, frameworks, actualizaciones de agentes de ia, DE TODO. entonces, no se si habria manera de simplemente hacerlo priorizar que vea ciertos datos para darle contexto rapido y no limitarle la salida a internet pero si lo que puede hacer con ella, el ejecutar comandos que se vean sospechosos, o cosas asi, no crees?"
- L3 (user) "dale, cambiaria algo si empezamos a utilizar a deepseek flash 4.1 como modelo en vez de gemini con agy? deepseek la usariamos con la api key"
- L4 (user) "Sí, hazlo como motor seleccionable con fallback a AGY, al igual que acepto que el contenido de mis proyectos vaya a deepseek, no quiero complicarnos la vida, si tomar las medidas de seguridad contra inyecciones y demas, pero porfavor, no necesitamos limitar todo. me gustaria ver si existe algun plan con lo que acabamos de hablar, y si no existe, creeemos uno."
- Finding (2026-11-05): `docs/aether-copilot-plan.md` (misiones F0–F6) and `odd/tasks/aether-copilot.md` do not mention DeepSeek, web access, an engine fallback or a context layer; this plan is new. Points of contact (QTA-25, MET-02, the threat table) are in plan §2.
- Facts checked on DeepSeek's official pricing/models page: `deepseek-flash` = V4.1-Flash, 1M context, JSON output, function calling, thinking on by default; Search and Fetch exist as separate paid APIs. Streaming is not stated there.
