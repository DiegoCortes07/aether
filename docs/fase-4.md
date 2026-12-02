# AETHER — Paso 4: Chat contextual, recomendador y despacho supervisado

> **Documento histórico:** Propuesta de especificación del Paso 4 redactada cuando existía `ui/`. Para el comportamiento vigente de despacho y worktrees consulta [docs/aether-dispatch.md](aether-dispatch.md) y [README.md](../README.md).

**Estado:** propuesta de especificación · pendiente de aprobación e implementación.\
**Ejecuta:** Gentle Shell con ODD, exclusivamente en el worktree autorizado de Aether.\
**Tracker:** ampliar `odd/tasks/aether-refocused.md` con P4-1..P4-5 y su espejo Engram.\
**Origen:** continuación de `docs/aether-refocused-roadmap.md`, requisitos S2/S5 y misión del Paso 4.\
**Sin calendario:** el orden lo fijan dependencias, evidencia y puertas.

**Tesis.** Aether observa, explica y verifica. El chat responde con evidencia local; el Meta-Router recomienda sin ejecutar; un backend intercambiable realiza únicamente el despacho aprobado. Aether no construye otro multiplexor ni convierte el lanzamiento de procesos en su producto principal.

---

## 0. Encaje en la hoja de ruta

### 0.1 Specs vinculantes

- **S2:** «Quiero blindar el verdadero foso: **Radar pasivo neutral + Verificador ciego independiente (`verify-any-session`) + Residencia en segundo plano (System Tray) + Chat contextual.**»\
  → P4-1, P4-2, P4-4, P4-5.

- **S5:** «Ajustar C-08 (lectura de proyectos) para blindar la lista dorada de secretos (`.claude`, `.gemini`, `appdata`, etc.) y hacer que la ficha de proyecto se consulte bajo demanda (perezosa) y no con un crawler permanente.»\
  → P4-1..P4-5.

- **Recomendación:** «Modo sombra por defecto: aconseja al usuario, no secuestra la decisión.»\
  → P4-2.

- **Despacho:** «Despacho supervisado de 1 clic exitoso en un worktree aislado usando el backend integrado, seguido inmediatamente de un recibo verde de `verify-any-session`.»\
  → P4-3..P4-5, con la semántica de verificación definida en §7.

### 0.2 Estado de partida y autoridad

El usuario informa que los Pasos 0, 1 y 2 están cerrados y aprobados, y el Paso 3 está en curso técnico.

La copia del checkout principal inspeccionada no contiene todas las entregas del worktree activo. **Esta especificación no reabre esos cierres ni los certifica de nuevo.** Antes de implementar:

1. Identificar el commit y worktree que contienen las entregas aprobadas.
2. Reconciliar tracker, esquema SQLite y contratos públicos.
3. Confirmar la Puerta 3 antes de iniciar P4-1.
4. Preservar los cambios de la otra sesión; ningún estado `HOLD` se interpreta como aprobado.

Las columnas y firmas descritas aquí son contratos propuestos. No se deducirá el esquema vigente de documentos antiguos ni de copias internas de revisión.

### 0.3 Reapertura limitada, no regreso al despachador masivo

La misión actual solicita estudiar y especificar una reapertura acotada del despacho congelado:

| Capacidad | Estado en Paso 4 |
|---|---|
| Chat sobre evidencia local | Incluido. |
| Recomendador de rutas | Incluido, solo sombra. |
| Un lanzamiento aprobado, en un worktree propio | Incluido como PoC y recorrido de aceptación. |
| Flotas, colas complejas y planificación autónoma | Diferido. |
| Limpieza supervisada de sesiones externas colgadas (zombis) | Incluido como acción protegida con confirmación explícita previa (PID + sesión). |
| Merge, push y PR automáticos | Excluido. |
| Cambios globales de perfiles de Gentle Shell | Excluido. |
| Nuevo multiplexor, emulador de terminal o demonio generalista | Excluido. |
| Aprendizaje online que cambie la política automáticamente | Diferido. |
| Crawler de proyectos o telemetría privada sin autorización | Excluido. |

La redacción de este documento no autoriza instalaciones, ejecución de agentes reales, gasto de API ni implementación.

### 0.4 Convención de riesgo

Se conserva el formato del roadmap. `Risk: N` identifica **categorías**, no una escala de gravedad:

1. Datos persistidos o efectos irreversibles.
2. Seguridad, secretos y permisos.
3. Contratos compartidos.
4. Concurrencia y ciclo de vida.
5. Entorno, dependencias y distribución.

Cada tarea numerada requiere verificación independiente durante su implementación.

---

## Paso 4 — Explicar, recomendar y actuar con evidencia

**Objetivo.** Completar el chat contextual de Aether y conectar una recomendación explicable con un lanzamiento supervisado, sin comprometer la neutralidad del radar ni del verificador.

**Puerta 4.** Consultas fundamentadas y sin filtraciones en el corpus de seguridad · recomendador evaluado contra un conjunto reservado · backend admitido en Windows · despacho real aprobado en worktree propio · recibo verde auténtico del candidato exacto · suites y revisión independiente satisfactorias · aprobación del usuario.

