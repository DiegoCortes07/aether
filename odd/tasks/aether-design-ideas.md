# AETHER · 12 new design prototypes (ideas 1–12)

Objective: build the 12 design ideas proposed in chat as standalone, browser-viewable prototypes for the AETHER section, so the user can review each one and decide whether to keep it.
Branch: `feat/deepseek-support` (current checkout; no commits — see S0) · Delivery: no commits, files stay untracked until the user decides keep/discard · Test runner: none; `node --check` on the extracted script + serial Playwright check (console errors + screenshot) by the parent.

## Specs

### S0 — Common contract (all prototypes)

User's words (verbatim): "quiero generar mas, que sean bonitas y detalladas" · "(DE FORMA DE PROTOTIPO, me abres como se veria en un navegador y yo te digo que tal, si lo guardas o no)" · "seria demasiado pedir que implementaras todas? jaja".

Constraints:
- Prototype only: one self-contained HTML file per idea under `scripts/`, named `scripts/aether-design-<slug>.html`. Do not touch `ui/`, `src-tauri/`, or any existing file in `scripts/` (in particular the approved, frozen `scripts/aether-backgrounds.v1-ciudad.html`).
- No commits: the user decides afterwards which prototypes to keep.

Technical contract (assumption, derived from the existing prototypes `scripts/aether-ciudad-burlesca.html` and `scripts/aether-backgrounds.html` so the 12 stay comparable):
- Self-contained: no CDN, no remote fonts or images, works opened from `file://`. Canvas 2D (plus CSS/DOM overlays where useful), handles devicePixelRatio and window resize, full-viewport, smooth ~60 fps animation.
- All on-screen text in neutral Spanish (no voseo; light humorous tone allowed where the idea says so). Code comments in English.
- Same mock fleet in every prototype (copy these constants):
  ```js
  const AGENTS = [
    { project: 'radar', label: 'claude · agent-radar', hue: '#7dd3fc', state: 'active'   },
    { project: 'radar', label: 'codex · api',          hue: '#86efac', state: 'waiting'  },
    { project: 'web',   label: 'opencode · docs',      hue: '#fcd34d', state: 'idle'     },
    { project: 'radar', label: 'gentle shell',         hue: '#f9a8d4', state: 'finished' },
    { project: 'web',   label: 'agy · tests',          hue: '#fca5a5', state: 'failed'   },
  ];
  const ST = { active: ['TRABAJANDO', '#4dff9e'], waiting: ['ESPERANDO', '#ffc83d'], idle: ['INACTIVO', '#8a93b8'], finished: ['LISTO', '#5ee6ff'], failed: ['FALLO', '#ff3b5c'] };
  const SUBS = [{ p: 0, name: 'explorer', t0: 1.5, t1: 11 }, { p: 0, name: 'revisor', t0: 4, t1: 14 }, { p: 1, name: 'tests', t0: 8, t1: 17 }];
  ```
  Projects are `radar` and `web`; agents of the same project are visibly linked.
- Every prototype must show, in its own metaphor: the AETHER core/entity; one agent per provider (the 5 above); sub-agents that are born from their parent, live, and return to it; links by project; a quota meter; and the 3 critical alerts: (a) agent blocked waiting for permission/input, (b) red alert: agent in a loop or burning quota, (c) agent finished with a verification verdict ✓/✗ (the blind verifier).
- A scripted, deterministic cycle (about 60–90 s) in which every alert happens, plus `?at=<seconds>` and `?quota=<0-100>` query params and small on-screen buttons to jump to each alert/gag (like the burlesque city). Respect `prefers-reduced-motion` by slowing, not breaking.
- A small, unobtrusive title/legend chip with the prototype's name; it must not cover the scene.
- Sound (only idea 7) starts only from an explicit button click (autoplay policy), muted by default.

### S1 — Torre de control · Aeropuerto nocturno → `scripts/aether-design-aeropuerto.html`

