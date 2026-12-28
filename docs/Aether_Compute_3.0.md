# Aether Compute 3.0 · Plataforma personal de cómputo distribuido

**Propuesta para decidir · 27 de diciembre de 2026 · Sin autorización de ejecución.** La decisión inmediata es si merece la pena medir el coste y el resultado de compilar fuera, no si se aprueban las 43 unidades. Este documento no cambia Aether, no contrata recursos y no concede permisos.

> **De dónde sale esta versión.** Recuperé los originales de las secciones 1–30, el resumen, diez referencias técnicas y los anexos A–C. Completé las dos referencias que no estaban separadas, concilié los cambios de la revisión y reuní las piezas en este archivo. [El anexo C](#anexo-c) distingue el material recuperado de la edición de cierre y detalla los seis problemas graves. La versión 2.2 se conserva aparte.
>
> **Alcance de la evidencia.** Las rutas, líneas, medidas y consultas externas heredadas corresponden al estudio sobre `a75488a6`, no a una nueva ejecución. El cierre contrasta los cambios hasta `156275cf` con material local. Los enlaces y precios son referencias históricas: antes de gastar habría que confirmar tarifa, región, cuenta y condiciones. No se consultó internet ni se probaron proveedores en este cierre.

[Índice](#indice) · [Costes](#s13) · [Ejemplos](#s25) · [Fases](#s26) · [Preguntas](#s30) · [Cobertura](#anexo-a) · [Recuperación y revisión](#anexo-c)

## Resumen para decidir

**Conclusión.** La visión es viable si Aether se limita a dirigir: lanzar, limitar, vigilar, recoger y comparar trabajos que ejecutan herramientas ya existentes. El agente deja de ser el centro y pasa a ser una de las clases de trabajo, junto con compilar, probar, entrenar o procesar datos. Los objetivos originales se conservan: ver desde el PC los agentes de otra máquina, lanzarlos allí, darles tareas y apagar el PC.

**La arquitectura en cinco líneas.**

1. Cada trabajo es una **ejecución** aprobada, con código fijado, límites y uno o varios intentos.
2. El primer destino es **GitHub Actions**, donde ya hay flujos para compilar y probar Aether en Windows y Linux sin usar tu PC. No exige ningún servidor.
3. En cada máquina Linux propia hay un programa pequeño, `aether-node`, que se usa por SSH. **No queda ningún servicio de Aether encendido**: systemd sostiene el trabajo y el disco de esa máquina guarda su estado.
4. El PC lleva el registro: máquinas, topes, gasto e historial. Si se apaga, solo continúa lo que otro destino ya aceptó y puede resolver sin nuevas decisiones.
5. Con un solo PC no hay procesos, preguntas ni configuración nuevos.

**Qué obtendrías si se aprueba cada fase.**

| Fase | Al terminarla puedes | Unidades |
|---|---|---|
| 0. Pruebas sin construir | Saber si los cinco CLI funcionan en un servidor y cuánto se gana compilando fuera. Ya podrás abrir desde el PC, por `ssh`, un Aether instalado en el servidor y dejar allí a sus agentes con el PC apagado | 0 |
| 1. Base local | Validar cualquier commit en GitHub e integrar y recuperar misiones con más seguridad | 4 |
| 2A. Compilar en GitHub Actions | Decir «compila esta rama fuera» y recibir el `.exe` con la evidencia de pruebas, o los errores | 4 |
| 2B. Compilar en tus máquinas | Hacer lo mismo en un servidor propio, también con cambios sin confirmar | 9 |
| 3. Ver y manejar agentes remotos | Abrir desde la lista del PC la terminal de un agente que vive en otra máquina | 4 |
| 4. Lanzar allí y apagar el PC | Dejar agentes, series y trabajos nocturnos en tus máquinas, con aviso al terminar | 5 |
| 5. Alquilar | Usar Hugging Face Jobs, y Google si hace falta, con topes, hora de fin y barrido de olvidos | 5 |
| 6. Datos y GPU | Entrenar con puntos de control, comparar y continuar en otra GPU | 7 |
| 7. Automatización | Que un guion o un agente encadene trabajos dentro de un límite; flujos declarativos solo si hacen falta | 5 |
| 8. Amplitud | Servicios, más nubes, Windows y macOS propios, conversación nativa… | Cada pieza, con su condición |

**Tamaño.** Los rangos son una estimación por tamaño de unidad, no una medida. El primer resultado útil (fase 1 y tramo 2A) son 8 unidades y entre 3.500 y 12.300 líneas cambiadas. La **primera versión funcional** (fases 1 a 4) son 26 unidades y entre 15.800 y 50.700. Las fases 1 a 7 suman 43 unidades y entre 25.500 y 82.600. La base estudiada tenía unas 408.000 líneas de Rust. La revisión adelantó el primer resultado y, a la vez, aumentó el total: varias piezas estaban calculadas por debajo de su coste.

**Plazos.** No se dan fechas, porque lo que limita el ritmo es validar cada unidad en otra máquina y esa duración aún no se ha medido. Sí hay esperas conocidas: dos semanas en la prueba E3, dos semanas de uso al cerrar la fase 1, que pueden coincidir con ellas, y un mes de uso después de la fase 4.

**Lo que conviene saber antes de decidir.**

| Idea | Respuesta |
|---|---|
| «La máquina más potente» para compilar | No basta con potencia: el `.exe` se prueba en Windows, y una parte de la compilación de Aether avanza casi en serie. Lo que se gana es liberar 16 GB de memoria, no esperar turno y validar varias ramas a la vez |
| Control absoluto del gasto | Depende del proveedor. Con saldo prepagado y sin recarga automática, como en Hugging Face y RunPod, el saldo es un tope real. En Google se garantiza el tiempo máximo de máquina, no el importe de la factura |
| Mover un agente o un entrenamiento en marcha | Un proceso vivo no se traslada. Se cierra, se guarda y continúa otro intento. Sin punto de control, un entrenamiento empieza de cero |
| Ahorrar dinero usando máquinas de pago | Casi nunca: se ahorra tiempo y se libera el PC. Un servidor de nube siempre encendido cuesta cada mes aunque no trabaje (sección 22) |
| Diez máquinas como una sola | Son diez máquinas con una lista común. Unirlas para un mismo entrenamiento doméstico sería más lento que una GPU mayor |
| Agentes limitados por Aether | Los límites se cumplen a través de Aether. Un agente con terminal puede hacer todo lo que permita su cuenta del sistema; por eso los agentes y las compilaciones usan cuentas distintas |
| Privacidad en un mercado de GPU barata | No existe: el dueño del equipo puede leer lo que ejecutas |
| Un motor de flujos propio, adaptadores para cinco nubes, escalado y relevo automáticos | Complejidad sin uso actual. Cada uno tiene una condición que lo abre |

**Recomendación.** Considerar primero E0, la prueba de GitHub Actions con un commit ya publicado, y autorizar por separado cada prueba útil de la fase 0. Si no hay una rama apta, publicarla sería otra decisión. No se presupone acceso a GitHub ni al servidor. Si dos semanas de GitHub Actions, un Aether abierto por `ssh` y las herramientas de Claude y Codex cubren lo que necesitas, construir la fase 1 y parar ahí. Si no, seguir con el tramo 2A, que es tu prioridad, tiene valor por sí solo y no exige comprar ni alquilar nada.

**Qué necesito de ti para empezar.** Para E0 bastan la situación del repositorio (P15), una referencia apta y el permiso específico de T23.2. Para el conjunto de la fase 0, las ocho preguntas de la sección 30.1 son: qué equipos tienes, si has usado la prueba de Google, si el repositorio es público o privado, si aceptas sesiones de tus CLI en un servidor, qué cuentas trabajarán allí, si autorizas una medida en tu PC, qué validará el código y qué resultado de la prueba E3 te bastaría.

## Cómo leer este documento

La **parte I** (secciones 1 a 30) contiene el plan. La **parte II** contiene la referencia técnica para construirlo: los apartados T llevan el número de la sección que completan. No hace falta leer la parte II para decidir.

| Si quieres | Lee |
|---|---|
| Decidir si se hace | Este resumen y las secciones 22, 26 y 30 |
| Entender el diseño | 1, 4, 5, 8 y 21 |
| Ver cómo se usaría | 15, 17, 18, 19 y 25 |
| Comprobar que no falta nada de lo que pediste | Anexo A |
| Construirlo | 5 a 14, 23, 26, 27, 28 y la parte II |
| Saber qué criticó la revisión independiente | Anexo C |

**Cómo se distingue cada cosa.** «Hoy» describe código existente y lleva archivo y línea. «Propuesta» es una decisión de este plan. «Estimación» es un cálculo sin medir. «Sin confirmar» señala lo que nadie ha comprobado. Los precios llevan enlace y fecha. El anexo A clasifica cada capacidad pedida en siete estados: ya existe, estaba en el diseño previo, exige un cambio de arquitectura, entra en la primera versión, llega después, solo se prepara o no conviene.

**Cinco palabras que se repiten.** *Ejecución*: un trabajo aprobado. *Intento*: cada proceso que trata de cumplirlo. *Receta*: el archivo que describe un trabajo. *Nodo*: el programa `aether-node` de una máquina. *Recibo*: el registro de cómo terminó según el ejecutor; su valor depende de quién lo emitió. Los códigos que empiezan por C son las unidades de trabajo de la sección 26; E0 a E5, las pruebas de la fase 0; P1 a P32, las preguntas de la sección 30, y D1 a D26, las decisiones de la sección 28.

<a id="indice"></a>

## Índice

**Parte I · Decidir qué construir**

- [1. Visión general del producto](#s1)
- [2. Análisis de la arquitectura actual de Aether](#s2)
- [3. Diferencias respecto a Aether Compute 2.2](#s3)
- [4. Arquitectura propuesta y diagramas](#s4)
- [5. Componentes y responsabilidades](#s5)
- [6. Contratos e interfaces entre componentes](#s6)
- [7. Modelo de datos](#s7)
- [8. Ciclo de vida de máquinas, agentes y trabajos](#s8)
- [9. Gestión de recursos y planificación](#s9)
- [10. Sincronización de código, datos y artefactos](#s10)
- [11. Gestión de entornos](#s11)
- [12. Estrategia de seguridad](#s12)
- [13. Gestión de costes](#s13)
- [14. Recuperación frente a fallos](#s14)
- [15. Integración con las interfaces actuales de Aether](#s15)
- [16. Compatibilidad con los cinco tipos de agentes](#s16)
- [17. Compilación remota](#s17)
- [18. Machine Learning y cargas GPU](#s18)
- [19. Workflows y automatizaciones](#s19)
- [20. Tecnologías existentes que conviene reutilizar](#s20)
- [21. Alternativas arquitectónicas y sus trade-offs](#s21)
- [22. Riesgos técnicos y operativos](#s22)
- [23. Estrategia de pruebas y validación](#s23)
- [24. Métricas de rendimiento y criterios de éxito](#s24)
- [25. Ejemplos completos de flujos de ejecución](#s25)
- [26. Roadmap de implementación por fases](#s26)
- [27. Dependencias entre fases](#s27)
- [28. Decisiones que debemos tomar ahora para evitar futuras reescrituras](#s28)
- [29. Funcionalidades que conviene posponer deliberadamente](#s29)
- [30. Preguntas abiertas que requieren tu decisión](#s30)

**Parte II · Consultar un contrato o un caso**

- [T6. Detalle de los contratos](#t6)
- [T7. Esquema de la base de datos](#t7)
- [T8. Tablas de estados](#t8)
- [T13. Proveedores y precios](#t13)
- [T14. Tabla de fallos](#t14)
- [T16. Matriz de los cinco agentes](#t16)
- [T17. Detalle de la compilación remota](#t17)
- [T18. Detalle de entrenamiento y GPU](#t18)
- [T19. Formato de los flujos](#t19)
- [T20. Catálogo de tecnologías](#t20)
- [T23. Pruebas de la fase 0 y matriz de cortes](#t23)
- [T25. Recetas y flujos completos de los ejemplos](#t25)

**Anexos · Alcance, antecedentes y revisión**

- [Anexo A. Clasificación de cada capacidad pedida](#anexo-a)
- [Anexo B. Correspondencia con el plan 2.2](#anexo-b)
- [Anexo C. Resultado de la revisión independiente](#anexo-c)

---

# Parte I. El plan

<a id="s1"></a>

## 1. Visión general del producto

Aether Compute convierte a Aether en el centro de control de toda la capacidad de cómputo de una persona: el PC principal, otros equipos, servidores propios y máquinas alquiladas por horas. Desde el chat o la TUI se pide un trabajo; Aether propone dónde ejecutarlo, lo envía, lo vigila, trae solo lo pedido y dice cuánto costó. El PC pasa a ser sobre todo el lugar desde el que se dirige, no el lugar donde todo tiene que caber.

### 1.1 Qué problema resuelve

Hoy todo ocurre en un equipo con 16 GB de memoria. Dos compilaciones simultáneas de Aether ya se interrumpieron por falta de memoria, los agentes esperan turno y apagar el PC detiene el trabajo. El problema no es la falta de máquinas en el mercado, sino que usar otra máquina exige a mano lo que un programa puede hacer siempre igual: llevar el código exacto, preparar las herramientas, no lanzar dos veces, saber si algo sigue vivo, traer el resultado correcto y no dejar una máquina cobrando.

### 1.2 Cinco conceptos que no se mezclan

| Concepto | Pregunta que responde | Ejemplo |
|---|---|---|
| **Trabajo** | ¿Qué hay que ejecutar? | Compilar, probar, entrenar, procesar datos, mantener un servicio |
| **Agente** | ¿Quién razona? | Codex implementando una tarea; es un trabajo que además conversa |
| **Máquina** | ¿Dónde se ejecuta? | El servidor `taller` |
| **Infraestructura** | ¿Quién proporciona la máquina? | Tu casa, Google Cloud, RunPod |
| **Coordinación** | ¿Cuándo, en qué orden y con qué límites? | Cola, flujo, presupuesto, aprobación |

Un agente deja de ser el centro del diseño y pasa a ser una de las clases de trabajo. Los objetivos originales se conservan completos: ver desde el PC los agentes que viven en otra máquina, lanzarlos allí, darles tareas, apagar el PC y continuar allí un trabajo empezado aquí.

### 1.3 Principios

1. **Un núcleo pequeño y herramientas que ya existen.** Aether lanza, limita, vigila, recoge y compara. Compilar, entrenar, copiar 100 GB o buscar hiperparámetros lo hacen cargo, PyTorch, rclone u Optuna.
2. **La máquina que ejecuta guarda la verdad.** El PC puede apagarse, perderse o cambiarse sin que un trabajo entregado se detenga por ello.
3. **Los límites viajan con la petición.** Tiempo, dinero, permisos y máquinas autorizadas se aprueban una vez y se hacen cumplir allí donde se ejecuta.
4. **No se afirma lo que no consta.** Sin contacto, Aether dice «no se sabe». Un precio sin confirmar es «sin precio», no cero.
5. **Quien tiene un solo PC no paga nada por esto.** Ni procesos permanentes, ni preguntas, ni configuración nueva.
6. **Las diferencias entre máquinas se ven.** Diez equipos aparecen en una lista común, pero siguen siendo diez equipos con sistemas, precios, confianza y garantías distintas.
7. **La persona decide lo que no tiene vuelta atrás.** Gastar, sacar datos, integrar código y borrar resultados sin recoger se confirman.

### 1.4 Hasta dónde crece

| Etapa | Qué cambia | Qué no cambia |
|---|---|---|
| Un PC | Se puede compilar en GitHub Actions; los trabajos quedan registrados | Todo lo demás sigue en local |
| Dos equipos | Se añade una máquina por SSH | Recetas, recibos, comandos |
| Tres a diez equipos | Grupos, preferencias y reparto por memoria y procesadores | El formato del trabajo |
| Equipos propios y nube | Proveedores, dinero y hora de fin | El enlace y el nodo |
| GPU | Puntos de control, métricas y almacén de datos | El núcleo: son campos opcionales de cualquier trabajo |
| Decenas de trabajos | Series y guiones que encadenan trabajos; flujos declarativos si hacen falta | La carpeta del intento |
| Varios orígenes de trabajo a la vez | El registro se traslada a una máquina siempre encendida | Las máquinas que ejecutan |

El límite práctico de este diseño es la escala de una persona: hasta unas decenas de máquinas y de trabajos simultáneos (propuesta, sin medir). Para cientos de máquinas, Slurm o Kubernetes son la respuesta correcta y Aether debe poder enviarles trabajos, no imitarlos.

### 1.5 Lo que no pretende ser

No es un Kubernetes propio, ni un sistema de almacenamiento, ni un sustituto de MLflow, ni un lugar donde alojar servicios para el público. Tampoco es un supercomputador formado por equipos distintos: un entrenamiento repartido entre un notebook, un PC y una nube sería más lento que una sola GPU adecuada.

[Volver al índice](#indice)

---

<a id="s2"></a>

## 2. Análisis de la arquitectura actual de Aether

**Nota de cierre · base de entrega `156275cf`.** El estudio que sigue describe `a75488a6`. Entre ambos hay cambios en 21 archivos, concentrados en sesiones, herramientas Git y TUI. Antes de implementar las secciones 15–16 hay que volver a ubicar esos puntos de entrada. No cambian en ese intervalo el envío a GitHub, el planificador de verificación ni sus recibos. En concreto, `src-tauri/src/aether/cloud/github.rs:159-168` envía rama, SHA, lote e intento y recoge un identificador de ejecución. Eso no proporciona por sí solo una cola duradera para trabajos arbitrarios. Tampoco deben confundirse la cola de verificación en memoria (`src-tauri/src/verify/scheduler.rs:18-26`) y el semáforo de compilaciones que se mantiene sin cambios.

Tres procesos de Aether siguen vivos al cerrar la ventana; el que decide el paso siguiente termina con ella. Dos flujos de GitHub ya compilan y prueban Aether en Windows y Linux: falta dirigirlos desde Aether y admitir otras máquinas. Casi todo se puede reutilizar tras corregir los defectos de la sección 2.5.

**Términos.** La TUI es la interfaz de Aether en la terminal. Los cinco CLI son Claude Code, Codex, Antigravity, Gentle Shell y OpenCode. Una misión es una tarea asignada a un agente, normalmente con rama y carpeta propias; una cadena une varias. Los códigos C2, C3… son unidades de la sección 26.

### 2.1 Procesos que existen y quién es dueño de qué

```
aether-tui ──TCP 127.0.0.1──► host de terminales ──► CLI interactivos
(interfaz y motor)                                        │ registros y eventos
    ├──► motor nocturno ──► CLI por turnos                ▼
    ├──► radar_memory.db ◄──────────────────────────  observador
    └──► GitHub Actions (piloto sin validar)
```

| Proceso | De qué es dueño | Al cerrar la ventana |
|---|---|---|
| `aether-tui` | Chat, misiones, vigilancia, cadenas y avisos | Termina. Al volver, las cadenas en curso quedan en pausa (`src-tauri/src/aether.rs:2419-2424`) |
| Host de terminales | Las terminales y sus CLI; solo admite conexiones locales con token (`src-tauri/src/terminal/host.rs:1-6`) | Sigue. Sale tras 60 segundos sin uso (`src-tauri/src/terminal/host.rs:27`) |
| Observador | Actividad, eventos y cuotas (`src-tauri/src/observer/headless.rs:3-6`) | Sigue |
| Motor nocturno | Una cola de turnos (`src-tauri/src/aether/workbench/night/daemon.rs:171-208`) | Sigue hasta vaciarla |

### 2.2 Qué sobrevive y qué no

- **Sobreviven a la ventana** los agentes en terminal, el registro de su actividad y la cola nocturna.
- **No sobreviven a la ventana** la entrega de la primera tarea (`src-tauri/src/aether.rs:5803-5830`) ni la vigilancia que avisa de que un agente acabó (`src-tauri/src/aether/dispatch/watch.rs:1-3`).
- **No sobrevive al apagado del PC** nada local. Solo sigue lo ya enviado a GitHub.

Para apagar el PC, otra máquina debe ser responsable del plan (sección 4.3); ver su terminal no basta.

### 2.3 Lo que ya sirve para trabajar fuera

| Pieza | Qué aporta | Qué le falta |
|---|---|---|
| `ci.yml` y `release.yml` | **Funcionan hoy.** El primero prueba cada pull request en Windows y Linux (`.github/workflows/ci.yml:3-6`). El segundo, lanzado a mano sin publicar, prueba en Windows y entrega los ejecutables de los dos sistemas (`.github/workflows/release.yml:4-12`) | Lanzarlos y recogerlos desde Aether |
| Piloto | Lanza comprobaciones en GitHub desde Aether con un flujo propio (`src-tauri/src/aether/cloud/github.rs:8`) y acepta solo los archivos aprobados (`src-tauri/src/aether/cloud/evidence.rs:89-91`) | **Es lo único sin validar** (`docs/cloud-integration.md:3`). Exige ramas publicadas (`src-tauri/src/aether/cloud/github.rs:150-157`) |
| Lectura de fallos de GitHub | Trae el registro recortado, sin secretos y marcado como no fiable (`src-tauri/src/aether/github_ci.rs:1-6`) | Entregarlo al agente |
| `aether-worktrees` | Recibo por commit (`crates/aether-worktrees/src/verify.rs:203-206`) y cola de compilaciones, en la que unos lanzadores ponen el `cargo` o el `npm` de cada agente (`crates/aether-worktrees/src/shim.rs:32`) | Salidas declaradas y memoria máxima |
| `target` compartido | Reutiliza lo compilado entre copias (`src-tauri/src/terminal/host.rs:124-134`). `sccache` no se activa solo en Windows (`scripts/verify.mjs:116`) | Existir fuera del PC |
| Host de terminales | Un cliente puede unirse sin arrancar otro (`src-tauri/src/terminal/client.rs:166-169`) | Distinguir máquinas |
| Observador | Funciona sin interfaz y numera sus eventos (`src-tauri/src/observer/api.rs:15-26`) | Más de una conexión |
| Motor nocturno | Turnos sin terminal para cuatro CLI (`src-tauri/src/aether/workbench/night/drivers.rs:107-136`) | OpenCode y usos diurnos |

### 2.4 Caminos de lanzamiento y dependencias locales

«Ejecutar en», el campo que elegirá la máquina, debe llegar a todos los caminos que lanzan agentes:

- **Chat:** una propuesta abre la pantalla de selección (`src-tauri/src/aether/dispatch/tools.rs:897-898`); una orden escrita puede lanzar sin ella (`:906`).
- **Cadenas:** lanzan desde su coordinador (`src-tauri/src/aether/pipeline/coordinator.rs:333-334`).
- **Noche:** inicia el CLI sin el host de terminales (`src-tauri/src/aether/workbench/night/daemon.rs:196`).

Los dos primeros pasan por un punto que exige una carpeta de este PC (`src-tauri/src/assistant/actions.rs:1163-1167`); allí se comprobará el destino, y la noche lo hará aparte. Otras dos piezas son locales: la revisión de cambios (`src-tauri/src/aether/dispatch/integrate.rs:262`) y el puente web (`src-tauri/src/aether.rs:748`).

### 2.5 Defectos presentes que condicionan el diseño

| Defecto | Evidencia | Unidad que lo corrige |
|---|---|---|
| Las misiones de Claude Code, Codex y OpenCode exigen un host de la misma compilación. En las dos primeras el rechazo llega tarde: Aether borra la copia de trabajo, pero se pierde tiempo | `src-tauri/src/terminal/client.rs:278-280`, `:471`; `src-tauri/src/aether/dispatch/tools.rs:952-963`, `:1002-1014` | C2, host por capacidades |
| `host.json`, que contiene el token, se escribe sin fijar permisos, y la clave del puente de herramientas viaja en los argumentos | `src-tauri/src/terminal/protocol.rs:108-116`; `src-tauri/src/aether/mcp_bridge.rs:123-129` | C2 |
| Los CLI heredan el entorno del PC salvo unas pocas claves | `src-tauri/src/terminal/host.rs:108-122` | C2 retira más claves; C21, los cinco CLI, trae la lista estricta en remoto |
| `/merge` puede sobrescribir un archivo ignorado. La integración por lotes ya lo impide | `src-tauri/src/aether/dispatch/integrate.rs:274`, `:313`; `crates/aether-worktrees/src/integrate.rs:880` | C3, `/merge` seguro |
| La misión se guarda después de lanzar el agente y el error se descarta. Un corte conserva la terminal y la auditoría, pero no la tarea. Además, otra ventana pausa las cadenas aunque alguien las atienda | `src-tauri/src/aether/dispatch/tools.rs:1030-1034`; `src-tauri/src/persistence/pipelines.rs:213-217` | C4, misión guardada antes |
| Ningún flujo ejecuta la batería completa en ambos sistemas para un commit elegido, ni fija la versión de Rust | `.github/workflows/release.yml:94`; `.github/workflows/ci.yml:34` | C1, validación en GitHub |
| Fuera de Windows, cancelar solo termina el proceso directo; la hora límite usa un reloj que puede cambiar | `crates/aether-worktrees/src/verify.rs:545-558`; `src-tauri/src/aether/workbench/night/engine.rs:246` | C9, supervisor |
| No existe un permiso por proyecto para enviar código o datos a otra máquina | Sin código que citar; `cloud_git_only` limita la ejecución local y no cambia (`src-tauri/src/persistence/cloud.rs:61-76`) | C12, permisos denegados por defecto |
| La noche busca la causa de un fallo por palabras | `src-tauri/src/aether/workbench/night/engine.rs:293-304` | C8, `/compilar` |
| Siempre se admite un trabajo, aunque falte memoria. Correcto en el PC, cuya cola no cambia; insuficiente en una máquina desatendida | `crates/aether-worktrees/src/resources.rs:58-87` | C30, admisión por cantidades |
| Una sesión no indica su máquina, y el observador rechaza campos desconocidos | `src-tauri/src/terminal/protocol.rs:211-231`; `src-tauri/src/observer/api.rs:16` | C19, terminal remota; C20, actividad remota |
| El puerto que recibe eventos de los CLI es fijo, y la lista de programas sale del PC | `src-tauri/src/collector.rs:29`; `src-tauri/src/tui/assistant.rs:332` | C21; C22, «Ejecutar en» |
| La primera tarea y el aviso de final dependen de la interfaz | `src-tauri/src/aether.rs:5803-5830` | C18, funciones sin interfaz; C23, agente remoto |
| Un gasto sin precio no cuenta para el tope | `src-tauri/src/persistence/budgets.rs:83-92` | C28, dinero |

C1, C2, C3 y C4 forman la fase 1 y sirven aunque el resto se aplace.

[Volver al índice](#indice)

---

<a id="s3"></a>

## 3. Diferencias respecto a Aether Compute 2.2

La versión 3.0 conserva casi todas las garantías de 2.2 y cambia su base: la unidad pasa del agente al trabajo, el estado se guarda en la máquina que ejecuta y ninguna necesita un servicio de Aether siempre encendido. Se retiran la sincronización continua de copias y la configuración extensa por proyecto. «§» remite al plan 2.2; el anexo B lo recorre entero.

### 3.1 Qué aportó 2.2 y se conserva

- Un solo campo nuevo al crear un agente, «Ejecutar en», y ninguna sustitución silenciosa (sección 15.3).
- Una aprobación ligada al destino, que se invalida si algo cambia (sección 6.9).
- La intención guardada antes de enviar y un «inicio incierto» que impide lanzar dos veces (secciones 8.6 y 14.5).
- Contratos distintos para ejecutar trabajos y para alojar agentes (sección 6.7).
- Correcciones con límite: una avería de infraestructura nunca provoca un cambio de código (sección 17.6).
- Los archivos pesados se quedan donde se generan (sección 10.5) y las credenciales nunca se copian (sección 12.6).
- «Ya puedes apagar este PC» solo aparece con condiciones comprobadas (sección 8.6).

### 3.2 Qué cambia y por qué

| Plan 2.2 | Plan 3.0 | Motivo |
|---|---|---|
| El agente es el centro | El trabajo es la base y el agente, una de sus clases | Compilar o entrenar necesitan los mismos límites, estados y reintentos |
| Un trabajador persistente de Aether en cada servidor (§4) | `aether-node`, el programa de cada máquina, se inicia por SSH o por systemd y termina al acabar | Hay menos que instalar y proteger |
| Una autoridad activa por proyecto (§3) | Registro, responsable del plan y ejecutor (sección 4.3) | Permite apagar el PC sin trasladar el proyecto |
| Copias sincronizadas en cada equipo (§3) | El commit exacto viaja con Git por SSH | No hay que decidir qué copia tiene razón |
| Tablas nuevas en la base existente (§3) | Archivo nuevo, `runs.db` | Se puede volver a la versión anterior |
| Traspaso en siete pasos (§6) | «Continuar allí»: se cierra el turno y otro intento parte de él | Un único escritor, sin protocolo propio |
| Continuidad en las últimas fases (P6 y P7) | Apagar el PC entra en la fase 4 | Es un objetivo original y no exige alquilar |
| Compute Engine, Actions y Colab a la vez (P4) | GitHub Actions abre la fase 2; Hugging Face Jobs, la 5; Google llega después, si hace falta | Actions no exige servidor; Hugging Face Jobs tiene saldo prepagado y límite de tiempo |
| Corrección automática en una fase propia (P3) | El error llega al agente en la fase 2; el ciclo completo es un guion (fase 7) | Un motor de flujos solo se construye si dos casos reales no caben en un guion |

El mayor cambio es prescindir del trabajador persistente. El plan 2.2 ya preguntaba qué delegar en un gestor de procesos (§10). Casi todo: systemd mantiene y limita el proceso; Aether decide, vigila y recoge.

### 3.3 Qué se retira o se aplaza

| Elemento de 2.2 | Decisión | Por qué | Qué se pierde |
|---|---|---|---|
| Sincronización continua (§3) | Se retira | Obliga a resolver divergencias | El primer uso de un servidor tarda más |
| Carpetas sin Git (§3) | Aether ofrece crear un repositorio local, sin publicarlo | Git ya detecta cambios y conflictos | Sin repositorio, el proyecto solo trabaja en local |
| Nueve pestañas y plantillas (§1) | Se cambian por recetas y tarjetas | Pedían demasiadas decisiones | Ajuste fino en la interfaz |
| Preferencias en seis niveles (§2) | Quedan tres (sección 9.2) | Con seis no se sabe de dónde sale un valor | Preferencias por componente o campaña |
| Colab (§5) | Fase 8, con un trabajo real que lo use | Nadie lo pide hoy | Gastar sus unidades desde Aether |
| Trasladar el coordinador (P7) | Cuando dos equipos lancen trabajo (sección 29.1) | Con uno no hace falta | El registro sigue en el PC |

La segunda fila cambia una condición de entrega de 2.2 (§8). La primera versión rechaza además los submódulos y Git LFS (sección 10.3). La pregunta P30 pide confirmar ambas cosas.

### 3.4 Qué es nuevo

- **Trabajos que no son agentes.** El primer contrato solo describe tareas; agentes, series y GPU se añaden con la unidad que los usa (sección 6.3).
- **Prueba de final.** Un recibo distingue dónde se compiló y dónde se probó (sección 6.8).
- **Datos, GPU y dinero.** Puntos de control, métricas y hasta tres apagados por alquiler (secciones 13.5 y 18).
- **Privacidad.** Compilar y alojar agentes usan cuentas del sistema distintas, y el proveedor de un modelo cuenta como destino de datos (sección 12).
- **Agentes que piden trabajos** mediante `aether_run`, sin permisos por defecto (sección 19.5).
- **Una fase 0 sin construir nada,** que puede concluir que basta lo existente (sección 26.3).

La contrapartida es el tamaño. La primera versión funcional abarca las fases 1 a 4, sin alquiler, datos, GPU ni flujos. La revisión del plan adelantó el primer resultado útil y subió el tamaño estimado. El alquiler puede adelantarse tras compilar con GitHub Actions (pregunta P31).

[Volver al índice](#indice)

---

<a id="s4"></a>

## 4. Arquitectura propuesta y diagramas

La arquitectura tiene una pieza propia pequeña y se apoya en lo que ya existe. Un trabajo se describe igual siempre y puede ejecutarse en GitHub Actions, en una máquina propia por SSH o en un proveedor de alquiler. En las máquinas propias no queda ningún servicio de Aether encendido: systemd sostiene cada trabajo, el disco de la máquina guarda su estado y una conexión SSH lo consulta cuando hace falta.

### 4.1 Vista completa

```
 PC PRINCIPAL
┌──────────────────────────────────────────────┐
│  TUI y chat ─── motor actual de Aether       │
│       │                                      │
│  REGISTRO: runs.db                           │
│  máquinas · ejecuciones · topes · gasto      │
│       │                                      │
│  ELECCIÓN DEL DESTINO                        │
└───┬──────────────┬─────────────────┬─────────┘
    │ API          │ ssh             │ API del proveedor
    ▼              ▼                 ▼
┌─────────┐  ┌───────────┐   ┌──────────────────────────┐
│ GitHub  │  │ taller    │   │ Alquiler con hora de fin │
│ Actions │  │ Linux     │   │  Hugging Face Jobs       │
│ Windows │  │ aether-   │   │  Google Compute Engine   │
│ y Linux │  │ node      │   │  RunPod                  │
└─────────┘  └─────┬─────┘   └────────────┬─────────────┘
                   │                      │
                   └──────────┬───────────┘
                              ▼
        ALMACÉN DE DATOS (bucket de Hugging Face, B2 o R2)
        los datos grandes no pasan por el PC
```

Los destinos tienen dos formas. Un **ejecutor** acepta un trabajo completo y devuelve un resultado: GitHub Actions y Hugging Face Jobs. Un **proveedor de máquinas** entrega un equipo que hay que preparar, vigilar y borrar: Google Compute Engine. Son dos contratos distintos porque exigen cosas distintas; mezclarlos obligaría a rehacerlos al añadir el tercero.

### 4.2 Dentro de una máquina propia

```
ssh taller                              (vive mientras dura la conexión)
   │  serve    órdenes: hello · probe · put · start · status · list
   │           events · cancel · fetch · forget · plan.*
   │  recv, send   archivos grandes
   │  attach       terminal de un agente
   │  git push / git fetch   código
   ▼
systemd ── aether-<run>-1.service
              └─ aether-node exec       (supervisor: un proceso por intento)
                    ├─ espera su turno en la cola de la máquina
                    ├─ prepara código, entorno y datos
                    ├─ ejecuta los pasos y mide
                    ├─ hace cumplir tiempo, memoria y registro
                    └─ escribe receipt.json
   │
   ▼
~/.local/state/aether/runs/<run>/<intento>/      la verdad del trabajo
```

Si se corta la conexión, termina `serve` y no pasa nada más. Si se cierra Aether, tampoco. Si muere el supervisor, systemd cierra el grupo de procesos; solo cuando ese grupo está vacío se anota que el intento se interrumpió. Si se reinicia la máquina, el identificador de arranque cambia y se sabe que el proceso no pudo sobrevivir.

Una máquina dada de alta es **una cuenta del sistema**. El mismo equipo puede darse de alta varias veces: una cuenta para compilar, sin sesiones ni secretos; otra para los agentes, con las sesiones de sus CLI; y otra para dirigir planes. Así, una dependencia maliciosa que se ejecute al compilar no puede leer la sesión de un agente (sección 12).

### 4.3 Los tres papeles de la coordinación

| Papel | Qué decide o guarda | Dónde vive | Si se apaga |
|---|---|---|---|
| **Registro** | Catálogo de máquinas, topes, gasto, historial | El PC | No empieza nada nuevo; lo entregado sigue |
| **Responsable del plan** | El paso siguiente de un plan ya entregado | La máquina elegida al entregar | Los pasos en marcha siguen; los siguientes esperan |
| **Ejecutor** | El proceso y sus límites | La máquina del intento | El intento queda interrumpido y se aplica la regla de reintentos |

Separar los dos primeros es la decisión que permite apagar el PC sin pagar un servidor de coordinación. Si ambos vivieran en el PC, un plan de tres pasos se detendría tras el primero. Si ambos vivieran en un servidor, habría que mantenerlo encendido aunque no hubiera trabajo. En un solo PC los tres papeles son el mismo proceso.

El responsable tampoco deja un programa en memoria. Un temporizador de systemd llama a `aether-node tick`, que comprueba los planes abiertos, decide el paso siguiente, avisa si hace falta y sale. Cuando no queda ningún plan abierto, el temporizador se desactiva.

### 4.4 Recorrido de un trabajo

```
 pides ─► receta + código fijado ─► destino ─► tarjeta ─► apruebas (huella)
                                                            │
             ┌──────────────────────────────────────────────┘
             ▼
 se guarda el intento ─► viaja el código ─► start ─► el destino acepta
                                                        │  «Ya puedes apagar este PC»
                                                        ▼
                     espera turno ─► prepara ─► ejecuta ─► recoge ─► recibo
                                                                      │
             ┌────────────────────────────────────────────────────────┘
             ▼
 vuelve el recibo ─► viene solo lo pedido ─► el error va a quien escribió el código
```

Tres reglas sostienen este recorrido:

1. El intento se guarda antes de enviarse, con un identificador creado por quien pide.
2. Un trabajo no pasa a otra máquina por falta de respuesta, sino solo cuando consta que el anterior no empezó, terminó o ya no puede seguir.
3. Una máquina alquilada no se borra hasta que el recibo está a salvo en otro sitio.

### 4.5 Tres formas de recibir un trabajo

| Forma | Ejemplos | Qué pone Aether | Quién hace cumplir la hora de fin |
|---|---|---|---|
| Ejecutor | GitHub Actions, Hugging Face Jobs, más adelante Slurm | La receta traducida; `aether-node exec` dentro cuando se puede | El ejecutor |
| Máquina con sistema | Equipo propio, Google Compute Engine | `aether-node` como unidades de systemd | Supervisor, temporizador del sistema y, si es alquilada, el proveedor |
| Contenedor alquilado | RunPod | `aether-node exec` como proceso principal del contenedor | Supervisor y proveedor; al terminar, el contenedor se borra solo |

### 4.6 Qué crece sin tocar el núcleo

| Se quiere añadir | Se escribe | Se toca el núcleo |
|---|---|---|
| Renderizar vídeo, simular, procesar datos, evaluar un modelo | Una receta | No |
| Otro lenguaje o herramienta de compilación | Una receta y, si acaso, una sonda de versión | No |
| Otra nube | Un módulo que cumpla la interfaz de proveedor, o dstack | Solo una fila en el registro de proveedores |
| Otro sistema de colas (Slurm, Kubernetes) | Primero, dstack; un ejecutor propio solo si no sirve | Solo una fila |
| Otro framework de entrenamiento | Un detector de punto de control, si no usa el marcador general | Solo esa tabla de detectores |
| Un ciclo de vida distinto de tarea, agente o servicio | Una clase nueva | Sí |
| Otro sistema operativo como máquina remota | El supervisor para ese sistema | Sí, en `aether-node` |

La promesa de «nunca tocar el núcleo» sería falsa. El núcleo conoce las salidas, el entorno, el estado de la copia preparada y si un trabajo se puede repetir, porque de esos datos dependen los reintentos y el coste. Los puntos de control y las métricas se añaden como campos opcionales cuando llegue el primer entrenamiento.

### 4.7 Lo que no cambia en el PC

El motor actual de Aether sigue dentro de la TUI. Convertirlo en un servicio independiente exige separar un contrato de 65 métodos (`src-tauri/src/tui/chat/panel.rs:235-373`) usado por decenas de archivos de la interfaz y, según la estimación previa, entre 10.500 y 28.000 líneas antes de ver algo nuevo. Se hará si se cumple una de estas tres condiciones: una tercera función debe escribirse dos veces, hace falta usar dos interfaces a la vez o un trabajo local tiene que seguir decidiendo con la ventana cerrada.

La cola de compilaciones del PC tampoco cambia: hoy garantiza que siempre avance un trabajo y la comparten el ejecutable instalado y los guiones de cada rama.

Mantener el motor local y el nodo remoto como dos caminos tiene un coste. Se limita con tres reglas: la entrega de tareas y el criterio de «terminó» pasan a ser funciones compartidas (unidad C18), toda misión local escribe su duración y su resultado en `runs.db`, y ninguna clase de trabajo nueva se programa solo en el camino local.

[Volver al índice](#indice)

---

<a id="s5"></a>

## 5. Componentes y responsabilidades

El sistema añade una biblioteca (`aether-run`), un programa pequeño para cada máquina (`aether-node`) y un archivo de datos (`runs.db`); lo demás amplía módulos de Aether que ya existen. Cada decisión tiene un solo dueño y ningún proceso nuevo permanece encendido sin trabajo. Las rutas con número de línea existen hoy; lo demás es propuesta. La columna «Unidad» contiene las unidades de trabajo de la sección 26.

### 5.1 Núcleo de ejecución

| Componente | Qué hace | Qué nunca hace | Unidad |
|---|---|---|---|
| Biblioteca `aether-run` | Define recetas, permisos, estados y la función `decide()`, que elige el paso siguiente | Leer disco, red o reloj; nombrar un proveedor | C5 |
| Registro (`runs.db`) | Guarda ejecuciones, máquinas y gasto; la base actual no cambia (`src-tauri/src/persistence.rs:88`) | Dar por terminado algo sin prueba | C6 |
| Conciliador | Compara el registro con máquinas y proveedores al abrir Aether y al reconectar | Repetir un trabajo sin prueba | C6, C10 |
| `aether-node exec`, el supervisor | Prepara y ejecuta un intento, aplica el permiso y escribe el recibo; parte de `crates/aether-worktrees/src/verify.rs:287` | Elegir máquina, reintentar o ampliar su permiso | C9 |
| `aether-node serve` | Atiende al PC mientras dura una conexión SSH | Abrir un puerto; ejecutar el trabajo dentro de la conexión | C10 |
| `aether-node tick` | Con el PC apagado, concilia los planes abiertos, decide, avisa y sale | Quedarse en memoria | C24 |
| Cola de cada máquina | Reparte turnos; ya existe (`crates/aether-worktrees/src/semaphore/coordinator.rs:104`). La del PC no cambia | Admitir dos trabajos pesados a la vez antes de C30, la colocación completa | C16, C30 |
| Elección de máquina | Descarta las que no cumplen y propone la fijada para el proyecto; C30 compara tiempo y coste | Cambiar de máquina en silencio; dar por cumplido un dato desconocido | C16, C30 |

El supervisor corre como servicio de systemd en Linux o como proceso principal de un contenedor alquilado. A `tick` lo despierta un temporizador, activo solo mientras haya un plan abierto o un horario; también se ejecuta al arrancar la máquina y al terminar cada trabajo. En el PC con Windows no habrá supervisor nuevo hasta la fase 8: un trabajo local sigue el camino actual y solo añade su fila en `runs.db`.

### 5.2 Código, entornos y datos

| Componente | Qué hace | Qué nunca hace | Unidad |
|---|---|---|---|
| Transporte de código | Lleva y trae commits por Git y deja lo recibido en cuarentena; amplía `crates/aether-worktrees/src/integrate.rs:544` | Tocar la rama o los archivos del usuario; integrar | C13 |
| Integrador local | Integra una rama cuando el usuario lo pide (`src-tauri/src/aether/dispatch/integrate.rs:274`) | Obedecer a un flujo o a un agente | C3 |
| Resultados | Trae los archivos declarados y comprueba sus huellas; generaliza `src-tauri/src/aether/cloud/evidence.rs:91` | Abrir un archivo; borrar lo no recogido | C14 |
| Entornos | Comprueba e instala las herramientas aprobadas; amplía `crates/aether-worktrees/src/detect.rs:95` | Instalar controladores o paquetes del sistema | C15 |
| Datos | Guarda versiones, cachés y puntos de control | Borrar la única copia | C35, C36, C32 |

### 5.3 Agentes y automatización

| Componente | Qué hace | Qué nunca hace | Unidad |
|---|---|---|---|
| Host de terminales | Mantiene vivas las terminales (`src-tauri/src/terminal/host.rs:1-7`). Cada agente remoto interactivo tiene el suyo, que termina con él | Aceptar conexiones de otro equipo | C2, C19 |
| Observador | Informa de actividad y permisos pendientes (`src-tauri/src/observer/server.rs:3`) | Dar órdenes | C20 |
| Preparación de los CLI | Detecta la versión, guía el inicio de sesión oficial y copia lo aprobado | Leer o copiar sesiones | C21 |
| Programa del agente remoto | Lanza un CLI, por turnos o en terminal, y le entrega encargos; amplía `src-tauri/src/aether/workbench/night/drivers.rs:107-135` | Cambiar de cuenta; ampliar permisos | C18, C23 |
| Puerta `aether_run` | Atiende trabajos que pide un agente dentro de los límites delegados, sobre el puente por misión (`src-tauri/src/aether/mission_web.rs:1-4`) | Subir un límite | C39 |
| Motor de flujos, condicional | Decide los pasos con hechos del recibo; parte de `src-tauri/src/aether/workbench/night/schedule.rs:36` | Decidir leyendo registros; integrar | C41, C42 |

### 5.4 Máquinas, proveedores y dinero

Una máquina dada de alta es una cuenta del sistema. El mismo equipo puede tener varias: `taller` para compilar, `taller-agentes` para las sesiones de los CLI y `taller-planes` para continuar planes. Así, lo que se compila no alcanza sesiones ni claves.

| Componente | Qué hace | Qué nunca hace | Unidad |
|---|---|---|---|
| Alta y ficha | Instala el nodo, confirma la huella SSH y mide la máquina | Conceder proyectos | C11 |
| Permisos y aprobaciones | Se comprueban en el PC y otra vez en la máquina, para detectar errores del PC | Aceptar una petición si cambió un byte | C12, C22 |
| Secretos | Entregan un valor al paso que lo declara, desde el almacén del sistema (`src-tauri/Cargo.toml:55`, `:67`) | Escribirlo en registros o argumentos | C12 |
| Proveedores | Traducen operaciones para cada servicio; el piloto está en `src-tauri/src/aether/cloud/github.rs:159` | Decidir o reintentar | C7, C27, C29, C31, C37 |
| Dinero | Reserva el máximo antes de crear y busca lo que quedó encendido; hoy se acepta un gasto sin precio (`src-tauri/src/persistence/budgets.rs:86`) | Alquilar sin precio o sin hora de fin | C28 |

### 5.5 Interfaz

La TUI y el chat conservan su motor (`src-tauri/src/tui/chat/panel.rs:235`). Muestran una copia en memoria de `runs.db`, como hoy con la verificación local (`src-tauri/src/tui/coordinator.rs:1-4`), y convierten cada orden en una petición; no deciden si un trabajo terminó. Los avisos amplían los actuales (`src-tauri/src/notify.rs:1-2`).

### 5.6 Un solo dueño por decisión

| Decisión | Dueño |
|---|---|
| Qué máquina se usa | La elección, con aprobación del usuario; la máquina solo puede negarse |
| Cuándo empieza | La cola de esa máquina |
| Si un intento terminó | El supervisor, con `receipt.json`; los demás lo copian |
| Si hay otro intento o cuál es el paso siguiente | `decide()`, en la máquina responsable. Los proveedores tienen sus reintentos desactivados |
| Cuánto se puede gastar | El registro, al reservar; la máquina aplica ese límite o uno menor |
| Qué entra en una rama | El usuario |

`aether-node` usa `aether-run` y `aether-worktrees`, y ninguna de esas bibliotecas conoce la interfaz. Así el nodo se prueba sin el resto de Aether. Las máquinas con agentes instalan además el paquete completo.

[Volver al índice](#indice)