### Diseño común

```text
Usuario
  │
  ├─ Pregunta sobre actividad
  │      ↓
  │  Consulta tipada → SQLite → evidencia filtrada
  │      ↓
  │  Respuesta con referencias y cobertura
  │
  └─ Nueva intención
         ↓
     Preflight de solo lectura
         ↓
     Esfuerzo + riesgo + capacidades + telemetría
         ↓
     Recomendación en sombra
         │
         └─ Aprobación explícita del plan
                ↓
            Coordinador de despacho
                ↓
            DispatchBackend
                ↓
            Worktree propio + ejecución contenida
                ↓
            verify-any-session
                ↓
            Recibo → chat / panel / aviso existente
```

**Separación obligatoria:** el modelo interpreta y propone; Rust valida, consulta, autoriza y ejecuta. Los resultados de herramientas nunca se convierten en instrucciones ni permisos.

---

## 1. Núcleo del chat contextual

### 1.1 Consultas tipadas, no SQL arbitrario

El modelo no recibe una conexión SQLite ni produce SQL ejecutable. Selecciona una operación cerrada:

```text
agent_changes(session_ref, time_range)
last_failure(session_ref)
verification_status(session_ref | project_ref)
action_history(target_ref, time_range)
routing_evidence(task_class, domain, role)
```

Rust valida los identificadores y ejecuta consultas parametrizadas contra:

- `agent_digest`: observaciones del agente.
- `verify_receipts`: resultados del verificador.
- `action_audit_log`: solicitudes, aprobaciones y ejecuciones.
- Metadatos de sesión necesarios para resolver proyecto y linaje.

No se presupone que esas tablas compartan columnas o claves. P4-1 documentará las uniones reales; **queda prohibido correlacionar sesiones solo por nombre de modelo**.

La conexión de consulta:

- Es de solo lectura.
- No admite SQL libre, `ATTACH`, extensiones ni escrituras.
- Tiene límite de filas, tamaño y tiempo.
- Devuelve truncamiento explícito y cursor de continuación.
- Consulta una instantánea consistente de la evidencia.

**Topes iniciales propuestos:** 200 filas, 32 KiB de contenido filtrado por respuesta y 500 ms de presupuesto de consulta. Son límites de protección, no resultados de rendimiento medidos.

### 1.2 Sobre de evidencia

Cada resultado expone:

```text
EvidenceEnvelope
  query_kind
  scope: project / session / actor
  observed_from / observed_until
  coverage: complete | partial | limited | unavailable
  facts[]
  references[]: source + row_id + timestamp
  truncated
  missing_fields[]
```

Los identificadores de referencia son verificables por Rust. El modelo no puede inventarlos.

Cada afirmación factual visible debe:

1. Proceder de un campo estructurado permitido.
2. Conservar su alcance temporal.
3. Estar vinculada a una referencia existente.
4. Mostrar limitaciones de cobertura relevantes.

Para los casos principales de v1, Rust renderiza los hechos y veredictos mediante plantillas. El modelo puede interpretar la pregunta y ofrecer una explicación separada, pero no cambiar cifras, estados ni causalidad.

**Una cita válida no basta para validar una afirmación:** la afirmación también debe corresponder al campo citado.

### 1.3 «No observado» como resultado de primera clase

| Pregunta | Respuesta admisible |
|---|---|
| «¿Qué cambió este agente?» | Rutas registradas, intervalo y cobertura. No atribuye cambios externos sin evidencia. |
| «¿Por qué falló?» | Error observado y su referencia. Si la causa no está documentada: «Causa: No observado». |
| «¿Pasaron los tests?» | Veredicto, comando, candidato y límites del recibo. |
| «¿Cuánto costó?» | Coste reportado o estimado, claramente distinguido. Ausencia: «No observado». |
| «¿No hubo fallos?» con digest limitado | «No observado: cobertura limitada». Nunca «0 fallos». |

Una hipótesis diagnóstica se presenta como hipótesis, no como causa comprobada.

Un recibo antiguo puede citarse como histórico, pero nunca como validación del árbol actual.

### 1.4 S5 y protección del contexto

Se reutiliza la lista dorada de P3-5, sin reducirla ni crear una variante más permisiva.

- Filtrar y redactar antes de enviar al modelo, persistir, renderizar o registrar.
- No devolver directamente `action_audit_log.payload`.
- No leer transcripciones completas cuando basta el digest.
- No abrir rutas arbitrarias mencionadas por el modelo o por un agente.
- Tratar nombres de archivo, errores, resúmenes y resultados como datos no confiables.
- Renderizar con `textContent`, nunca HTML recibido.
- La evidencia local enviada a un proveedor sigue siendo una salida de datos: «consulta local» no significa «inferencia local».

La inspección de proyectos continúa siendo perezosa y bajo demanda.

---

## 2. Meta-Router en modo sombra

### 2.1 Entradas y resultados

El preflight recibe intención, alcance autorizado, criterios de aceptación y límites de coste.