**1. Torre de control · Aeropuerto nocturno** (elegante, con humor de megafonía)
- **Mapa:** AETHER es la torre con su haz giratorio. Cada agente es un avión con matrícula (CC-01, CX-02, AGY-03…). Los subagentes despegan del ala del padre como avionetas y vuelven a aterrizar en él. Cada proyecto es una pista con luces de su color.
- **Alertas:** bloqueado = avión en la cabecera pidiendo *autorización para despegar*. Bucle = patrón de espera dando vueltas sobre el aeropuerto. Terminado = aterriza y en la puerta un inspector pone el sello ✓/✗. Cuota = combustible.
- **Toque especial:** un panel de paletas que giran (clac-clac) con SALIDAS/LLEGADAS: `CX-02 · agent-radar · DEMORADO (esperando permiso)`. Megafonía: *«Último aviso para el pasajero `rm -rf`, preséntese en seguridad»*.

### S2 — Mapa de metro vivo → `scripts/aether-design-metro.html`

**2. Mapa de metro vivo** (minimalista, la más legible)
- **Mapa:** un plano de metro con líneas de colores a 45°. Cada proyecto es una línea y cada agente un tren. Las estaciones son los archivos y herramientas que toca. Un subagente es un ramal que se abre y vuelve a unirse. AETHER es la gran estación de intercambio.
- **Alertas:** semáforo rojo con el tren parado en el andén, tren dando vueltas a la línea circular, llegada a la terminal con el veredicto en el panel. Cuota = saldo de la tarjeta.
- **Toque especial:** el mapa se dibuja con el historial real. Al final del día te queda «el metro de lo que hiciste hoy».

### S3 — Jardín zen con estanque de koi → `scripts/aether-design-koi.html`

**3. Jardín zen con estanque de koi** (calma, de noche, con cerezos)
- **Mapa:** AETHER es un farol de piedra que respira luz. Los agentes son koi de colores según el proveedor. Los subagentes son alevines que se separan del koi padre y vuelven a nadar con él. Los proyectos son islas unidas por puentecitos. La arena rastrillada hace ondas con cada llamada a herramienta.
- **Alertas:** el koi sube a la superficie y hace burbujas frente a ti (pide input). En bucle nada en un círculo perfecto, cada vez más rápido. Al terminar florece un loto, blanco si pasa la verificación y marchito si falla. Cuota = la luna que mengua.
- **Toque especial:** pétalos de cerezo que rompen el agua, linternas flotando y una garza inmóvil que hace de verificador.

### S4 — Relojería astronómica steampunk → `scripts/aether-design-relojeria.html`

**4. Relojería astronómica steampunk** (latón, vapor, precisión)
- **Mapa:** AETHER es un gran reloj astronómico de esferas concéntricas. Cada agente es un engranaje con su propio ritmo. Un subagente es un piñón que engrana con el padre, gira y se suelta. Los proyectos son los ejes de transmisión.
- **Alertas:** engranaje trabado con un candado y una llave roja colgando. En bucle patina y echa chispas. Al terminar suena una campanada y sale una tarjeta perforada que un inspector con lupa sella. Cuota = manómetro de vapor que silba en rojo.
- **Toque especial:** se ve el interior tras una vitrina (péndulo, cadenas, tubos). Un cucú sale a gritar *«¡commit sin tests!»*.

### S5 — Mission Control de los años 60 → `scripts/aether-design-mission-control.html`

**5. Mission Control de los años 60** (analógico y cálido, un Jarvis de 1969)
- **Mapa:** sala de control con consolas de baquelita, pantallas CRT verdes y ámbar y paneles de madera. AETHER es la gran pantalla mural con trayectorias. Cada agente es una consola con un operador pixel con auriculares. Los subagentes son cápsulas lanzadas en el mural.
- **Alertas:** el teléfono rojo de disco suena en esa consola (es el permiso). En bucle parpadea MASTER ALARM. Al terminar aparece *SPLASHDOWN* con aplausos. Cuota = aguja de «propelente».
- **Toque especial:** termos de café, cintas de datos y relojes de misión. *«Houston, el agente propone un force push»*.

