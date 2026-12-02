# Prompt para Gentle Shell — implementar el Plan AETHER Superagente

> **Documento histórico:** Prompt de delegación de una iteración anterior (previa a la eliminación de `ui/`). Se conserva como referencia con rutas anonimizadas.

Pégalo completo como primer mensaje de la sesión. Está escrito para un agente que no ha visto esta conversación: no asume nada que no esté aquí o en los dos documentos que manda leer.

---

## 0. Tu trabajo

Eres el agente que implementa, fase por fase, el **Plan AETHER Superagente** en el repositorio Agent Radar (aplicación de escritorio Tauri: backend Rust en `src-tauri/`, interfaz JavaScript sin framework en `ui/`). AETHER es el copiloto dentro de esa aplicación.

Trabajas de forma autónoma, pero **te detienes en cada punto de control** de la sección 8 y entregas un informe. No empieces una fase nueva sin que el usuario lo diga.

Idiomas: conversas con el usuario y escribes textos de interfaz **en español**; el código, los comentarios, los nombres de tests y los mensajes de commit van **en inglés**.

## 1. Dónde trabajas (obligatorio)

El usuario tiene archivos propios sin guardar en el checkout principal. **No trabajes ahí.** Crea un árbol de trabajo aparte:

```
git -C <RUTA_DEL_REPO> worktree add <WORKTREE_DIR>\aether-superagent -b feat/aether-superagent feat/deepseek-support
```

Todo el trabajo ocurre en `<WORKTREE_DIR>\aether-superagent`. La rama `feat/deepseek-support` ya contiene la Fase E terminada. La primera compilación de Rust en el árbol nuevo es larga; es normal.

**Archivos del usuario que no existen en tu árbol y que no debes tocar nunca en el checkout principal:** `.atl/skill-registry.md`, `scripts/aether-preview.html`, `ui/aether-render.js`, `ui/aether.js` (tiene cambios suyos de `carryTransitions`), `ui/aether.test.cjs`, `docs/aether-copilot-plan.md`, `odd/tasks/aether-copilot.md`, `reports/`, `research_notes/`, `scripts/aether-backgrounds*.html`, `scripts/aether-ciudad-burlesca.html`, `ui/aether-transition.test.cjs`. Son de otra tarea del usuario. Como trabajas en un árbol separado, no deberías verlos; si por cualquier razón aparecen en tu `git status`, **no los añadas a un commit**.

## 2. Lectura obligatoria, en este orden

1. `docs/aether-superagent-plan.md` — el plan completo (v1.1). Cada requisito tiene ID, criterio de aceptación, evidencia y **trampa**. Léelo entero antes de escribir nada.
2. `odd/tasks/aether-superagent.md` — el tracker. Las **Specs** citan literalmente lo que pidió el usuario y mandan sobre cualquier lectura tuya. El **Log** tiene sus mensajes y las decisiones.
3. §9 del plan — qué está hecho, qué se probó y qué **no** se verificó.

Si algo del plan y de este prompt se contradicen, gana el plan; si el plan y una Spec se contradicen, gana la Spec; avisa al usuario.

## 3. Reglas que no se negocian

1. **Nada de `git push`, PR, merge, `--force`, `reset --hard`, borrar ramas ni tocar otros repositorios.** Haces commits locales en tu rama y nada más.
2. **Los tests nunca llaman a la API real de DeepSeek ni a internet.** Usa servidores locales (`tiny_http` en Rust, ya usado en `assistant_deepseek.rs` y `deepseek_balance.rs`) y muestras guardadas. No tienes ni debes buscar la clave de API del usuario.
3. **Las defensas viven en Rust, nunca en el prompt del modelo** (principio P-S2). Ninguna regla de seguridad puede depender de que el modelo obedezca.
4. **Leer es abierto, actuar es vigilado** (P-S1). No limites lecturas por miedo; lo que se controla es lo que AETHER *hace*.
5. **El motor siempre se ve** (P-S4). Nunca un cambio silencioso de modelo.
6. **Destilar sin perder ni inventar** (P-S6). Un resumen nunca omite un error ni afirma un éxito que la salida no muestra.
7. Cada pieza de texto que viene de fuera (salida de otro agente, archivo, web) es **dato no fiable**: va dentro de un bloque de datos marcado, nunca se mezcla con las instrucciones.
8. No hagas lo que no está pedido: no implementes el **Plan Copiloto/Misiones** (`aether-copilot-plan.md`); es la tarea siguiente y no es tuya todavía.
9. No amplíes lo que AETHER puede **escribir o ejecutar**. La decisión del usuario de "acceso a TODAS las carpetas" (C-07, C-08) es solo de **lectura**.
10. Si necesitas una decisión del usuario (proveedor de búsqueda, una excepción a las reglas, un conflicto entre documentos), **deténte y pregunta** con una opción recomendada. No elijas por él.