**Esfuerzo:**

- `F`: archivos probablemente afectados.
- `D`: tamaño estimado del cambio.
- `G`: acoplamiento entre módulos y contratos.

**Riesgo:**

- `X`: consecuencias del dominio y de las operaciones.
- `V`: suficiencia e independencia de la verificación disponible.

Se conserva además una variable explícita de incertidumbre. La ausencia de datos no equivale a esfuerzo o riesgo bajos.

La salida contiene:

```text
Recommendation
  effort_class
  risk_class
  assumptions[]
  missing_evidence[]
  eligible_routes[]
  rejected_routes[] + reason
  recommended_route | abstention
  evidence_refs[]
  confidence_basis
  policy_version
  execution: disabled
```

### 2.2 Clasificación inicial

Heurística de esfuerzo, con entradas normalizadas entre 0 y 1:

```text
effort_score = 100 × (0.25F + 0.25D + 0.50G)

< 20       Trivial
20–44      Estándar
45–69      Compleja
≥ 70       Ardua
```

Estos pesos son una semilla evaluable, no una conclusión empírica.

El riesgo se determina mediante reglas independientes:

- Secretos, autenticación, permisos o operaciones destructivas → alto.
- Cambios de contrato, concurrencia o despliegue → revisión específica.
- Verificación insuficiente → no reducir el riesgo por un score pequeño.
- Dominio desconocido → incertidumbre visible.

Una tarea puede ser trivial en esfuerzo y crítica en riesgo.

### 2.3 Reglas de recomendación

| Ruta | Condiciones para recomendar |
|---|---|
| **AGY/Gemini** | Exploración o ingesta con contexto relevante grande; capacidad comprobada en la versión instalada; privacidad y cuota compatibles. No se recomienda solo porque el repositorio sea grande. |
| **OpenCode económico** | Tarea acotada, riesgo bajo y aceptación determinista. La cuota gratuita y el proveedor efectivo deben estar observados, no supuestos. |
| **Claude CLI directo** | Trabajo autocontenido, un ejecutor y sin necesidad demostrada de coordinación multirol. |
| **Gentle Shell económico** | Alcance conocido y evidencia suficiente de calidad para el dominio y los roles seleccionados. |
| **Gentle Shell insignia** | Incertidumbre arquitectónica o coordinación compleja que justifica el sobrecoste. |

Los nombres de perfiles se resuelven a una instantánea efectiva de roles, modelos y esfuerzo. No se modifican configuraciones globales para efectuar esa resolución.

### 2.4 Uso de telemetría

Solo se comparan cohortes con atribución suficiente:

```text
harness + versión + proveedor + modelo
+ rol + perfil efectivo + dominio + clase de tarea
```

- Coste desconocido no es cero.
- Tokens de caché se normalizan por API y versión.
- Tiempo de espera humana se distingue del tiempo de ejecución.
- `completed` no equivale a `verified_pass`.
- El benchmark histórico por épocas no se convierte en ranking por perfil.
- Un registro excluido por límites del lector reduce cobertura; no desaparece silenciosamente.

La v1 no necesita entrenar un modelo predictivo. Una política determinista versionada y estadísticas descriptivas son suficientes para empezar.

### 2.5 Invariante de sombra

Una petición de recomendación no puede:

- Crear worktrees.
- Iniciar agentes.
- Cambiar perfiles.
- Ejecutar checks.
- Reservar cuota ni comprar capacidad.
- Alterar permisos.

Puede registrar una decisión redactada para evaluación posterior. Cualquier ejecución requiere otro flujo de autorización.

---

## 3. Build vs. Integrate

### 3.1 Resultado del estudio de viabilidad

Las conclusiones siguientes son documentales; no sustituyen una prueba sobre Windows.

| Opción | Evidencia y ventajas | Límites | Decisión propuesta |
|---|---|---|---|
| **Herdr** | Rust, servidor persistente, ConPTY, API local y named pipes en Windows. Apache-2.0. | Windows se declara experimental/beta. Su arranque puede usar WMI para quedar fuera del Job del cliente. No quedó demostrada contención por ejecución suficiente para Aether. | Adaptador futuro condicionado; no backend inicial. |
| **Dodaios** | Declara Windows y ejecución de agentes; Apache-2.0. | Incorpora otro sistema de orquestación y runtime Python. Contrato externo de despacho, cancelación y propiedad de procesos pendiente de demostrar. | Referencia y candidato secundario, no dependencia v1. |
| **RunMaestro/Maestro** | CLI de automatización y salida estructurada; documentación de desarrollo Windows. | Dependencia de Electron y revisión de licencia AGPL-3.0 antes de distribuir o integrar código. Contención por ejecución no demostrada. | Integración opcional posterior por contrato externo. |
| **Vibe Kanban** | Patrones de worktrees por intento y separación de checkout. Apache-2.0. | El proyecto declara sunset; adoptar su producto completo añade superficie y riesgo de mantenimiento. | Reutilizar el patrón, no incorporar el producto como dependencia. |
| **Headless nativo** | Menor número de componentes añadidos; permite reutilizar el host y controles existentes. | Flags y eventos varían por versión; algunas CLIs delegan a servicios compartidos. | **PoC inicial recomendada**, con un único harness admitido. |