### S6 — Libro desplegable de papel (pop-up) → `scripts/aether-design-popup.html`

**6. Libro desplegable de papel (pop-up)** (artesanal, tierno, muy único)
- **Mapa:** todo es papel recortado con sombras suaves y capas en paralaje. AETHER es el centro de un libro abierto que se despliega. Los agentes son grullas de origami. Los subagentes son grullitas que se pliegan desde las alas de la madre. Los proyectos son casitas de papel que se levantan de la página.
- **Alertas:** la grulla se queda quieta sosteniendo un sobre lacrado que pide tu firma. En bucle se convierte en molinillo de viento. Al terminar deja un sello de tinta. Cuota = páginas que quedan del libro.
- **Toque especial:** textura de papel real, bordes troquelados y lengüetas que puedes tirar.

### S7 — Estudio de sintetizador modular → `scripts/aether-design-sintetizador.html`

**7. Estudio de sintetizador modular** (musical, neón suave)
- **Mapa:** AETHER es la mesa de mezclas. Cada agente es un módulo con un osciloscopio que dibuja su actividad. Los proyectos son cables de patch de colores entre módulos, o sea tus enlaces por proyecto, literales. Un subagente es una voz que se dispara desde el módulo padre.
- **Alertas:** canal en mute con un LED que parpadea. En bucle, un pedal de loop atascado repite la misma onda idéntica. Al terminar, la pista se «renderiza». Cuota = vúmetro master que satura en rojo.
- **Toque especial:** sonido opcional en el que cada herramienta toca una nota y toda la flota suena como una pieza generativa.

### S8 — La Cocina de AETHER → `scripts/aether-design-cocina.html`

**8. La Cocina de AETHER** (comedia pura, en pixel art)
- **Mapa:** una cocina de restaurante en hora punta. AETHER es la jefa de cocina gritando comandas. Cada agente es un cocinero en su estación. Los subagentes son pinches que salen corriendo y vuelven. Los proyectos son las mesas del comedor.
- **Alertas:** un cocinero levanta la mano: *«¡Chef! ¿Puedo usar el cuchillo grande?»*. En bucle, el mismo panqueque se voltea hasta quemarse. Al terminar, un crítico **con los ojos vendados** (el verificador ciego, literal) prueba el plato y levanta ✓ o ✗. Cuota = bombonas de gas.
- **Toque especial:** alguien tira la base de datos al fregadero y la pizarra anuncia «Hoy: spaghetti code».

### S9 — Ciudad solarpunk de día → `scripts/aether-design-solarpunk.html`

**9. Ciudad solarpunk de día** (la hermana luminosa de tu ciudad cyberpunk)
- **Mapa:** una ciudad blanca con jardines verticales, aerogeneradores, canales y cerezos. AETHER es una torre-árbol de cristal. Los agentes son dirigibles. Los subagentes son cometas que salen del dirigible y regresan. Los proyectos son puentes colgantes entre edificios.
- **Alertas:** dirigible amarrado al mástil con un banderín de señal, dirigible girando en torno a un aerogenerador, y confeti de pétalos al terminar.
- **Toque especial:** la cuota es el sol. A medida que se gasta atardece, y en 0 % se hace de noche… y aparece tu ciudad cyberpunk. Serían el modo día y el modo noche de un mismo mundo.

Note (assumption): the night end-state is a stylized dusk/night of this same city plus a link to `aether-backgrounds.v1-ciudad.html`; do not copy the cyberpunk city's code.

### S10 — Tablero de detective noir → `scripts/aether-design-noir.html`