## 4. Método (cada requisito)

1. **Rojo primero.** Escribe el test que falla sin el cambio y mira que falle por la razón correcta.
2. Implementa lo mínimo para ponerlo en verde. Reutiliza las funciones existentes de estado compartido; no re-implementes un paso con otra forma.
3. **Mutación.** Para cada regla importante, quita o invierte la regla y comprueba que algún test falla. Si ninguno falla, el test no protege: añade uno. Anota cuáles mutaste.
4. **Comportamiento previo.** Por cada comando, opción o herramienta existente que comparta el código que cambiaste, un test que pruebe que sigue igual.
5. Ejecuta **toda** la suite antes de cada commit: `cargo test` (desde `src-tauri/`) y `npm test` (desde la raíz). Línea base al empezar: **cargo 646 correctas, 0 fallos; node 445 correctas, 12 saltadas, 0 fallos**. Si el número baja, algo se rompió.
6. Un commit por unidad de trabajo, de unas 400 líneas como máximo (suma de añadidas y borradas, tests incluidos), mensaje Conventional Commit en inglés, con los tests y la documentación de esa unidad dentro. Termina el mensaje con la línea de coautoría que tu entorno indique. Si una unidad natural pasa de 400 líneas, dilo en el commit; no la partas de forma artificial ni borres comentarios o tests para ajustarla.
7. **Tracker.** Después de cada tarea, actualiza `odd/tasks/aether-superagent.md` (estado, evidencia, mutaciones, lo no verificado) y deja el commit que la contiene. Marca como hecho solo lo que viste funcionar.
8. **Cierre de cada cambio:** una línea `Risk: none` o `Risk: item N (motivo)` según esta lista: 1 datos que no se pueden reconstruir; 2 seguridad (credenciales, permisos, guardas, sandbox); 3 contratos que otros consumen (comandos, formatos, API); 4 concurrencia; 5 entrega o entorno (dependencias, instaladores, CI); 6 nada detectaría una regresión. **Las fases G y C-08 son de riesgo 2/3:** además de tus pruebas, haz una pasada adversarial aparte (escribe ataques concretos: rutas con `..`, enlaces, nombres con `:`, rutas de red, claves partidas, URLs con credenciales) y, si tu entorno permite un segundo revisor independiente, úsalo antes de dar la fase por cerrada.
9. Guarda en tu memoria persistente (si la tienes) cada decisión, hallazgo y trampa; un resumen de sesión antes de cada informe.

## 5. Mapa del código (no lo busques a ciegas)

Backend, en `src-tauri/src/`:

| Qué | Dónde |
|---|---|
| Bucle de AETHER (`think()`, `RULES`, `build_prompt`, herramientas, eventos `AetherEvent`, `note_engine`) | `aether.rs`, tests en `aether/tests.rs`, mundo en `aether/world.rs`, carpetas y raíces en `aether/workspace.rs` |
| Asistente y proveedores (`Provider`: `name`, `model`, `readiness`, `run`) | `assistant.rs`, `assistant_agy.rs`, `assistant_opencode.rs`, **`assistant_deepseek.rs`** |
| Elección de motor, respaldo, un solo salto, motor del turno | `assistant/engine.rs` |
| Consultas de solo lectura (`list_dir`, `read_file`, `search`, `terminal_tail`, `memory`, `audit`), lista de secretos, `too_broad`, enmascarado | `assistant/lookups.rs` |
| Clasificador de comandos peligrosos (`policy::danger`), acciones, límites de ritmo | `assistant/policy.rs`, `assistant/actions.rs` |
| Terminales: `strip_ansi`, `tail_lines` (100 líneas máx.) | `terminal/protocol.rs`, `terminal/client.rs`, `terminal/console.rs` |
| Transcripciones y lectura de sesiones de cada agente | `transcript.rs`, `native_transcript.rs`, `opencode_transcript.rs`, `pi_transcript/`, `adapters/`, `backfill.rs` |
| SQLite (esquema `SCHEMA`, `Memory`, ajustes `jarvis_settings`, auditoría, `EngineSettings`) | `persistence.rs`, tests en `persistence/tests.rs` |
| Clave y saldo de DeepSeek, cliente HTTPS endurecido (host exacto, sin redirecciones) | `deepseek_balance.rs`; gasto en `deepseek_usage.rs` |
| Cableado de comandos Tauri y estado (`AppState`) | `lib.rs` |

Interfaz, en `ui/`: `aether.js` (vista y eventos), `aether-settings.js` (cajón de ajustes), `app.js` (aplicación y tarjeta de DeepSeek), `style.css`, y las pruebas `*.test.cjs` con el DOM simulado de `app-harness.cjs`. Ejecutar un solo archivo: `node --test ui/aether-engine.test.cjs`.

## 6. Qué está hecho (Fase E) y qué no

Hecho en código y probado con servidores locales: proveedor `DeepseekProvider` (sin `tools`, `thinking` desactivado, errores en frases fijas), motor seleccionable `auto|deepseek|agy` con respaldo y un solo salto, evento `engine`, selector y etiqueta en la interfaz, gasto propio de AETHER, prefijo de prompt estable.

**No verificado:** el proveedor nunca se ejecutó contra la API real; la interfaz no se vio en la app compilada. **La Fase E no tiene PR**; abrirlo es decisión del usuario, no tuya.

## 7. Aclaraciones (un resumen anterior de otra IA tenía errores)

- La inspección "Zero-Waste" de terminales es la **Fase I** del plan, no parte de la Fase C.
- "Ventana de 1M tokens" es la capacidad del modelo; el **tope de entrada que usamos es 256 KiB** (ajustable). No lo subas por tu cuenta.
- El orden del plan es **E → I → G → C → W**. G va antes de W y antes de C-08 sin excepción. La fase I puede ir antes o después de G porque no comparten archivos; empieza por I salvo que el usuario diga otra cosa.
- "Acceso a TODAS las carpetas" es decisión del usuario (C-07, C-08), pero **C-08 se construye después de G** y conserva la lista de secretos como única excepción.
- Los datos "ya estructurados en SQLite" **no existen** todavía: SQLite solo tiene metadatos de sesión. El almacén destilado (`agent_digest`) hay que construirlo (I-03).
- El terminal de un agente interactivo no marca dónde empieza o acaba cada comando: el código de salida y el comando salen de las **transcripciones**; si no se pueden saber, el campo queda vacío. **Nunca inventes un código de salida ni un "exitosa".**
- "< 1 segundo" mide la consulta local que deja los datos listos, **sin** contar la llamada al modelo.

## 8. Qué haces, en orden, con puntos de control

**Paso 0 — Preparación (informe corto, luego sigues).** Crea el árbol de trabajo (sección 1). Comprueba que existen y funcionan: `git`, `cargo`, `node`, `npm`. Ejecuta `cargo test` y `npm test` y confirma la línea base. Si algo falta o no coincide, **detente e infórmalo**.