**Respuesta a “¿cuál es más ligero?”:** por número de componentes nuevos, una CLI headless sobre el host existente es la candidata más ligera. No hay mediciones propias para afirmar menor RAM, CPU o latencia.

**Compatibilidad Windows 10/11:** ninguna declaración comercial basta. El backend se admite únicamente tras pasar P4-5 en las versiones concretas soportadas.

### 3.2 Contratos headless observados

| CLI | Entrada documentada | Pendiente de PoC |
|---|---|---|
| Claude Code | `claude -p`; salida `stream-json` con opciones documentadas de streaming. | Versión instalada, permisos, cancelación y proceso descendiente. |
| Codex | `codex exec --json`. | Semántica de fallo, sandbox efectivo y propiedad de descendientes. |
| AGY | Documentación de `--input-format stream-json` y salida estructurada. | Compatibilidad Windows, versión mínima y contrato completo de invocación. |
| OpenCode | `opencode run`. | Flags exactos y posible reutilización de un servidor compartido. |

Estos comandos ilustran interfaces documentadas, **no son recetas autorizadas para ejecutar ahora**. El adaptador fija una versión y construye argumentos tipados; no acepta una línea de shell arbitraria.

### 3.3 Elección v1

Integrar un `NativeHeadlessBackend` con el propietario de procesos ya existente en Aether:

- Sin nuevo emulador de terminal.
- Sin un segundo gestor monolítico.
- Sin incorporar otro asistente que compita por decisiones y permisos.
- Sin sustituir el radar ni el verificador.

Si extender mínimamente el host existente exige una reescritura amplia, P4-3 se detiene y presenta esa ampliación de alcance. No se disfraza una plataforma nueva como “adaptador”.

---

## 4. Contrato `DispatchBackend`

### 4.1 Abstracción Rust

Interfaz conceptual; los tipos auxiliares deben definirse durante P4-3:

```rust
pub trait DispatchBackend: Send + Sync {
    fn capabilities(&self) -> BackendCapabilities;

    // Solo lectura: versión, disponibilidad y restricciones.
    fn preflight(
        &self,
        request: &DispatchRequest,
    ) -> Result<DispatchPlan, DispatchError>;

    // AuthorizedRun solo lo construye la capa de política de Rust.
    fn start(
        &self,
        run: AuthorizedRun,
    ) -> Result<RunHandle, DispatchError>;

    fn inspect(
        &self,
        run: &RunHandle,
    ) -> Result<RunState, DispatchError>;

    fn events(
        &self,
        run: &RunHandle,
        cursor: EventCursor,
    ) -> Result<EventPage, DispatchError>;

    fn cancel(
        &self,
        request: AuthorizedCancellation,
    ) -> Result<CancelOutcome, DispatchError>;
}
```

Las llamadas se ejecutan fuera del hilo de UI y tienen límites explícitos.

### 4.2 Responsabilidades

**Aether conserva:**

- Política y consentimiento.
- Registro de intención y auditoría.
- Propiedad del worktree.
- Presupuesto.
- Verificación independiente.
- Interpretación del resultado.

**El backend aporta:**

- Lanzamiento concreto.
- Identidad estable de ejecución.
- Estado y eventos.
- Cancelación acotada.
- Evidencia de sus capacidades.

Un backend no puede aprobar su propia ejecución ni generar un recibo verde.

### 4.3 Plan aprobado

El consentimiento queda vinculado a:

```text
run_id
backend + versión
harness + modelo/perfil efectivo
repositorio + base_commit
worktree destino
alcance de escritura
presupuesto y límites
comando de verificación aprobado
huella del plan + expiración
```

Cambiar cualquiera de esos elementos relevantes invalida el plan aprobado.

“Un clic” significa aprobar ese plan visible. No significa saltarse permisos nativos del harness, autorizaciones de proveedor ni controles de acciones peligrosas.

### 4.4 Idempotencia y recuperación

Estados mínimos:

```text
planned → awaiting_approval → starting → running
                                  │          │
                                  ▼          ▼
                           reconciliation   exited
                                             │
                                             ▼
                                  verification_pending
                                             │
                          verified | failed | unavailable
```

- Registrar intención antes de lanzar.
- Repetir el clic con el mismo identificador no crea otra ejecución.
- Si el backend pudo arrancar pero se perdió la respuesta, reconciliar por identidad.
- Si no se puede determinar qué ocurrió, mostrar estado desconocido y no relanzar.
- Un identificador de conversación del proveedor no demuestra idempotencia de lanzamiento.

No se promete “exactamente una vez” frente a un backend que no ofrece evidencia suficiente.

### 4.5 Intervención supervisada sobre sesiones externas zombis

Aether observa sesiones iniciadas fuera de su propio host (transcripciones CLI de Claude Code, Codex, Pi, etc.). Cuando una sesión externa queda colgada (espera indefinida en llamada a herramienta, timeout de latido o proceso zombi acumulando CPU sin avanzar):