**10. Tablero de detective noir** (blanco y negro con rojo, lluvia)
- **Mapa:** una oficina de noche con lluvia en la ventana y sombras de persiana. En un corcho están las polaroids de cada agente, unidas por hilos rojos según el proyecto. AETHER narra con una máquina de escribir.
- **Alertas:** una nota «NECESITO TU FIRMA» con chincheta roja. En bucle, el hilo se enreda en un círculo. Al terminar, el caso se archiva con sello CERRADO o FALLIDO. Cuota = la taza de café que se vacía.
- **Toque especial:** narración en vivo: *«Eran las 3 a.m. Claude había tocado 14 archivos. Algo no cuadraba…»*. Encaja con la función de investigar fallos.

### S11 — Biblioteca arcana / gabinete de alquimia → `scripts/aether-design-arcana.html`

**11. Biblioteca arcana / gabinete de alquimia** (fantasía, velas, magia)
- **Mapa:** una torre-biblioteca circular. AETHER es un grimorio flotante con un sello que brilla. Los agentes son familiares que llevan pergaminos (búho, gato, cuervo o zorro según el proveedor). Los subagentes son espíritus pequeños invocados. Los proyectos son estanterías con runas de su color.
- **Alertas:** el familiar espera ante una puerta sellada que solo tú abres. El bucle es un uróboros, la serpiente que se muerde la cola. Al terminar, el pergamino se sella con lacre verde o arde en rojo. Cuota = vela que se consume.
- **Toque especial:** polvo dorado y libros volando. *«Hechizo prohibido: `rm -rf /`. Requiere tres archimagos»*.

### S12 — El pronóstico del tiempo de AETHER → `scripts/aether-design-pronostico.html`

**12. El pronóstico del tiempo de AETHER** (comedia de noticiero retro)
- **Mapa:** AETHER es la presentadora frente a un mapa meteorológico donde cada proyecto es una región. Los agentes son sistemas de nubes en movimiento y los subagentes, nubecitas que se desprenden.
- **Alertas:** niebla espesa con «visibilidad cero, se requiere intervención humana». En bucle, un huracán gira sobre el proyecto. Al terminar sale el sol, o cae granizo si falla la verificación. Cuota = termómetro gigante.
- **Toque especial:** cintillo de última hora: *«Codex intentó borrar la base de datos; se esperan chubascos de rollback»*.

### S13 — Gallery

The existing gallery `scripts/aether-design-gallery.html` lists all design prototypes (the 2 existing ones plus the 12 new ones) with a layout that fits 14 entries, and it is the single page opened for the user.

### S14 — Refinement: Torre de control · Aeropuerto → `scripts/aether-design-aeropuerto.html`

User (verbatim): "en la torre de control, me gusta el concepto, pero no ve completamente bien, quizas por el angulo, pero no se distingue completamente cuando los aviones despegan a que esten en el aeropuerto, quizas podrias mejorar la sensación 3d del sistema y el fondo, generar mayor claridad de lo que esta pasando."

Acceptance (assumption, derived from the request): at any sampled `?at=` every plane's phase (at the gate, taxiing, takeoff roll, airborne, holding pattern, landing) is visually unambiguous; ground vs air reads at a glance (ground shadow that separates from the plane as it climbs, scale with altitude, altitude cue, contrails, taxi lights only on the ground); stronger depth (camera angle, horizon, sky gradient, distant skyline/fog). Keeps S0 and S1 content (flap board, PA, 3 alerts).

### S15 — Refinement: Jardín zen con koi → `scripts/aether-design-koi.html`

User (verbatim): "el jardin zen está PRECIOSO, pero quiero que el fondo se vea igual de bien que se ve el propio estanque con peces, mejora el aspecto visual del alrededor."

Acceptance (assumption): the surroundings of the pond reach the pond's visual quality; the pond and fish are not regressed; the label de-overlap fix of T3 survives. Keeps S0 and S3.