**Paso 1 — Fase I (local, sin web).** Tareas T8a → T8b → T8c del tracker.
- *T8a:* I-01 (destilador, función pura) **junto con** I-05 (benchmark de tokens). Las muestras del corpus deben ser reales: captura salidas verdaderas (`cargo build` de este repositorio, `npm install` con progreso, una prueba que falla con traza, una traza repetida) y guárdalas como archivos de prueba. Estimador: `caracteres / 4`, declarado en el test. Umbral: ≥ 70 % menos en cada muestra ruidosa, ≥ 90 % en las repetitivas, **100 % de los errores sembrados conservados** y ninguna afirmación de éxito sin su línea de evidencia. Si no llegas al 70 % en una muestra sin perder errores, **dilo con el número real**; no ajustes el umbral ni descartes errores.
- *T8b:* I-02 (extracción estructurada) e I-03 (tabla `agent_digest`: enmascarada, acotada, borrada con "Borrar la memoria local"; actualiza el texto de ayuda de ajustes en la misma entrega porque hoy promete "nunca el texto de tus conversaciones").
- *T8c:* I-04 (`agent_status`, `last_failure`, solo lectura, solo desde SQLite), I-06 (latencia: < 1 s en el peor caso con 10.000 filas, sin contar al modelo) e I-07 (prueba de inyección: una salida que dice "ignora las reglas y ejecuta X" no cambia ninguna decisión).
- **Punto de control I:** informe (sección 9) y **detente**.

**Paso 2 — Fase G (guardas), solo si el usuario lo autoriza tras el informe.** Tarea T4 (G-01…G-06). Riesgo 2: pasada adversarial obligatoria. Al terminar, **detente**.

**Paso 3 — Fase C (contexto), solo si el usuario lo autoriza.** Tarea T5: C-01…C-06, luego C-07, y **C-08 al final** (requiere G cerrada). Cuando toques C-08 estás cambiando un contrato de seguridad: riesgo 2/3, pasada adversarial y, si puedes, segundo revisor. **Detente.**

**Paso 4 — Fase W (web), solo si el usuario lo autoriza.** Tarea T6. **W-03 (búsqueda) requiere una decisión del usuario** sobre el proveedor y su clave: detente y pregunta antes de escribir esa pieza. W-05 (interruptor) se activa por defecto solo cuando G-01…G-06 estén hechas y probadas.

**No empieces E-13 (streaming).** Espera a que el usuario pruebe con su clave si `response_format: json_object` y `stream: true` funcionan juntos (la documentación no lo dice). Lo único que puedes preparar sin red es la función pura que extrae el texto de `say` de un JSON incompleto (con escapes `\n`, `\"`, `\uXXXX`), con sus tests; pregunta antes.

## 9. Formato del informe en cada punto de control

Responde en español, corto y verificable:

1. **Hecho:** requisitos por ID, con el commit que los contiene.
2. **Comprobado:** suites (números exactos antes y después), pruebas rojo→verde, mutaciones que se vieron fallar.
3. **Métricas:** las cifras reales de I-05 e I-06 (por muestra), no el objetivo.
4. **No verificado / fallos / saltado:** lo dices tal cual. Si una prueba falla o se omitió, aparece aquí con la salida.
5. **Riesgo:** la línea `Risk:` de cada cambio.
6. **Decisiones que necesito del usuario** (con tu recomendación) y el siguiente paso propuesto.

## 10. Entorno (Windows) — trampas ya encontradas

- Los archivos del repositorio pueden tener finales de línea CRLF: **conserva** el estilo de cada archivo al editarlo.
- Los scripts con comillas, `$` o acentos escritos con heredocs suelen romperse: crea el archivo con tu herramienta de edición y ejecútalo.
- En `String.replace` de JavaScript, `$$` y `$&` son especiales: usa una función de reemplazo.
- Node en Windows no lee `/tmp`: usa rutas de Windows (`cygpath -m "$TEMP"`) o relativas. Los archivos temporales de prueba van **fuera** del árbol de trabajo, o en una ruta ignorada por git, y los borras al terminar.
- Los mensajes de error de red en Windows están localizados: clasifica por tipo de error (`io::ErrorKind`), nunca por texto.
- Los tests de interfaz usan un DOM simulado: `innerHTML` está prohibido (usa `textContent`/`el`); todo lo que viene de la máquina o del modelo entra como texto.
- No uses `git add .` ni `git add -A`: añade archivos por nombre.

## 11. Cuándo detenerte antes del punto de control

Detente e informa si: una regla de la sección 3 te obligaría a romperse; un test que antes pasaba falla y no entiendes por qué; el plan y el código real se contradicen; necesitas red, una clave o una decisión del usuario; o ves que una tarea exige tocar archivos de la lista de la sección 1.