1. **Detección sin intrusión:** Aether identifica la transcripción colgada y resuelve su PID de Windows asociado (vía socket de control, daemon status o inspección acotada de procesos del harness).
2. **Prohibición de terminación autónoma:** Aether **nunca** mata un proceso externo de forma automática ni silenciosa.
3. **Propuesta supervisada con aviso claro:** Aether emite una propuesta de acción visible en el chat o en la barra de control:
   - Identidad del agente y ID de sesión.
   - PID exacto y ruta del ejecutable en Windows.
   - Diagnóstico claro (ej. *«Sesión colgada desde hace 3 horas esperando herramienta X, proceso PID 13448 acumulando CPU»*).
   - Botón explícito: `«Terminar proceso huérfano»`.
4. **Verificación en Rust antes de matar:** Al recibir el clic de autorización:
   - Rust valida que el PID sigue existiendo y que su línea de comandos/ejecutable corresponde inequívocamente al harness del agente (previniendo terminar un proceso reciclado del sistema operativo).
   - Si el proceso ya murió o el PID fue reutilizado por otra aplicación, la acción falla cerrada con aviso inmediato.
   - Si es válido, emite la terminación del árbol de procesos y actualiza el estado de la sesión a `stopped`.
   - Toda intervención queda registrada en `action_audit_log`.

---

## 5. Windows, worktrees y secretos

### 5.1 Job Objects: contención de ciclo de vida

El propietario del Job debe ser el host residente, no el WebView.

Para un backend que crea procesos directamente:

1. Crear Job por ejecución con `KILL_ON_JOB_CLOSE`.
2. Crear el proceso suspendido.
3. Asignarlo al Job.
4. Si la asignación falla, terminarlo sin reanudar.
5. Reanudar solo después de establecer la contención.
6. Cancelar el Job completo cuando corresponda.

No habilitar breakaway para los procesos de la tarea. Los nietos se incluyen en la prueba real, no se infiere su terminación del PID principal.

**Herdr:** el uso de WMI observado en su capa Windows puede sacar al demonio del Job del cliente. Esto puede servir para persistencia, pero impide asumir que el Job de Aether contiene sus tareas. La ausencia de creación de Jobs en un archivo no demuestra ausencia global; falta probar el contrato completo por ejecución.

Un backend con servidor compartido o procesos fuera del Job queda excluido del recorrido certificado hasta demostrar cancelación y pertenencia inequívocas.

### 5.2 Persistencia y cierre

Se conserva la semántica del Paso 1:

- Minimizar u ocultar: Aether sigue residente y puede verificar.
- Cerrar o fallar la UI: la ejecución permanece en el host.
- Salir de Aether: no matar terminales ajenas.
- Si el coordinador de verificación ya no está activo, registrar «verificación pendiente» y reconciliar al volver.

La supervivencia del proceso no implica supervivencia tras reiniciar Windows. Tampoco autoriza mantener procesos huérfanos sin inventario.

### 5.3 Worktree propio

El worktree:

- Parte de un commit explícito.
- Tiene identificador y registro de propiedad de Aether.
- No incorpora silenciosamente cambios sin commit del usuario.
- No altera ni limpia el checkout de otra sesión.
- Se crea mediante argumentos separados, sin shell libre.
- No se elimina mientras contenga trabajo no entregado o de propiedad ambigua.

No hay `git clean`, `reset --hard`, merge o eliminación forzada automática.

**Worktree ≠ sandbox:** separa cambios de desarrollo, pero comparte permisos del usuario y parte de los metadatos Git.

### 5.4 Qué garantiza S5 y qué no

Se distinguen tres fronteras:

| Frontera | Garantía exigida |
|---|---|
| Chat y consultas Aether | Lista dorada, redacción y campos permitidos antes de toda salida. |
| Entorno de lanzamiento | Lista positiva mínima; ninguna credencial heredada por accidente; secretos nunca en argumentos o auditoría. |
| Código ejecutado por una CLI | Sus permisos reales deben declararse y probarse; Job y worktree no bloquean lectura de archivos. |

La autenticación del harness debe resolverse por un mecanismo aprobado y específico. Las credenciales de Aether no se heredan automáticamente, y el verificador nunca recibe las credenciales del ejecutor.

**Límite vinculante:** no prometer que una CLI ejecutada con el usuario puede acceder al repositorio pero jamás leer sus archivos privados sin una frontera de seguridad que lo imponga. Si ese aislamiento es requisito de una ruta, la ruta permanece deshabilitada hasta demostrarlo.

La v1 conserva la garantía de S5 sobre las lecturas y salidas de Aether y declara honestamente el alcance de ejecución externa. No rebaja esa distinción para conseguir un resultado verde.

---

## 6. Tareas técnicas secuenciales

Los archivos nuevos indicados son propuestas. Las superficies existentes se reconciliarán con el worktree aprobado antes de escribir.

### P4-1 · Chat contextual con evidencia verificable