### S16 — Refinement: Libro pop-up de papel → `scripts/aether-design-popup.html`

User (verbatim): "intenta afinar el libro pop-up de papel, está DEMASIADO BUENO, es el que mas me gustó, pero siento que podria quedar mejor, propon mejoras, y aplicalas para ver que tal."

Acceptance (assumption): a numbered list of proposed improvements in neutral Spanish (relayed in chat) and those improvements applied; refine and add, do not rebuild; anything removed is reported. Keeps S0 and S6.

### S17 — Refinement: Biblioteca arcana → `scripts/aether-design-arcana.html`

User (verbatim): "y la biblioteca arcana me gusta mucho tambien, pero quizas podriamos mejorar la distribucion de los agentes en pantalla, toma en cuenta que pueden haber 6 agentes perfectamente. está muy bonito, pero intenta tambien darle una repasada"

Acceptance (assumption): the agent layout is computed from `AGENTS.length` (no hand-placed positions) and reads well with 6 or more agents; the demo defaults to 6 agents (a 6th mock agent with its own familiar, project and state, arcana only, overriding the 5-agent fleet of S0 here); a `?agents=<n>` query param previews other counts; no label/card overlap at sampled cycle times; plus a general polish pass. Keeps S0 and S11.

### S18 — Previous versions kept for comparison

Assumption (not requested): before S14–S17 the four originals are copied to `scripts/aether-design-<slug>.v1.html` (precedent: `aether-backgrounds.v1-ciudad.html`), and the gallery lists them in a separate group so the user can compare before and after.

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T1 | S0, S1 | delegated (Writer trigger a: 12 parallel independent units, disjoint files, each well over 100 lines) | done; browser-checked (0 console errors) | scripts/aether-design-aeropuerto.html 105 KB; parse ok; no remote refs; node smoke ok |
| T2 | S0, S2 | delegated (same) | done; browser-checked (0 console errors) | scripts/aether-design-metro.html 54 KB; parse ok; no remote refs; node smoke + geometry check ok |
| T3 | S0, S3 | delegated (same) | done; browser-checked twice (0 console errors); label overlap fixed, pond enlarged | scripts/aether-design-koi.html 70 KB; parse ok; no remote refs; node smoke ok |
| T4 | S0, S4 | delegated (same; relaunched after an accidental stop) | done; browser-checked (0 console errors) | scripts/aether-design-relojeria.html 112 KB; parse ok; no remote refs; node smoke ok |
| T5 | S0, S5 | delegated (same) | done; browser-checked (0 console errors) | scripts/aether-design-mission-control.html 74 KB; parse ok; no remote refs; node smoke ok |
| T6 | S0, S6 | delegated (same) | done; browser-checked (0 console errors) | scripts/aether-design-popup.html 95 KB; parse ok; no remote refs; node smoke + headless raster frames ok |
| T7 | S0, S7 | delegated (same) | done; browser-checked (only a favicon 404 from the local test server) | scripts/aether-design-sintetizador.html 76 KB; parse ok; no remote refs; node smoke + audio smoke ok |
| T8 | S0, S8 | delegated (same) | done; browser-checked (0 console errors) | scripts/aether-design-cocina.html 86 KB; parse ok; no remote refs; node smoke ok |
| T9 | S0, S9 | delegated (same) | done; browser-checked (0 console errors) | scripts/aether-design-solarpunk.html 74 KB; parse ok; no remote refs; node smoke ok (fixed a negative-radius crash at 48 s) |
| T10 | S0, S10 | delegated (same) | done; browser-checked (0 console errors) | scripts/aether-design-noir.html 94 KB; parse ok; no remote refs; node smoke + headless raster ok |
| T11 | S0, S11 | delegated (same) | done; browser-checked (0 console errors) | scripts/aether-design-arcana.html 118 KB; parse ok; no remote refs; headless raster sweep 0 errors |
| T12 | S0, S12 | delegated (same) | done; browser-checked (0 console errors) | scripts/aether-design-pronostico.html 100 KB; parse ok; no remote refs; node smoke ok |
| T13 | S13 | inline (small edit of one file) | done; browser-checked (0 console errors) | gallery rewritten: sidebar with 12 new + 2 previous, hash per design, ↑/↓ and L keys, keep/maybe/drop verdict stored in localStorage, «Copiar resumen» |
| T14 | S0 | inline: serial Playwright check of all 12 (console errors + screenshot) | done | 12/12 load with 0 console errors over a local 127.0.0.1 server; one screenshot each at an alert moment; koi needed one label-overlap fix |
| T15 | S0 | inline: open the gallery in the user's default browser | done | opened with PowerShell Start-Process (a first `cmd start` with a #hash path hung and was stopped) |
| T16 | S18 | inline: copy the 4 originals to *.v1.html; gallery group for them | done | 4 copies made before any writer started; gallery: group «Versión anterior (v1…)» + v2 tags on the 4 refined entries; gallery script parses |
| T17 | S0, S1, S14 | delegated (Writer trigger a: 4 parallel independent units, disjoint files, each a substantial rework of a 70–118 KB file) | done; browser-checked | 125,221 B; node --check ok; smoke 1,800 frames + 180 runs at 4 sizes: 0 errors/NaN; 0 remote refs; camera fixed (drift removed), ground/air chips + shadows + drop lines; parent fix: skyline bell curve gave NaN at 1440 px width (pow of a negative sine), clamped; then 0 console errors at 11 viewport sizes × 4 times |
| T18 | S0, S3, S15 | delegated (same) | done; browser-checked | 117,361 B; pond/fish code unchanged (shared RNG state identical); fixed v1 bug: raked sand was clipped inside the pond and never drawn; node --check ok; smoke 13 cases: 0 errors/NaN; 0 remote refs; parent: 0 console errors at 11 viewport sizes × 6 times |
| T19 | S0, S6, S16 | delegated (same) | done; browser-checked | 119,864 B; +385/-79 vs v1; 11 of 12 proposals applied (ribbon bookmark not); node --check ok; smoke over cycle, quota 0/100, reduced motion, DPR 2, clicks/drags: 0 errors/NaN; 0 remote refs; 0 console errors at 11 viewport sizes × 4 times |
| T20 | S0, S11, S17 | delegated (same) | done; browser-checked | 148,972 B; layout from AGENTS.length, 6 by default, ?agents=1-8; node --check ok; smoke 3/5/6/8 agents × 2 sizes: 0 errors/NaN; bbox overlap check 0 pairs (v1 had 33+26); ?agents=5 matches v1 states exactly; 0 remote refs; parent: real-font overlap check via window.__arcana.rects at 6 alert times × agents 3/6/8 × 4 viewports = 0 overlaps, 0 console errors; screenshots at the door and ouroboros alerts with 6 agents |
| T21 | S0, S14–S17 | inline: serial Playwright check of the 4 refined prototypes (arcana at 6 agents at each alert) | done | all 4 load with 0 console errors (favicon 404 of the local server aside) at 11 viewport sizes; airport needed one NaN fix; arcana 0 overlaps with real fonts; screenshots reviewed |

## Log