`Risk: 2, 3` · Depende: Puerta 3

- **Objetivo.** Responder historial de cambios, último fallo y recibos mediante consultas tipadas y referencias verificables.
- **Superficie.**
  - Nuevos: `src-tauri/src/aether/evidence.rs`, `src-tauri/src/aether/evidence/tests.rs`.
  - `src-tauri/src/aether.rs`, `src-tauri/src/aether/tests.rs`.
  - `src-tauri/src/persistence.rs`, únicamente registro de consultas/módulo.
  - Nuevo: `src-tauri/src/persistence/evidence.rs`.
  - `docs/aether-refocused-roadmap.md`, `odd/tasks/aether-refocused.md`.
- **Aceptación TDD.**
  - `cargo test --manifest-path src-tauri/Cargo.toml aether::evidence`
  - `cargo test --manifest-path src-tauri/Cargo.toml persistence::evidence`
  - Fixture con dos proyectos y sesiones homónimas: ninguna mezcla de evidencia.
  - Ausencia de causa → texto exacto «No observado».
  - Digest parcial → no afirmar ausencia de fallos.
  - Recibo de otra huella → histórico, nunca actual.
  - Entrada SQL maliciosa → rechazo o parámetro literal, sin cambios en tablas.
  - Claves sembradas → ausentes del payload al modelo, respuesta, auditoría y persistencia.
  - Referencia inventada → respuesta descartada.
  - Caso existente de `verification_status` permanece compatible.
- **Riesgos.** Inyección desde registros, uniones incorrectas y fuga a través de payloads históricos. No ampliar accesos de disco para compensar datos ausentes.

### P4-2 · Clasificador y recomendador en sombra

`Risk: 2` · Depende: P4-1

- **Objetivo.** Clasificar esfuerzo/riesgo y recomendar una ruta explicable sin provocar ejecución.
- **Superficie.**
  - Nuevos: `src-tauri/src/aether/routing.rs`, `src-tauri/src/aether/routing/tests.rs`.
  - Nuevos: `src-tauri/tests/fixtures/routing/**`.
  - `src-tauri/src/aether.rs`, `src-tauri/src/aether/tests.rs`.
  - Nuevo: `docs/aether-routing-policy.md`.
- **Aceptación TDD.**
  - `cargo test --manifest-path src-tauri/Cargo.toml aether::routing`
  - Una prueba por límite de clasificación y regla de elegibilidad.
  - Coste, modelo o cuota ausentes → incertidumbre, nunca cero/gratis.
  - Proveedor Claude dentro de Gentle Shell → identidad del harness preservada.
  - Perfil histórico desconocido → no inferirlo por fecha.
  - Riesgo alto con diff pequeño → riesgo alto.
  - Backend falso que falla si recibe `start`: toda recomendación debe pasar sin invocarlo.
  - Cero cambios en perfiles, worktrees y permisos.
- **Riesgos.** Recomendar rutas incompatibles, convertir poca evidencia en confianza y confundir economía con seguridad. El corpus reservado no se usa para ajustar pesos.

### P4-3 · `DispatchBackend` y PoC headless acotada

`Risk: 2, 3, 4, 5` · Depende: P4-2 y autorización de la PoC

- **Objetivo.** Ejecutar un único plan aprobado mediante un adaptador headless, reutilizando el host existente y un worktree propio.
- **Superficie.**
  - Nuevos: `src-tauri/src/aether/dispatch.rs`, `src-tauri/src/aether/dispatch/**`.
  - `src-tauri/src/terminal/client.rs`, `protocol.rs`, `win.rs`: solo integración necesaria y guardas.
  - `src-tauri/src/assistant/actions.rs`: reutilizar la autorización existente.
  - `src-tauri/src/lib.rs`: registro y propiedad de recursos.
  - Nuevo: `src-tauri/src/persistence/dispatch.rs`.
  - `src-tauri/src/persistence.rs`: módulo y migración aditiva revisada.
  - Nuevos: `src-tauri/tests/dispatch_fake_agent.rs`, `src-tauri/tests/fixtures/dispatch/**`.
- **Aceptación TDD.**
  - `cargo test --manifest-path src-tauri/Cargo.toml aether::dispatch`
  - `cargo test --manifest-path src-tauri/Cargo.toml --test dispatch_fake_agent`
  - Sin aprobación, aprobación vencida o plan modificado → ningún proceso.
  - Doble clic → un único lanzamiento.
  - Respuesta perdida tras posible arranque → reconciliación, no repetición.
  - Fallo de asignación al Job → el ejecutable no alcanza su primera acción.
  - Cancelación/timeout → hijo y nieto terminados.
  - Intervención supervisada de sesión externa colgada → propuesta tipada, autorización unívoca, validación de PID/ejecutable en Rust y registro en auditoría; rechazo si el PID fue reciclado.
  - Parámetros con espacios, Unicode y metacaracteres permanecen argumentos, no comandos.
  - Checkout principal e índice ajeno sin cambios.
  - Salida de proceso exitosa → `verification_pending`, nunca verde.
- **Riesgos.** Escapes de proceso, comandos inyectados, carreras y dependencias externas. Un backend que no supera estos casos no recibe fallback menos seguro.

### P4-4 · Panel contextual residente

`Risk: 2, 3, 4` · Depende: P4-3

- **Objetivo.** Conectar el panel existente con evidencias, recomendaciones, aprobación y recibos, reutilizando la bandeja del Paso 1.
- **Superficie.**
  - `ui/aether.js`, `ui/aether.test.cjs`.
  - Nuevos: `ui/aether-context.js`, `ui/aether-context.test.cjs`.
  - `ui/index.html`, `ui/style.css`: integración mínima en el panel existente.
  - `src-tauri/src/lib.rs`: comandos tipados.
  - `src-tauri/src/tray.rs`: solo abrir/enfocar el panel existente.
- **Aceptación TDD.**
  - `node --test ui/aether-context.test.cjs ui/aether.test.cjs`
  - Evidencia y cobertura visibles; referencias navegables.
  - Etiqueta persistente «Recomendación · no ejecutada».
  - Aprobación muestra ruta, worktree, alcance, presupuesto y check.
  - Cambio del plan invalida el botón anterior.
  - Doble clic no duplica la solicitud.
  - Texto malicioso se muestra como texto.
  - Reabrir desde bandeja recupera estado del backend, no lo reconstruye de una burbuja de chat.
  - Estados de verificación parciales o no disponibles no usan presentación verde.
  - Sin nuevos permisos WebView ni un cuarto tipo de notificación.
- **Riesgos.** Autoridad accidental desde UI, estados obsoletos e inyección. Los controles definitivos permanecen en Rust.

### P4-5 · Contención, secretos y no-regresión

`Risk: 2, 3, 4, 5` · Depende: P4-4

- **Objetivo.** Validar el recorrido completo con procesos reales sintéticos, Windows nativo y una ejecución real expresamente autorizada.
- **Superficie.**
  - Nuevo: `src-tauri/tests/dispatch_security.rs`.
  - `src-tauri/tests/fixtures/dispatch/**`.
  - Nuevo: `scripts/smoke-contextual-dispatch.ps1`.
  - `ui/security-config.test.cjs`, tests de integración UI.
  - `docs/aether-dispatch-backends.md`.
  - `odd/tasks/aether-refocused.md`.
  - Correcciones de producción: solo en superficies P4-1..P4-4 y vinculadas a fallos confirmados.
- **Aceptación TDD.**
  - `cargo test --manifest-path src-tauri/Cargo.toml --test dispatch_security`
  - `powershell -File scripts/smoke-contextual-dispatch.ps1`
  - `npm test` y suite Rust completa.
  - Prueba dorada de P3-5 sin entradas eliminadas.
  - Secretos sintéticos ausentes de DB, WAL, logs, salida al modelo y notificaciones.
  - Cierre de ventana, caída de UI, cancelación y reinicio del cliente con resultados diferenciados.
  - Proceso ajeno al run permanece vivo al cancelar.
  - Timeout mata descendientes propios.
  - Entradas de verificación modificadas → `NoEjecutado`, conservando el control del Paso 2.
  - Evidencia parcial → no verde.
  - Verificador independiente revisa seguridad y atribución.
- **Riesgos.** Un falso ejecutor no prueba compatibilidad del harness real; una prueba local no certifica Windows 10 y 11. Pruebas reales y disponibilidad se registran por separado.

**Disciplina TDD común:** observar RED antes de implementar cada regla; después GREEN y comprobaciones de compatibilidad. Los rechazos verifican salida, estado y ausencia de efectos no autorizados; una auditoría de rechazo permitida no se confunde con una mutación de la tarea.

---

## 7. Puerta 4 — Criterios objetivos

### G4-A · Chat fundamentado

Corpus sintético versionado de al menos 40 consultas:

- Historial por agente/proyecto.
- Último fallo.
- Recibos.
- Ausencia de datos.
- Cobertura parcial.
- Colisiones de identidad.
- Inyección y secretos.

**Salida exigida:**

- 100 % de los hechos renderizados corresponden a evidencia del alcance correcto.
- 100 % de los casos sin datos usan «No observado» o el estado específico de cobertura.
- Ninguna referencia inexistente.
- Ningún secreto sintético en los destinos inspeccionados.
- Una explicación causal no sustentada impide cerrar la puerta.

### G4-B · Recomendador evaluado

Conjunto reservado de al menos 60 intenciones, separado del conjunto de ajuste.

Cada caso define:

- Clase de esfuerzo/riesgo esperada.
- Rutas admisibles.
- Rutas prohibidas.
- Evidencia faltante.
- Cuándo corresponde abstenerse.

**Umbrales propuestos de aceptación:**

- 100 % de exclusiones de seguridad respetadas.
- ≥ 90 % de recomendaciones dentro del conjunto admisible.
- 100 % de casos sin rutas elegibles terminan en abstención.
- Reporte por clase, no solo promedio global.
- Cero lanzamientos durante la evaluación en sombra.