- **L1** (2026-11-06, user, verbatim): "Actualmente existen algunas ideas de diseño para la sección de AETHER, quiero generar mas, que sean bonitas y detalladas, dame ideas dentro del chat, de cosas que podrian quedar bien con el contexto del proyecto, y luego yo te digo cuales podrias diseñar (DE FORMA DE PROTOTIPO, me abres como se veria en un navegador y yo te digo que tal, si lo guardas o no). dime minimo 10 ideas"
- **L2** (2026-11-06, user, verbatim): "seria demasiado pedir que implementaras todas? jaja"
- **L3** (2026-11-06): the 12 ideas from the chat answer were copied verbatim into S1–S12. Existing prototypes (aurora, topographic map, radar plane, abyss, cyberpunk city, mycelium, burlesque city, Christmas, 8-bit terminal) were avoided. Writers must not use the shared Playwright browser; the parent checks serially afterwards. Review: RDD is on globally, but these are untracked prototype files outside the app and nothing is committed; the review assessment, if any, applies only when the user decides to keep and commit them.
- **L4** (2026-11-06): all writers except T7 were cut off by the 5-hour usage limit and resumed after reset. The browser check needs HTTP (Playwright blocks file:), so a read-only local server in the scratchpad serves scripts/ on 127.0.0.1:8765. Screenshots land in .playwright-mcp/ and are removed at the end.
- **L5** (2026-11-06): all 12 prototypes written and browser-checked; gallery updated and opened. Native review: `gentle-ai review assess` with `--untracked-scope=select` over these 14 untracked files → risk medium, `review_due` false (`under_budget`). Nothing committed. Scratch files, Playwright screenshots of this session and the local server were removed. Next step: the user marks keep/maybe/drop per prototype in the gallery; discarded files get deleted only on their word.
- **L6** (2026-11-06, user, verbatim): "Guardar: 1 Torre de control · Aeropuerto, 3 Jardín zen con koi, 5 Mission Control de los 60, 6 Libro pop-up de papel, 8 La Cocina de AETHER, 10 Tablero de detective noir, 11 Biblioteca arcana, 12 El pronóstico de AETHER

me gustaron demasiado, pero aun asi siento que hay detallitos que podrian hacer mejor los diseños.
en la torre de control, me gusta el concepto, pero no ve completamente bien, quizas por el angulo, pero no se distingue completamente cuando los aviones despegan a que esten en el aeropuerto, quizas podrias mejorar la sensación 3d del sistema y el fondo, generar mayor claridad de lo que esta pasando.

el jardin zen está PRECIOSO, pero quiero que el fondo se vea igual de bien que se ve el propio estanque con peces, mejora el aspecto visual del alrededor.

intenta afinar el libro pop-up de papel, está DEMASIADO BUENO, es el que mas me gustó, pero siento que podria quedar mejor, propon mejoras, y aplicalas para ver que tal.

y la biblioteca arcana me gusta mucho tambien, pero quizas podriamos mejorar la distribucion de los agentes en pantalla, toma en cuenta que pueden haber 6 agentes perfectamente. está muy bonito, pero intenta tambien darle una repasada"
- **L7** (2026-11-06): verdicts: keep 1, 3, 5, 6, 8, 10, 11, 12. Ideas 2 (metro), 4 (relojeria), 7 (sintetizador), 9 (solarpunk) were not marked, so they are not deleted until the user says so. "Guardar" is not a request to commit: everything stays untracked. Refinements S14–S17 run as 4 parallel writers (one file each); originals were backed up first (S18).
- **L8** (2026-11-06): refinements S14–S17 done and browser-checked. Writers' own findings: koi v1 never drew its raked sand (clip bug), fixed; arcana layout now computed from `AGENTS.length` with `?agents=1-8` and 0 overlaps (v1 had 59 at 1440×900); pop-up applied 11 of 12 proposals (silk bookmark ribbon left out because it collides with AETHER's base and the close-book tab); airport camera is fixed now (slow drift removed) so scenery is pre-rendered. Parent fix: airport skyline NaN at 1440 px width. Nothing committed; v1 backups and gallery group kept for comparison. Next step: the user compares v1 vs v2 in the gallery; ideas 2, 4, 7, 9 await an explicit keep/delete.
- **L9** (2026-11-06): native review assess over the 9 touched untracked files (`--untracked-scope=select`, one `--intended-untracked` flag per path) → risk medium (`executable_change`), `review_due` false (`under_budget`). No review started; nothing committed.