Estos umbrales miden conformidad con una política revisada, **no prueban que se haya elegido el modelo empíricamente óptimo**. Las afirmaciones de ahorro o superioridad requieren benchmarks pareados posteriores.

### G4-C · Backend Windows admitido

Para una versión fijada del backend y del harness:

- Pruebas reales en Windows 10 y Windows 11, registrando build y arquitectura.
- Job por ejecución y descendientes comprobados.
- Cancelación sin afectar procesos ajenos.
- Entorno mínimo comprobado.
- Sin lectura de secretos por las herramientas de Aether.
- Restricciones de la CLI externa declaradas.
- Sin cambios en perfiles globales ni checkout ajeno.
- Recuperación de estado tras cierre de UI.
- Fallo cerrado cuando la contención no puede establecerse.

Si falta una plataforma, se registra `Unavailable` y no se declara compatibilidad con ella. Reducir la matriz soportada requiere una decisión explícita.

### G4-D · Un clic → ejecución → recibo auténtico

Sobre un repositorio de prueba y con autorización real:

1. Mostrar recomendación.
2. Mostrar plan completo.
3. El usuario aprueba mediante un clic.
4. Crear un worktree propio desde una base fijada.
5. Ejecutar un harness real admitido.
6. Detectar su finalización y estabilizar el candidato.
7. Solicitar inmediatamente `verify-any-session`, respetando debounce, cola y reglas del Paso 2.
8. Obtener un recibo verde vinculado a ese candidato.
9. Mostrarlo y conservar su referencia en el tracker.

**“Inmediatamente” significa iniciar el flujo de verificación sin una acción manual adicional, no fabricar un recibo antes de ejecutar el check.**

Debe pasar también el recorrido negativo:

- El agente termina con exit 0, pero el check falla → recibo rojo.
- Modifica las entradas de verificación → `NoEjecutado`.
- El candidato cambia durante el check → cancelar/invalidate conforme al Paso 2.
- Falta cobertura, snapshot o dependencias → parcial/no disponible, nunca verde.

No se repite una ejecución hasta “conseguir verde” sin conservar y explicar los fallos anteriores.

### G4-E · Cierre de v1.0

- Puertas 0–3 conservadas y reconciliadas.
- P4-1..P4-5 completas.
- Suites y humo aplicables satisfactorios.
- Ningún bloqueo de seguridad abierto.
- Toda prueba omitida o no disponible documentada; ninguna sustituida por una afirmación.
- Backend, versiones, licencia y limitaciones documentados.
- Usuario aprueba el cierre.
- Push, PR, publicación y actualización de escritorio siguen sus autorizaciones separadas.

---

## 8. Integración documental y dependencias

Al incorporar este capítulo al roadmap:

1. Cambiar «Cuatro Pasos» por «Cinco Pasos, numerados 0–4».
2. Extender el orden estricto de ejecución a `Paso 0 → 4`.
3. Enlazar S2/S5 con P4-1..P4-5.
4. Registrar la reapertura **limitada** de headless/worktree, sin descongelar F0–F3 completos.
5. Añadir:

```text
Puerta 3
  → P4-1
  → P4-2
  → P4-3
  → P4-4
  → P4-5
  → Puerta 4
```

6. Actualizar el cierre de v1.0 sin alterar evidencias históricas ni permisos previos.

---

## 9. Fuentes y límites del estudio

Fuentes primarias utilizadas para la viabilidad:

- [Herdr](https://github.com/herdrdev/herdr).
- [Herdr: arranque Windows, referencia `ca1af383`](https://github.com/herdrdev/herdr/blob/ca1af383/src/platform/windows.rs).
- [Microsoft: Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects).
- [Microsoft: AssignProcessToJobObject](https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-assignprocesstojobobject).
- [Dodaios](https://github.com/Dodaios/Dodaios).
- [RunMaestro/Maestro](https://github.com/RunMaestro/Maestro).
- [Vibe Kanban](https://github.com/BloopAI/vibe-kanban).
- [Claude Code: headless](https://code.claude.com/docs/en/headless).
- [Codex: ejecución no interactiva](https://developers.openai.com/codex/noninteractive).
- [Antigravity: headless CLI](https://antigravity.google/docs/cli/headless/).
- [OpenCode](https://opencode.ai/docs/).

**Límites:** no se instalaron despachadores, no se lanzaron agentes reales y no se ejecutaron pruebas Windows en esta investigación. Las licencias y capacidades deberán fijarse a las versiones seleccionadas durante P4-3.

## Cierre

**Decisión recomendada:** integrar una CLI headless mediante una abstracción pequeña sobre el host existente; mantener Herdr, Dodaios y Maestro como alternativas condicionadas, y adoptar de Vibe Kanban el patrón de worktree por intento.

**Éxito:** Aether explica lo observado, reconoce lo desconocido, recomienda sin actuar y verifica sin concederse a sí mismo un aprobado.

**Siguiente paso:** incorporar esta propuesta al roadmap del worktree autorizado y reconciliar los contratos reales de las Puertas 2 y 3 antes de abrir P4-1.
