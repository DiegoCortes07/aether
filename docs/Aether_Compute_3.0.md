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

---

<a id="s6"></a>

## 6. Contratos e interfaces entre componentes

Los nombres, mensajes y formatos de esta sección y de T6–T8 son propuestas, no interfaces que se puedan invocar hoy. La aceptación de un formato no autoriza la operación.

Los componentes se comunicarán con archivos y mensajes JSON con número de versión. La primera versión, el contrato 1, contiene solo lo que usan las fases 1 y 2; cada unidad de trabajo posterior añade lo que necesita. El detalle está en T6. Todo es propuesta.

### 6.1 Formatos y reglas comunes

- **Contrato 1, que ya no cambia de significado:** receta de clase `task`, petición, permiso, aprobación y recibo (C5, biblioteca `aether-run`); carpeta del intento y contrato del programa (C9, supervisor); mensajes del enlace (C10, canal SSH).
- **Borradores hasta la unidad que los construye:** plan (C24), horarios y series (C26) y flujos (C41).

Una **ejecución** es un trabajo pedido y un **intento**, cada vez que se ejecuta, siempre en una sola máquina. Una huella es el SHA-256 de los bytes exactos. Un dato desconocido es `null`, nunca cero (T6.1).

### 6.2 La carpeta del intento

En Linux está en `~/.local/state/aether/runs/<run_id>/<intento>/`, dentro de la carpeta de estado actual (`src-tauri/src/platform_paths.rs:64`). En Windows no existirá hasta la fase 8.

| Archivo | Contenido |
|---|---|
| `spec.json`, `approval.json` | Petición y aprobación; no cambian |
| `owner.json` | Unidad del sistema y responsable |
| `lock` | Lo bloquea el supervisor mientras vive |
| `state.json`, `events.jsonl` | Estado actual y sucesos |
| `output.log`, `report.ndjson` | Salida y avances del programa |
| `out/`, `ckpt/` | Resultados y puntos de control |
| `stop` | Petición de parada |
| `receipt.json` | Resultado; única prueba de final |

Cuatro reglas impiden ejecutar dos veces un trabajo o darlo por perdido mientras sigue vivo:

1. La carpeta se prepara con otro nombre, se guarda en disco y se publica con un solo renombrado, antes de lanzar nada.
2. Repetir el envío devuelve el estado del intento. Si su unidad del sistema nunca llegó a empezar, la lanza.
3. El supervisor, el proceso que vigila el intento, toma `lock`, termina sin hacer nada si ya hay recibo y, si no, escribe `state.json` antes de cualquier otra cosa. Sin recibo ni `state.json`, el trabajo «no ha empezado».
4. Un intento solo se declara interrumpido (`lost`) con la unidad inactiva y su grupo de procesos vacío. Quien lo comprueba toma `lock` y escribe un recibo `lost`.

### 6.3 Receta, contrato 1

Cada receta es un archivo de `.aether/recipes/`, de la carpeta del usuario o de las incluidas en Aether. `project.json` no cambia, porque los programas actuales rechazan claves nuevas (`crates/aether-worktrees/src/config.rs:104`); sus secciones se ofrecen como `project:verify.quick`, `project:verify.full` y `project:build`.

```json
{"recipe":1,"name":"release-linux","title":"compilar Aether","kind":"task","source":"project",
 "env":{"kind":"native","tools":{"rust":{"from":"rust-toolchain.toml"},"node":{"version":"24"}}},
 "steps":[{"run":["cargo","build","--release","--locked","--bin","aether-tui"],"cwd":"src-tauri"}],
 "needs":{"os":"linux","arch":"x64","cpu":4,"memoryMb":12288,"diskMb":30720},
 "outputs":[{"name":"exe","paths":["src-tauri/target/release/aether-tui"],"policy":"bring","required":true}],
 "keep":["src-tauri/target"],
 "limits":{"timeSecs":5400,"idleSecs":600,"logMb":64,"cost":null},
 "retry":{"on":["infrastructure"],"max":2},"effects":"none"}
```

`rust-toolchain.toml` no existe todavía; lo crea C1 (validación en GitHub).

| Clave | Valor y valor por defecto |
|---|---|
| `recipe`, `name`, `kind`, `steps`, `effects` | Obligatorias. `effects` es `none`, `idempotent` o `external` |
| `source` | `project` (código fijado, por defecto) o `none` |
| `env.tools` | Herramientas y versiones, lo único que se puede instalar |
| `steps[]` | `run`, lista de argumentos y nunca texto de consola; `name`, `cwd`, `vars`, `secrets`; `tests: true` si el paso prueba el resultado |
| `params` | Parámetros con tipo y valor por defecto |
| `needs` | Sistema, arquitectura, hilos, memoria, disco y otros datos (`facts`) |
| `outputs[]` | `policy`: `bring`, traer; `offer`, ofrecer; `never`, por defecto. `required`, `maxMb`, `keepDays` (14) |
| `keep` | Rutas que conserva la copia preparada |
| `limits` | Tiempo activo con reintentos (3600 s), inactividad (por defecto, solo avisa), registro (64 MB) y gasto (ninguno) |
| `retry` | Clases de fallo y reintentos; por defecto, ninguno |
| `recheck` | Tras un fallo, repetir en limpio (`clean`) y en el commit base (`base`). Por defecto, en `project:…` |

- Lo marcado `bring` no pasa de 100 MB por ejecución; el resto se ofrece, con un aviso. La ejecución solo falla por una salida si es `required` y falta.
- `recheck` se rechaza con `effects: external`, repite solo las pruebas fallidas y tiene un límite propio, `limits.recheckSecs` (1800 s, propuesta). El error se enseña antes de comprobar nada (sección 17.6).
- Al sustituir valores, `needs`, `limits` y `params` cambian clave a clave; `null` anula una.

Agentes, series, GPU y flujos añaden sus claves después (T6.3).

### 6.4 Contrato del programa

Es opcional. El programa recibe variables `AETHER_…` con rutas, parámetros y hora de fin, y puede escribir avances, métricas y resultados (T6.4). El éxito lo deciden el código de salida y las salidas obligatorias, no lo que declare.

### 6.5 Operaciones del enlace

El PC abre una conexión SSH y conversa con `aether-node`, el programa de cada máquina, sin puertos abiertos ni reenvíos.

| Operación | Qué hace |
|---|---|
| `hello` | Acuerda la versión e identifica a las dos partes |
| `probe` | Lee los datos de la ficha |
| `put` | Envía archivos, secretos, respuestas, encargos, reglas o el programa del nodo |
| `start` | Crea el intento o devuelve el que ya existe |
| `status`, `list`, `events` | Consultan |
| `cancel` | Detiene, suspende o retira de la cola, aunque el intento aún no exista |
| `fetch` | Lee un archivo del intento |
| `forget` | Borra lo voluminoso y conserva el recibo |
| `plan.put`, `plan.get`, `plan.change` | Entregan, consultan y retiran un plan; pausan o terminan un horario. Desde C24 |

La clave SSH solo permite `serve`, para estos mensajes; `recv` y `send`, para bloques grandes; `attach`, para una terminal; y las dos órdenes de Git sobre el repositorio del proyecto (T6.5 y sección 12.3). El código viaja con `git push` y `git fetch` (sección 10.2).

Que una máquina no conteste nunca permite usar otra. Tampoco basta que no conozca el intento: antes debe confirmar una cancelación, que deja un recibo `refused` e impide que empiece un envío retrasado (sección 14.2).

### 6.6 Controladores

El nodo solo sabe ejecutar recetas. Un agente es otro programa, `aether-tui --agent-run <carpeta>`, que el nodo lanza y supervisa como cualquier proceso (T6.6).

### 6.7 Proveedores

Los proveedores serán código interno, con dos interfaces: `MachineProvider` alquila máquinas y `Executor` ejecuta un trabajo completo en un servicio como GitHub Actions (T6.7). Una creación sin respuesta no se repite: se busca por su etiqueta. Una máquina solo se borra cuando el recibo, el final del registro y los commits de un agente constan en un almacén. Los proveedores escritos por terceros quedan para la fase 8 (sección 29.1).

### 6.8 Recibo

`receipt.json` anota código, máquina, entorno, pasos, pruebas fallidas (también las que ya fallaban en el commit base), salidas, tiempos, memoria y coste (T6.8). `tested_on` indica en qué sistema se probó. Un recibo válido del mismo commit y sistema acredita las pruebas de ese código. Para afirmar que se probó el archivo concreto hay que vincular también su huella y la prueba que lo usó (17.3).

Prueba el final frente a fallos, no frente a código hostil con la misma cuenta ni a una máquina que mienta (sección 12.11).

### 6.9 Aprobación, permiso y responsable

- **Aprobación.** Queda ligada a la huella de la petición: cambiar receta, código, máquinas o límites la invalida. La de un horario autoriza cada una de sus citas.
- **Permiso.** Fija tiempo, dinero, reintentos y hora máxima. La máquina aplica lo más estricto entre el permiso y sus reglas. Un intento nuevo recibe lo consumido por los anteriores (`used`) y no renueva ningún límite.
- **Reglas de la máquina.** Son los proyectos, usos y clase de datos que admite, enviados por el PC. Detectan errores y limitan al responsable de un plan; no protegen de quien tenga la clave.
- **Responsable.** `owner` es la máquina que decide el paso siguiente de una ejecución y `epoch`, un número que sube cada vez que cambia. Desde la primera versión, las máquinas rechazan órdenes con un `epoch` menor.
- **Entrega de un plan.** Desde que el PC lo envía hasta conocer la respuesta, no decide sobre esas ejecuciones. Al volver, actúa a través del responsable, que lo sigue siendo hasta que terminan.
- **PC restaurado.** Se presenta con otro identificador y las máquinas rechazan sus órdenes hasta que la persona lo confirma.

Los documentos, incluida la política `compute.json`, están en T6.9.

### 6.10 Versiones y compatibilidad

- Al conectar se usa la mayor versión que ambos entienden; si no la hay, se ofrece actualizar.
- Tras actualizar el nodo, cada intento termina con el programa que lo empezó.
- Un campo opcional nuevo solo se envía si la máquina lo anuncia en `caps`, su lista de capacidades.
- Una clave desconocida en algo que autoriza o limita se rechaza, salvo si empieza por `x-`: podría ser un límite sin aplicar. En una respuesta o un recibo se conserva y no se usa.
- Un cambio de significado exige otra versión; el PC sigue leyendo las anteriores.
- Un estado o motivo desconocido se trata como «no se sabe», nunca como éxito.

El host de terminales exige hoy la misma versión de protocolo (`src-tauri/src/terminal/client.rs:604-607`) y a veces la misma compilación (`src-tauri/src/terminal/client.rs:285-287`); C2 (host por capacidades) aplicará estas reglas.

[Volver al índice](#indice)

---

<a id="s7"></a>

## 7. Modelo de datos

Las ejecuciones se guardarán en un archivo SQLite nuevo, `runs.db`. En el PC es un índice de lo que consta en las máquinas; en la máquina responsable de un plan entregado, el mismo esquema guarda ese plan. Llegará a tener 23 tablas, pero cada unidad de trabajo añade solo las suyas: la primera, siete. `radar_memory.db` no cambia. El SQL está en T7. Todo es propuesta.

### 7.1 Por qué un archivo aparte

La base actual (`src-tauri/src/persistence.rs:88`) no lleva número de versión y trabaja con `synchronous=NORMAL` (`src-tauri/src/persistence.rs:725`), modo en el que [una transacción confirmada puede deshacerse tras un corte de corriente](https://www.sqlite.org/pragma.html). Eso es aceptable para un historial, no para «ya envié este trabajo» o «ya reservé este dinero», que se guardarán con `synchronous=FULL`.

`runs.db` se crea con la primera misión o receta que se lance; quien no lance ninguna no tendrá ningún archivo nuevo. Un programa anterior sigue escribiendo en un archivo más nuevo, porque las tablas y columnas añadidas son opcionales. Solo un cambio de compatibilidad lo obliga a abrirlo en modo de lectura (T7.1).

### 7.2 Tablas por unidad

| Unidad | Tablas | Qué guardan |
|---|---|---|
| C6, base de ejecuciones | `run_specs`, `runs`, `attempts`, `run_events`, `run_files`, `code_runs`, `run_stats` | Peticiones, ejecuciones, intentos, sucesos, archivos, código y medidas |
| C11, añadir una máquina | `machines`, `machine_facts` | Cuentas dadas de alta, su equipo, su coste mensual y su ficha |
| C12, permisos | `machine_grants` | Permisos de cada proyecto por máquina |
| C22, «Ejecutar en» | `recipe_approvals` | Recetas que pueden empezar sin tarjeta |
| C23, agente remoto | `agent_sessions`, `assignments`, `asks` | Sesiones, encargos y preguntas |
| C24, entrega del plan | `plans` | Planes entregados y su responsable |
| C26, series y horarios | `schedules` | Horarios |
| C28, dinero | `rentals`, `charges` | Recursos de pago, con su reserva, y cargos |
| C29, Hugging Face Jobs | `stores` | Almacenes |
| C34, modelos | `data_versions`, `data_places` | Versiones y dónde hay copias |
| C36, catálogo de datos | `moves` | Traslados |
| C42, motor de flujos | `workflow_nodes` | Pasos de un flujo |

Los topes de dinero no tienen tabla: cada reserva los lee del último `compute.json` aprobado. Una reserva abierta cuenta en todos los periodos hasta que consta que el recurso ya no existe (T7.3).

### 7.3 Quién escribe

Cada fila tiene un solo escritor. Los demás guardan copias y solo las sustituyen por una revisión mayor.

| Datos | Quién escribe | De dónde se recuperan sin copia |
|---|---|---|
| Ejecuciones, encargos, preguntas, planes y horarios | La máquina responsable | De ella y de las carpetas de intento |
| Intentos, archivos y sesiones | El responsable, con lo que dice la máquina que ejecuta | De las carpetas de intento |
| Medidas | El registro del PC, al leer cada recibo | De los recibos que conserven las máquinas |
| Máquinas, permisos y aprobaciones | El registro del PC | De ningún sitio |
| Alquileres y cargos | Quien reserva: el PC o el responsable | Los recursos, preguntando al proveedor; el gasto, de ningún sitio |
| Almacenes y datos | El registro del PC | Del almacén |

Hasta la fase 4, una misión local se lee y se recupera desde `radar_memory.db`. Su fila en `runs.db` solo guarda tiempos y resultado.

### 7.4 Conservación

Los plazos son propuestas (pregunta P32). La limpieza nunca borra una ejecución sin terminar y avisa antes de que caduque un resultado sin recoger.

| Qué | En el PC | En la máquina |
|---|---|---|
| Ejecuciones, recibos y medidas | 2 años | 14 días desde que el PC copia el recibo. Después se borra la carpeta y queda solo el recibo, mientras lo conserve el PC |
| Sucesos corrientes | 30 días | Con la carpeta |
| Sucesos de auditoría | 2 años | Con la carpeta |
| Registro de salida | 30 días; los últimos 256 KiB, o completo si se pide | Con la carpeta |
| Resultados ofrecidos | Solo la referencia | 14 días, o `keepDays` |
| Aprobaciones y dinero | Sin borrado automático | Hasta que el PC confirme la copia |

Los plazos de los datos están en la sección 10.8.

### 7.5 Lo que nunca entra

- Conversaciones: siguen en la base actual y en los archivos de cada CLI.
- Claves, sesiones y valores de secretos: solo se guardan nombres.
- Registros completos y resultados: solo huella, tamaño y lugar.
- Muestras de métricas: solo el último valor y el mejor.
- Sesiones que Aether solo observa y subagentes internos de un CLI.
- Rutas de otra máquina tratadas como locales.

### 7.6 Copia y restauración

Aether hará una copia diaria en el propio PC y conservará siete. Contra la pérdida del PC puede guardarse otra en una máquina propia, siempre cifrada con una clave que no esté allí.

Sin ninguna copia se recuperan los trabajos remotos cuyo recibo sigue en las máquinas. Se pierden máquinas, permisos, topes, aprobaciones, gasto, tiempos, trabajos locales y recibos de GitHub Actions. Las claves SSH no se copian: tras perder el PC se crean otras y se retiran las antiguas.

Los pasos para restaurar están en la sección 14.10.

[Volver al índice](#indice)

---

<a id="s8"></a>

## 8. Ciclo de vida de máquinas, agentes y trabajos

Cada estado guardado responderá a un hecho comprobado y llevará la hora de esa comprobación. La falta de respuesta es un estado propio, `uncertain`, que nunca equivale a un final. Lo que pide el usuario se guarda aparte: pedir una cancelación no es lo mismo que haber cancelado. Esta sección explica los estados y los textos que se muestran; las tablas de cambios están en T8. Todo es propuesta.

### 8.1 Máquina

Una máquina pasa de `pairing`, durante el alta, a `active`. El usuario puede ponerla en `paused` para reservársela: termina lo que tiene y no admite trabajos nuevos. Si su huella SSH no coincide pasa a `blocked` y no se le envía nada. Al darla de baja queda en `removing` hasta retirar sus claves y después en `removed`.

El contacto no es un estado, sino un cálculo: «encendido» o «sin contacto desde las 14:20». Sin conexión no se distingue una máquina suspendida de una averiada, así que no hay un estado para ello.

### 8.2 Ejecución

```
 petición ──► waiting ◄──► active ◄──► uncertain
                 ▲            │
                 └─ suspended ◄┘      cualquiera ──► ended
```

Una ejecución es el trabajo pedido; puede necesitar varios intentos. `waiting` siempre dice qué espera:

| `wait` | Texto |
|---|---|
| `capacity` | «Espera memoria en taller: pide 12 GB y hay 4» |
| `time` | «Empieza a las 03:00» |
| `quota` | «Espera la renovación de la cuota de Claude a las 05:00» |
| `user` | «Espera tu respuesta» |
| `run` | «Espera a que termine compilar notas» |
| `budget` | «Espera dinero libre: pide 3,00 USD y quedan 1,20» |
| `handover` | «No apagues este PC: el plan no está entregado» y, una vez enviado, «Entrega sin confirmar en taller» |

Si un agente espera al usuario o su cuota en una máquina alquilada, a los 15 minutos se suspende y la libera. En una propia espera sin límite mientras nadie necesite su memoria.

### 8.3 Intento

```
 offered ─► accepted ─► preparing ─► starting ─► running ─► collecting ─► ended
```

Desde cualquier estado anterior a `ended` se puede pasar a `stopping`, si se pide parar, o a `uncertain`, si no hay respuesta. La espera de turno en la máquina ocurre en `accepted`.

| Resultado (`outcome`) | Texto | Significa | ¿Se repite sin preguntar? |
|---|---|---|---|
| `ok` | «correcto» | Pasos correctos y salidas obligatorias presentes | No hace falta |
| `failed` | «falló» | Fallo de código, de entorno o de infraestructura, o hace falta el usuario | Solo las clases que admite la receta |
| `lost` | «interrumpido» | El proceso desapareció sin recibo | Como un fallo de infraestructura |
| `preempted` | «retirado por el proveedor» | El proveedor recuperó la máquina | Como un fallo de infraestructura |
| `stopped` | «detenido» | Lo paró el usuario | No |
| `timed_out` | «límite agotado» | Agotó el tiempo, el plazo de inactividad o el dinero | No |
| `refused` | «rechazado» | No llegó a empezar | Tras corregir la causa |
| `suspended` | «suspendido» | Paró conservando con qué seguir | Al reanudar |

Repetir exige además que quede permiso y que el trabajo no tenga efectos externos (sección 14.4). Aether puede retirar de la cola un intento que no ha empezado y pasarlo a otra máquina autorizada; eso no consume reintentos.

**Fallos que no son nuevos.** El error se muestra en cuanto aparece, marcado «comprobando si ya fallaba». Después, dos veredictos pueden matizarlo:

- `passed_flaky`: pasó al repetirse en una copia limpia. El resultado es `ok`: «Correcto al repetir en copia limpia».
- `preexisting`: todas las pruebas que fallan ya fallaban en el commit base. El resultado sigue siendo `failed`: «Ya fallaba antes de tus cambios». Si alguna es nueva no hay veredicto, y el agente recibe solo las nuevas.

**Salida de lo incierto.** Aether resuelve `uncertain` cuando la máquina responde o el proveedor prueba que ya no existe. Si nunca ocurre, el usuario puede dar el intento por perdido con la tarjeta «Autorizar», que avisa de que quizá siga en marcha. No equivale a probar que se detuvo. Una nueva ejecución requiere aceptar explícitamente el riesgo de solapamiento; nunca se repiten por defecto los efectos externos.

### 8.4 Agente y servicio

Un agente usa los estados anteriores. Mientras corre, su fase es «en reposo», «trabajando», «espera tu respuesta» o «cuota agotada hasta las 05:00». Terminar un turno no termina el agente. Lo que se completa es un **encargo**, que solo pasa a `done` tras comprobar el resultado, no porque el agente lo diga.

En un guion o un flujo, el paso acaba cuando su encargo queda en `done`, aunque el agente siga vivo para otro.

**«Continuar allí»** cierra el turno, termina el intento y, solo cuando hay recibo, abre una conversación nueva en la otra máquina. Nunca hay dos agentes con el mismo encargo.

Los servicios, que permanecen encendidos hasta que se detienen, quedan para la fase 8.

### 8.5 Alquiler

```
 intended ─► creating ─► active ─► stopping ─► stopped ─► deleting ─► gone
```

Tiene esta ficha todo recurso de pago: una máquina, un trabajo en un servicio externo o un almacén.

- La reserva de dinero se guarda antes de llamar al proveedor y sigue abierta hasta `gone`.
- `stopped` no es gratis: el disco puede seguir cobrándose.
- Aether no ordena el borrado automático sin comprobar fuera de la máquina el recibo, el final del registro, los commits del agente y toda salida obligatoria. Un corte externo sí puede destruir datos (T14.3).
- Tras una creación sin respuesta nunca se crea otra vez a ciegas: se busca por la etiqueta y se espera el plazo que prueba la ausencia (T8.5).

### 8.6 Textos para lo incierto

| Situación | Texto exacto | Texto prohibido |
|---|---|---|
| Hubo contacto hace poco | «En marcha, visto hace 12 min» | «En marcha» |
| No hay respuesta ni otra prueba | «Sin contacto desde las 02:14: no se sabe si sigue» | «Terminó», «Falló» |
| Envío sin respuesta | «Envío sin confirmar en taller» | «Lanzado» |
| Intento perdido comprobado | «Se interrumpió a las 03:12» | «Terminó» |
| Se pidió parar | «Cancelación pedida, sin confirmar» | «Cancelado» |
| Encargo cortado antes de escribirse | «No entregada» | «Enviada» |
| 15 minutos sin salida ni uso de CPU o GPU | «Parece detenido» | «Falló» |
| Máquina sin respuesta | «Sin contacto desde las 14:20» | «Apagada», «Dormida» |
| Creación sin respuesta | «Puede que se haya creado: comprobándolo» | «No se pudo crear» |
| Borrado sin confirmar | «Liberación pendiente: puede seguir costando 0,73 USD por hora» | «Borrada» |
| Plan entregado y aceptado | «Ya puedes apagar este PC» | El mismo texto antes de confirmarse |

### 8.7 Otros estados guardados

Salidas, puntos de control, preguntas, planes, horarios, datos y pasos de un flujo tienen también estados propios, con su texto, en T8.7.

[Volver al índice](#indice)

---

<a id="s9"></a>

## 9. Gestión de recursos y planificación

La elección de máquina tendrá dos niveles. En la fase 2, Aether descarta las que no sirven, usa la que tú fijes y ejecuta un trabajo pesado a la vez en cada una. En la fase 5, cuando exista una alternativa de pago, comparará tiempo y coste, podrá proponer el paso a la nube y admitirá trabajos según la memoria libre. Siempre se explica cada descarte y ningún trabajo cambia de máquina sin autorización. La cola de compilaciones del PC no cambia.

Todo es propuesta, salvo lo que cita código. C11, C16 y similares son unidades de la sección 26.

### 9.1 Ficha de máquina

Cada dato indica su origen: medido, descubierto, dado por el proveedor, declarado por ti o desconocido, con el motivo. La ficha llega con C11; los datos de GPU, con C33.

| Propiedad | Cómo se conoce y qué límite tiene |
|---|---|
| Arquitectura, núcleos, hilos, memoria y sistema | Medidos; un contenedor puede ver núcleos no asignados |
| GPU, modelo y VRAM | Medidos con [`nvidia-smi`](https://docs.nvidia.com/deploy/nvidia-smi/index.html) o [`amd-smi`](https://rocm.docs.amd.com/projects/amdsmi/en/latest/how-to/amdsmi-cli-tool.html) |
| Aceleradores | CUDA máxima del controlador; no prueba que un programa funcione |
| Disco libre y velocidad | El espacio se mide y caduca a los 5 minutos; la velocidad, solo si pides la prueba |
| Software y virtualización | Solo lo que pide la receta; que exista virtualización no autoriza a usarla |
| Ancho de banda y latencia | Medidos en conexiones reales con ese equipo |
| Disponibilidad y carga | Contactos logrados en 30 días; última carga, con su hora |
| Coste | Por hora o, en una máquina fija, mensual; con fecha. Sin precio no se alquila |
| Restricciones y ubicación | Declaradas: horario, «solo enchufado», máximo de trabajos y región |
| Confianza | La asignas tú: propia, nube conocida o mercado |

Una máquina es una cuenta del sistema. El PC reparte la memoria entre las cuentas de un mismo equipo y envía a cada una su máximo con las reglas (C12).

### 9.2 Necesidades y preferencias

La receta declara lo que necesita en `needs`. En la fase 2 hay una sola preferencia: la máquina habitual del proyecto (`default_machine`, en `compute.json`, T6.9). La colocación completa (C30) añade `place`, que se toma de la receta o, si falta, del proyecto o del usuario:

| Clave | Significado | Valor inicial (propuesta) |
|---|---|---|
| `groups` | Grupos en orden: `pc`, `own` (propias), `cloud` y `market`. El que no figura queda excluido | `[["pc","own"],["cloud"]]` |
| `prefer` | Criterios en orden: `cost`, `time`, `transfer`, `availability` | `["time","cost"]` |
| `spill` | Cuándo proponer el grupo siguiente: si nada cabe (`no_fit`) o también si la espera supera `waitSecs` (`wait`) | `{"on":"wait","waitSecs":1800}` (pregunta P7) |

Para dejar libre el PC se pone `pc` en el último grupo. En el repositorio de Aether se omite, porque `AGENTS.md:9` prohíbe compilar en él, salvo petición expresa (`AGENTS.md:11`). El coste es el total hasta terminar, no el precio por hora.

### 9.3 Regla de elección

**Elección sencilla, fase 2 (C16).**

1. **Filtros.** Se descarta la máquina que incumple una necesidad, un permiso, la clase de datos o una restricción. Un dato desconocido no cumple. Para un agente, el proveedor de su modelo también es un destino de los datos (sección 12.4).
2. **Destino.** La máquina que elijas o, si no dices nada, la habitual. Si no pasa los filtros, Aether lo explica y enseña las que sí; no la sustituye.
3. **¿Aquí o fuera?** La tarjeta muestra la última duración medida en cada sitio, o «sin medir». Decides tú.

**Colocación completa, fase 5 (C30).** Tras los mismos filtros:

1. **Grupo.** El primero que conserve alguna máquina.
2. **Cribas.** En cada criterio siguen las que no se alejan del mejor valor más de un 15 %, o de 30 segundos si es más. Si el mejor coste es cero, solo siguen las de coste cero. Sin historial, la criba de tiempo se omite y se indica.
3. **Empates.** Gana el PC; después, la que tenga la copia preparada o los datos; después, una propia; por último, el identificador menor.

Así, una ventaja menor de 30 segundos o del 15 % deja el trabajo en el PC. Ejemplo inventado, con tres máquinas en un mismo grupo: `nube-1` tardaría 28 min por 0,14 USD; `nube-2`, 40 min; `taller`, 31 min por 0 USD adicionales. El límite de tiempo, 28 × 1,15 = 32,2 min, excluye a `nube-2`; entre las otras dos, el coste decide por `taller`.

Pasar a un grupo de pago solo genera una propuesta, salvo que la política lo permita dentro de un tope (sección 13.8). La petición guarda las máquinas autorizadas; cualquier otra se niega a empezar.

### 9.4 Admisión

- **En el PC** sigue la cola actual, que siempre deja avanzar un trabajo, aunque falte memoria (`crates/aether-worktrees/src/resources.rs:87`). Es lo correcto con una persona delante.
- **En las demás, fase 2,** corre un trabajo pesado a la vez, es decir, cualquiera que no sea un agente.
- **En las demás, desde C30,** memoria y disco deben cumplir dos condiciones:

```
pide <= total      - reserva_sistema - suma(reservado)
pide <= disponible - margen          - suma(max(0, reservado_i - usado_i))
```

La segunda descuenta lo que ocupan otros programas. Se pide el mayor pico de los diez últimos éxitos más un 15 % o, sin historial, lo que declare `needs`; sin ninguno, el trabajo corre solo. La GPU se asigna entera. Si [Linux indica falta de memoria](https://docs.kernel.org/accounting/psi.html), no entra nada nuevo.

[systemd](https://www.freedesktop.org/software/systemd/man/latest/systemd.resource-control.html) aplica los límites; si la cuenta no dispone de ellos, la ficha dice «solo vigilado».

### 9.5 Esperar turno sin un servicio permanente

Cada supervisor espera su turno con el código actual de la cola, basado en archivos, que descarta los turnos de procesos muertos (`crates/aether-worktrees/src/semaphore.rs:214-287`). Cada cuenta tiene su carpeta, que [se vacía al reiniciar](https://specifications.freedesktop.org/basedir/latest/); en ella esperan también el `cargo` y el `npm` de sus agentes. En un equipo con dos cuentas pueden coincidir dos compilaciones, limitadas por la memoria de cada una.

El límite de tiempo de la unidad de systemd [incluye la espera](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html). Con `OOMPolicy=continue`, el supervisor puede escribir el recibo si un paso muere por falta de memoria.

### 9.6 Prioridades y reservas

En la fase 2 se atiende por orden de llegada. C30 añade:

- **Prioridades:** `interactive`, `normal` y `background`. Tras 10 minutos, nadie adelanta a la petición más antigua.
- **Cambio de máquina:** un intento en cola puede pasar a otra autorizada, sin gastar reintentos.
- **Reservas:** todo o nada, y caducan si el intento no arranca. Nunca se expulsa un trabajo en marcha.

Las series limitan cuántos elementos corren a la vez (C26). Para reservarte una máquina, la pones en pausa; reservar una hora futura se pospone.

### 9.7 Un portátil viejo como máquina

Sirve en la primera versión si se le instala Linux; con Windows, en la fase 8 (sección 29.1).

Impedir la suspensión exige un permiso que una cuenta sin sesión de escritorio [no tiene por defecto](https://github.com/systemd/systemd/blob/main/src/login/org.freedesktop.login1.policy). El alta incluye una orden de administrador, que se ejecuta una vez, para concederlo o desactivar la suspensión.

Sin conexión no se distingue un equipo suspendido de uno averiado: se dirá «sin contacto desde las 14:20». Vale para trabajos repetibles, no como responsable de un plan nocturno.

### 9.8 Estimaciones y progreso

Con tres o más casos comparables en 90 días se muestra un intervalo, «~19 min (16-24)»; con uno o dos, «una vez tardó 21 min»; con ninguno, «sin historial». Son comparables la misma receta, máquina, tamaño y estado de la caché. Una estimación nunca sirve de límite. «Queda» exige un total conocido y un 5 % hecho.

Las medidas empiezan en la fase 2 (C6), también en local, pero solo de las compilaciones que inicia Aether o `aether-worktrees verify`; las que un agente lanza por su cuenta no constan.

### 9.9 Telemetría y su presupuesto

Objetivos por comprobar:

- **Máquina sin trabajos ni conexión:** nada que medir y 0 procesos.
- **Trabajo en marcha:** lectura cada 5 s, con un máximo de 0,5 % de un núcleo y 10 MB. Solo se envía si alguien mira esa máquina.
- **Trabajo local en el PC:** duración y memoria máxima, sin procesos nuevos.

Se miden CPU, RAM, disco y red; desde C33, también uso, memoria, temperatura y vatios de la GPU, no el consumo total del equipo. Un dato ausente se muestra como `—`, con su motivo.

### 9.10 Cuánto se ha ahorrado

El ahorro es la mediana de la duración local comparable menos la suma de cola, envío, preparación, ejecución y vuelta. Sin tres casos locales, el trabajo se cuenta aparte. Los resultados negativos restan, y lo que no cabía en el PC no es ahorro. El resumen mensual añade el gasto y el coste fijo de tus máquinas.

[Volver al índice](#indice)

---

<a id="s10"></a>

## 10. Sincronización de código, datos y artefactos

El código, los resultados y los datos grandes viajarán por caminos distintos. El código va y vuelve con `git push` y `git fetch` por la misma conexión SSH, con los cambios sin confirmar. De los resultados solo vuelve lo que la receta marque, con un máximo de 100 MB por ejecución. Los datos grandes se suben una vez a un almacén. Nada recibido se integra ni se abre sin una acción tuya.

Todo es propuesta, salvo lo que cita código. C13, C14 y similares son unidades de la sección 26.

### 10.1 Un camino por tipo de contenido

| Contenido | Camino | Unidad y fase |
|---|---|---|
| Código y cambios sin confirmar, a una máquina tuya | `git push` a un repositorio propio de Aether en la máquina; vuelta con `git fetch` | C13, 2 |
| Commit ya publicado, a GitHub Actions | Ya está en GitHub | C7, 2 |
| Cambios sin confirmar, a GitHub Actions | Rama temporal con permiso propio; borrarla no borra su contenido (sección 17.4) | C17, 2 |
| Resultados | Por SSH; se reanudan y se comprueban con SHA-256 | C14, 2 |
| Entradas declaradas y datos en Hugging Face | Espacio de almacenamiento propio (*bucket*) | C29, 5 |
| Datos en otros almacenes | `rclone` o `restic`, solo si un caso lo exige | C35, 6 |
| Dependencias y cachés | No viajan: se crean en cada máquina | C15, 2 |
| Secretos | Solo por referencia (sección 12.3) | C12, 2 |

### 10.2 El código, paso a paso

Una **instantánea** es un commit privado con tus cambios sin confirmar. La **cuarentena** es un repositorio aparte, en el PC, donde lo recibido se comprueba y se ve sin ejecutarse ni entrar en tus ramas.

| N.º | Paso | Qué ocurre |
|---|---|---|
| 1 | Fijar | Se usa el commit exacto o se crea la instantánea con la lista de archivos que revisaste. Tu rama, tu índice y tus archivos no cambian |
| 2 | Comprobar | Si un archivo cambia mientras se lee, no se envía (`unstable_tree`). Se pregunta por rutas sensibles y por archivos nuevos de más de 10 MiB, o 100 MiB en total |
| 3 | Enviar | Solo viaja lo que falta. La máquina comprueba cada objeto y limita el tamaño |
| 4 | Preparar | La copia preparada (sección 11.4) pasa a ese commit y conserva `target` |
| 5 | Volver | Los commits llegan a la cuarentena |
| 6 | Integrar | Aether enseña las diferencias. Tras tu sí, avanza la rama solo si no ha cambiado |

Órdenes centrales, comprobadas el 27-12-2026 con Git 2.52 en Windows y repositorios locales; falta probarlas con una clave SSH restringida real:

```
# enviar
git push --no-verify --no-follow-tags --recurse-submodules=no ssh://aether@taller/<proyecto> \
  <commit>:refs/aether/in/<id>
# volver, dentro de la cuarentena
git -c fetch.fsckObjects=true fetch --no-tags --no-write-fetch-head ssh://aether@taller/<proyecto> \
  refs/aether/out/<intento>:refs/aether/in/<intento>
# calcular e integrar
git merge-tree --write-tree --merge-base=<instantánea> <rama> <commit-del-agente>
git merge --ff-only --no-overwrite-ignore <resultado>
```

**La primera entrega envía todo el historial** y la tarjeta lo avisa. Las rutas sensibles se buscan también en commits antiguos, con la lista que ya existe (`src-tauri/src/aether/push_safety.rs:23-29`), porque un `.env` borrado hace meses sigue ahí. En este repositorio ocupa 54 MB (medido), unos 25 segundos a 20 Mbps; los envíos siguientes tardarían menos de uno. Un envío cortado empieza de nuevo.

**Si aún tienes cambios sin confirmar cuando vuelve el resultado:**

| Situación | Qué ocurre |
|---|---|
| El agente tocó otros archivos | La rama avanza y tus cambios siguen intactos |
| Tocó un archivo que tienes sin confirmar, aunque sean otras líneas | Git se niega a avanzar. Aether lo detecta antes, nombra los archivos y ofrece dos salidas: confirmar tus cambios y recalcular, o dejar el resultado en cuarentena. Si queda un conflicto, se enseña |
| Creó un archivo que tú tienes ignorado | Git se niega y tu archivo se conserva |

La instantánea nunca entra en tu historial: el único padre del resultado es tu rama.

**El `/merge` actual no basta:** usa `git merge --no-ff` (`src-tauri/src/aether/dispatch/integrate.rs:313`), que puede sobrescribir archivos ignorados, incluso con `--no-overwrite-ignore` (comprobado). C3 adopta `--ff-only`, como ya hace la noche (`src-tauri/src/aether/workbench/night/trees.rs:412-431`).

### 10.3 Casos especiales

| Caso | Primera versión |
|---|---|
| Submódulos o Git LFS | Se rechaza el envío, con el motivo (pregunta P30) |
| Carpeta sin Git | Aether ofrece crear un repositorio local. Si no aceptas, el proyecto solo trabaja en local, con una misión por carpeta (C3) |
| Clon superficial | Se pide completarlo: la versión de Aether cuenta los commits (`src-tauri/build.rs:37`) |

### 10.4 Entradas y salidas declaradas

```json
{"outputs":[
  {"name":"informe","paths":["out/informe.md"],"policy":"bring","required":true,"maxMb":50},
  {"name":"modelo","paths":["out/modelo/**"],"policy":"offer","required":true,"keepDays":14},
  {"name":"intermedios","paths":["tmp/**"],"policy":"never","required":false}]}
```

`bring` vuelve sola, `offer` espera a que la pidas y `never` no vuelve. Si falta una salida obligatoria, el resultado es `failed`. El recibo, el final del registro y los commits de un agente son siempre obligatorios, y una máquina alquilada solo se borra cuando están en un almacén. Lo no declarado se muestra y se pierde al borrar una máquina alquilada; la tarjeta lo advierte antes. Los nombres recibidos se validan con las reglas de Windows (sección 12.7), porque Git no lo hace al recibir.

Las entradas (`inputs`) llegan con C29; hasta entonces, la receta que las use se rechaza con un mensaje claro. Llevarán siempre una versión exacta (T6.3).

### 10.5 Por qué no baja nada grande sin pedirlo

1. Una salida `bring` que supere los 100 MB por ejecución, o su `maxMb`, pasa a `offer` con un aviso; la ejecución sigue siendo `ok`.
2. Lo ofrecido queda en la máquina, o en el almacén si es temporal, con tamaño, caducidad y coste.
3. Una descarga manual muestra antes bytes y duración estimada.
4. Se anota cada transferencia hecha por Aether: «A tu PC: 1,2 MB de resultados; 0 de datos».

El piloto de Actions ya rechaza archivos fuera de la lista aprobada (`src-tauri/src/aether/cloud/evidence.rs:89-111`).

### 10.6 Datos grandes

| Situación | Herramienta | Motivo |
|---|---|---|
| Están o pueden estar en Hugging Face | `hf` | [Solo sube los fragmentos nuevos](https://huggingface.co/docs/hub/xet/deduplication) |
| Nacen en el PC, cambian o son muchos archivos | `restic` | Cifra, no repite fragmentos y [retoma copias interrumpidas](https://restic.readthedocs.io/en/stable/faq.html) |
| Pocos archivos fijos | `rclone` | Archivos normales. [No reanuda subidas](https://github.com/rclone/rclone/issues/87) |

Cada versión es inmutable. Cada conjunto de datos tendrá su propio repositorio de `restic`, porque [una clave abre el repositorio entero](https://restic.readthedocs.io/en/stable/100_references.html), y una máquina alquilada solo recibe la de su conjunto. Perder la contraseña [impide leer los datos](https://restic.readthedocs.io/en/stable/030_preparing_a_new_repo.html): Aether exigirá confirmar una segunda copia.

| Subida contratada, al 85 % (estimación) | 100 GB | Cambio de 5 GB |
|---|---|---|
| 10 Mbps | 26,1 h | 78 min |
| 50 Mbps | 5,2 h | 16 min |
| 100 Mbps | 2,6 h | 8 min |
| 1.000 Mbps | 16 min | 0,8 min |

Tu velocidad real es la pregunta P22. Los bytes que faltan cuentan al elegir máquina, y una de pago no se crea hasta que los datos estén en el almacén. A veces conviene copiar desde el origen, reducir los datos o no enviarlos.

### 10.7 Dónde guardarlos

**Recomendación (pregunta P21), con precios del 27-12-2026:**

- **Hasta 100 GB y con Hugging Face Jobs:** su espacio privado, [incluido en la cuenta gratuita](https://huggingface.co/docs/hub/storage-limits).
- **Más datos o varias nubes:** [Backblaze B2](https://www.backblaze.com/cloud-storage/pricing) hasta unas cuatro lecturas completas al mes, y [Cloudflare R2](https://developers.cloudflare.com/r2/pricing/) si se lee más. Por 100 GB, B2 cuesta 0,63 USD al mes con hasta tres lecturas y 1,63 con cuatro; R2, 1,67 en el supuesto de T13.4.

La comparación completa está en T13. Cada máquina recibirá un permiso limitado a su carpeta ([R2](https://developers.cloudflare.com/r2/api/s3/temporary-credentials/), [B2](https://www.backblaze.com/docs/cloud-storage-application-keys)), no la clave de la cuenta. Con un precio de salida desconocido no hay elección automática.

### 10.8 Caché por máquina y retención

Cada máquina guarda una copia de solo lectura por versión; no habrá caché distribuida. Si falta espacio, se borran primero los resultados con copia comprobada, después los datos con otra copia y por último las cachés de compilación. Una copia única nunca se borra sola.

Plazos iniciales (propuesta); los demás están en la sección 7.4:

- **Conjunto de datos con nombre:** sin caducidad; se muestra su coste mensual.
- **Datos subidos para un único trabajo:** 7 días.
- **Puntos de control:** los tres últimos y el mejor, salvo que la receta diga otra cosa.
- **Código recibido:** 48 horas, salvo la última referencia; sin ella se reenviaría todo el historial.

### 10.9 Marcas de privacidad

Cada proyecto y cada conjunto de datos lleva una clase: `public`, `private` o `restricted`; sin marca es `private`. La sección 12.4 fija a qué máquinas puede ir cada una (preguntas P9 y P10). El proveedor del modelo de un agente también recibe los datos que este lee. Una salida hereda la clase más estricta de sus entradas y solo una persona puede rebajarla.

[Volver al índice](#indice)

---

<a id="s11"></a>

## 11. Gestión de entornos

El entorno normal será el nativo, con las versiones que ya declara el proyecto; un contenedor es una opción, no un requisito. Aether comprobará el entorno antes de ejecutar, instalará solo lo aprobado y guardará por separado lo pedido y lo encontrado. La garantía es «mismas herramientas», no «mismos bytes» en el resultado. Todo es propuesta y corresponde a la unidad C15, de la fase 2, salvo donde se indica otra.

### 11.1 Clases de entorno

| Clase | Cuándo conviene | Límite | Llega |
|---|---|---|---|
| `native` | Por defecto. Necesario en Windows y macOS y para probar terminal o escritorio | Las bibliotecas del sistema son las de la máquina | Fase 2 |
| `container` | Nubes que solo aceptan imágenes, o Linux con dependencias difíciles. Imagen fijada por su huella | No prueba un `.exe` ni aísla código ajeno (sección 12.4) | Fase 5, con Hugging Face Jobs (C29) |
| `devcontainer` | El proyecto ya tiene `devcontainer.json` | [Una de sus órdenes se ejecuta fuera del contenedor](https://containers.dev/implementors/json_reference/) | Fase 8, si un proyecto real lo trae |
| `nix` | El proyecto ya tiene `flake.nix` | Sin Windows nativo | Igual que la anterior |

Los archivos de bloqueo (`Cargo.lock`, `package-lock.json`, `uv.lock`) mandan en las dependencias, y los pasos impiden cambiarlos, con `--locked` o `npm ci`. Un entorno virtual de Python se crea en cada máquina y nunca se copia.

**Docker no conviene** para programas de Windows o macOS (como el ejecutable de Aether), para probar un terminal, con poca memoria ni cuando el proyecto ya fija sus versiones.

### 11.2 Ciclo de comprobar y preparar

1. **Comprobar (`probe`).** Órdenes de solo lectura, solo para las herramientas que pide la receta.
2. **Mostrar** qué falta y cuánto se descargará, si se conoce.
3. **Preparar (`prepare`).** En una máquina dada de alta se instala, sin privilegios de administrador, lo que declara la receta; aprobar la ejecución lo autoriza. En el PC se pregunta siempre. Visual Studio, Xcode y los paquetes del sistema no se instalan: el intento falla con la clase `needs_user` y la orden que debes ejecutar.
4. **Comprobar otra vez.** Una diferencia es un fallo de clase `environment` y no se envía al agente como error de su código.
5. **Registrar** lo pedido y lo encontrado en el recibo (T6.8).

La primera preparación se hace antes de aprobar una noche o un alquiler, con el usuario delante. Las variables pasan por una lista permitida, como en el verificador actual (`src-tauri/src/verify/exec.rs:48-54`). Las dependencias ejecutan código ajeno al compilar, así que la cuenta que compila no debe guardar sesiones ni secretos (sección 12.4).

### 11.3 Lo pedido y lo observado

| | `env_id` | `env_seen` |
|---|---|---|
| Qué es | Huella de lo que se pidió | Lista de lo que se encontró |
| Contenido | Clase, sistema, arquitectura, versiones, imagen y nombres de variables | Versión exacta de herramientas, compilador de C, libc, sistema y controlador de GPU |
| Para qué sirve | Buscar una copia preparada y comparar tiempos | Explicar por qué algo falla solo en una máquina |

Si la receta pide `stable`, `env_id` no cambia aunque la herramienta se actualice. El recibo indicará «entorno no fijado», y la copia preparada se tratará como vacía si lo encontrado difiere de la última vez. Aether está hoy en ese caso: el piloto de Actions ejecuta `rustup default stable` (`.aether/cloud.json:16`, `:39`). La unidad C1, de la fase 1, creará [`rust-toolchain.toml`](https://rust-lang.github.io/rustup/overrides.html) si aceptas fijar la versión (pregunta P16).

Los archivos de bloqueo se anotan aparte: dentro de `env_id`, cada dependencia nueva empezaría con una copia vacía. Las versiones del entorno son las del repositorio; no hace falta otro catálogo.

### 11.4 Persistente o efímero

| | Copia preparada | Entorno limpio |
|---|---|---|
| Dónde | Máquinas propias | Máquinas alquiladas, código ajeno y versiones que se publican |
| Clave | Proyecto, confianza, plataforma y `env_id` | Ninguna |
| Qué conserva | Código, `target`, `node_modules` y lo que indique `keep` | Nada, salvo `sccache` si compensa |
| Uso | Un trabajo a la vez | Una por intento |

`target` no se copia entre máquinas: Cargo decide qué recompilar [por las fechas de modificación](https://doc.rust-lang.org/nightly/nightly-rustc/cargo/compiler/fingerprint/index.html), y una fecha falsa puede ocultar un cambio.

Si la receta lo pide en `recheck`, las pruebas que fallan en una copia preparada, y solo esas, se repiten una vez en una copia limpia, dentro del mismo intento. Si pasan, el veredicto es `passed_flaky` (sección 8.3).

### 11.5 Controladores y GPU

El controlador pertenece a la máquina; CUDA y las bibliotecas, al entorno. Un contenedor [también necesita el controlador instalado](https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/latest/install-guide.html). Aether nunca instala controladores: desde C33, en la fase 6, comprueba la compatibilidad antes de pagar, prueba la GPU al encender y exige una prueba corta del propio programa antes de un alquiler largo (sección 18.4). Por ejemplo, NVIDIA pide [controlador 525 o posterior con CUDA 12 y 580 o posterior con CUDA 13](https://docs.nvidia.com/deploy/cuda-compatibility/latest/minor-version-compatibility.html).

[Volver al índice](#indice)

---

<a id="s12"></a>

## 12. Estrategia de seguridad

Una máquina recién añadida no podrá ver nada: cada proyecto, dato y secreto se concede aparte. Dentro de una misma cuenta del sistema no hay separación entre trabajos. Por eso cada máquina dada de alta será una cuenta: un equipo que compile y aloje agentes tendrá dos. Todo es propuesta, salvo lo que cita código.

### 12.1 Qué se protege y de quién

Se protegen el código, las sesiones y claves, el dinero (sección 13), el PC frente a los archivos que vuelven y tus decisiones frente a textos hostiles. El PC es el punto más sensible: quien controle su sesión controla todas las máquinas.

### 12.2 Punto de partida en el código actual

Se reutilizan el entorno por lista permitida (`src-tauri/src/verify/exec.rs:50-54`) y la comprobación exacta de las descargas (`src-tauri/src/aether/cloud/evidence.rs:89-111`).

C2 (host de terminales, fase 1) cerrará tres huecos:

- El host hereda casi todo el entorno del PC (`src-tauri/src/terminal/client.rs:816-833`) y solo retira a cada terminal tres claves (`src-tauri/src/terminal/host.rs:115-120`). Se ampliará esa lista; la consola conservará su entorno.
- `host.json` guarda la clave del host con los permisos por defecto (`src-tauri/src/terminal/protocol.rs:109-116`).
- La clave del puente MCP viaja en los argumentos del proceso (`src-tauri/src/aether/mcp_bridge.rs:123-129`), visibles a menudo para otros usuarios.

C21 (preparación de los cinco CLI) aplicará la lista estricta a los agentes autónomos y remotos.

### 12.3 Los seis mecanismos

| Mecanismo | Regla |
|---|---|
| 1. Clave SSH por origen y destino | Se crea en el origen y solo admite órdenes de Aether. Si cambia la huella del servidor, la máquina pasa a `blocked` |
| 2. Permiso por máquina y proyecto | Compilar, alojar agentes, publicar ramas temporales o dirigir planes. Sin permiso, denegado |
| 3. Clase de datos | `public`, `private` o `restricted`; sin marca, `private` (pregunta P9) |
| 4. Entorno y secretos | Solo variables permitidas; la petición nombra los secretos, sin su valor |
| 5. Límites | Vale el más estricto entre proyecto, máquina, petición y trabajo padre |
| 6. Recibo y auditoría | Todo intento acaba en un recibo; toda acción se anota antes |

El PC comprueba los mecanismos 2, 3 y 5 antes de enviar, y la máquina los repite con las reglas que recibió en el alta o desde «Permisos» (sección 6.9). Eso detecta errores y limita al responsable de un plan; no protege de quien tenga la clave. Todo viaja cifrado por SSH y Aether no escucha en la red de la máquina.

**Clave SSH.** La máquina la acepta con `restrict` y una orden forzada, sin reenvío de puertos (T6.5). El PC usa solo esa clave y su propio archivo de huellas: `-F none -o IdentitiesOnly=yes -o ForwardAgent=no -o StrictHostKeyChecking=yes`. Esto evita errores y terminales libres. No contiene a quien robe la clave: puede ejecutar código con esa cuenta y salir a otros equipos.

**Huella del servidor.** En un equipo propio la confirmas en el alta. En Google se lee por la API si se activan los [atributos de invitado antes del primer arranque](https://docs.cloud.google.com/solutions/connecting-securely). Sin un canal seguro para leerla, como en RunPod, Aether no usa SSH.

**Secretos.** El valor viaja por la entrada estándar de `aether-node recv`, que lo deja en memoria (`$XDG_RUNTIME_DIR/aether/<run>/`, modo `0600`). El supervisor lo lee al empezar el paso y lo borra; lo no usado dura 10 minutos. Si un plan entregado debe repetir ese paso, el secreto queda en la cuenta responsable y la tarjeta lo dice. En una nube no se usan los metadatos, que [puede leer cualquier proceso](https://docs.cloud.google.com/compute/docs/metadata/overview), y la máquina se crea sin cuenta de servicio.

### 12.4 Confianza de la máquina y del código

El nivel se asigna a cada oferta, no a la marca:

| | Propia (`own`) | Nube conocida (`known_cloud`) | Mercado (`market`, fase 8) |
|---|---|---|---|
| Datos máximos | `private`; `restricted` si nombras la máquina | `private`, con permiso (P10) | `public` |
| Código ajeno | En una cuenta sin sesiones ni secretos | En máquina temporal sin secretos | Igual |
| Agentes | Sí | Con suscripción, solo con disco persistente; si no, clave de API | Nunca |
| Claves | Las necesarias | Con tope y caducidad | Ninguna |

**Una máquina es una cuenta.** «Código ajeno» incluye las dependencias que se ejecutan al instalar o compilar. Una dependencia comprometida podría leer las sesiones de su cuenta. Por eso un equipo puede darse de alta varias veces, con una orden de administrador por cuenta y sin `sudo`:

| Cuenta de ejemplo | Para qué | Qué no guarda |
|---|---|---|
| `taller` | Compilar y probar | Sesiones, claves ni secretos |
| `taller-agentes` | Agentes, con sus sesiones | Claves que gasten, publiquen o abran otras máquinas |
| `taller-planes` | Dirigir planes con el PC apagado | Sesiones; nunca ejecuta agentes ni trabajos |

El código sin revisar irá a GitHub Actions, con permiso de solo lectura (`.github/workflows/aether-cloud.yml:82-91`), hasta que haya aislamiento en contenedor.

**El proveedor del modelo es otro destino.** Los agentes y el chat le envían lo que leen. Un proyecto `restricted` no admite agentes, ni que el chat lea sus registros, sin autorización expresa que nombre al proveedor. Un conjunto de datos `restricted` nunca comparte repositorio de `restic`.

**Historial y ramas.** La primera entrega lleva todo el historial, también los archivos borrados. La tarjeta lo dice, y las rutas sensibles se buscan en todo él, sin garantía de encontrarlas. Publicar una rama temporal exige permiso y se avisa cada vez (P11). Borrarla no borra su contenido: [sus commits siguen accesibles](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository). En un repositorio público queda publicada para siempre.

### 12.5 Qué concede dar de alta una máquina

Concede leer su inventario y su salud y proponerla como destino; ningún proyecto, dato, sesión ni secreto, ni entrar en otras máquinas o en el PC. Dirigir planes es un permiso aparte, que da acceso a las máquinas de ese plan con una clave para cada una. Impedir la suspensión o apagar el equipo exige otro permiso, dado en el alta.

Ningún agente, receta o archivo de un repositorio podrá, a través de Aether, añadir una máquina ni ampliar un permiso. Un agente con terminal puede hacer todo lo que permita su cuenta del sistema, también en el PC (12.11).

### 12.6 Sesiones de los CLI

Iniciarás sesión con la orden oficial, en el servidor. Aether no copiará, guardará ni repartirá sesiones: Anthropic [lo prohíbe a terceros](https://code.claude.com/docs/en/legal-and-compliance), y OpenAI limita `auth.json` a [infraestructura privada de confianza](https://learn.chatgpt.com/docs/auth/ci-cd-auth). En máquinas temporales solo habrá claves de API con tope; para Claude es prudencia de Aether, no una prohibición (sección 16.2).

Cualquier proceso de la cuenta puede leer la sesión, también lo que un agente compile allí. Aceptar ese riesgo es condición para alojar agentes (P12).

### 12.7 Lo que vuelve

Todo entra en cuarentena, con tamaño y SHA-256, que demuestra que llegó íntegro, no que su origen sea honesto. Antes de crear nada, cada componente de la ruta se comprueba con las reglas de Windows. Se rechazan rutas absolutas, `..`, `\`, `:`, enlaces, caracteres de control, nombres reservados, punto o espacio final, nombres que solo difieran en mayúsculas y nombres no pedidos. Después se comprueba que la ruta final sigue dentro de la cuarentena. El código viaja por Git, con objetos comprobados y tamaño máximo (sección 10.2).

- Aether no ejecuta ni carga nada de lo recibido, y cada resultado muestra su máquina, commit y receta.
- Una rama remota no se compila ni se prueba en el PC sin pedirlo.

### 12.8 Instrucciones hostiles en archivos, registros y resultados

Aether no siempre detectará un texto malicioso, así que limita lo que puede provocar:

1. **Plan fijo.** Se aprueba antes de leer resultados, y el texto no crea pasos.
2. **Texto marcado.** Los registros llegan recortados, sin los secretos conocidos y marcados `untrusted`, como hoy el historial (`src-tauri/src/aether/chat_history.rs:72`).
3. **Tarjeta mientras el texto siga presente.** Toda acción pide tarjeta mientras el texto remoto leído, o una respuesta posterior, siga en el historial que recibe el modelo, hoy de 12 turnos (`src-tauri/src/aether.rs:147`). Una conversación nueva lo termina.
4. **Agentes sin permisos propios.** La puerta `aether_run` (C39, fase 7) empieza sin nada delegado: el agente propone y no gasta (P13).
5. **Configuración ejecutable.** `.claude/`, `.mcp.json`, `.codex/`, `.opencode/`, `opencode.json`, `AGENTS.md`, `CLAUDE.md`, `.husky/`, `.envrc`, `package.json`, `.cargo/config.toml`, los flujos de CI y las recetas se comparan con la versión aprobada; si difieren, se pregunta. Es una ayuda, no una barrera.

**Aprobar una receta autoriza cualquier código de ese proyecto en esa máquina**, porque los guiones y las pruebas salen del commit. Sin tarjeta solo se admite en cuentas sin sesiones, claves ni secretos, y una ejecución con `secrets` siempre la pide.

Sin nadie delante, `claude -p` [ejecuta los hooks del proyecto y conecta los servidores de `.mcp.json` sin preguntar](https://code.claude.com/docs/en/headless). Anuncia que dejará de hacerlo y de usar la suscripción, así que C21 fijará la versión de cada CLI.

Nunca serán automáticos: subir un tope, cambiar la política, añadir una máquina o un proveedor, conceder secretos, borrar resultados sin recoger, integrar ni publicar una versión.

### 12.9 Auditoría

Hoy, si la acción no puede anotarse, no se ejecuta (`src-tauri/src/aether.rs:6195-6213`). `run_events` guardará dos años quién hizo cada aprobación, envío, publicación, cambio de permiso, uso de un secreto (solo su nombre), integración y borrado. No prueba nada frente a quien controle el PC o una máquina que mienta.

### 12.10 Revocar y rotar

**Baja de una máquina:**

1. Pasarla a `removing`: deja de recibir trabajo.
2. Mostrar qué proyectos, sesiones, secretos y datos tuvo.
3. Retirar de las demás máquinas las claves que esta tenía, y cambiar el tema de avisos y los permisos de almacenes.
4. Recoger lo pendiente y detener sus trabajos o, si no contesta, ofrecer darlos por perdidos.
5. Quitar su clave y comprobar que ya no permite entrar.
6. Si es alquilada, borrarla y confirmarlo con el proveedor.
7. Listar lo que debes rotar y las sesiones que debes cerrar desde tu cuenta.

Si no contesta, el 4 y el 5 quedan «pendiente», nunca «hecho», y solo tú puedes terminar la baja. Ante un robo, el 3 y el 7 van justo después del 1.

**Rotación.** En una baja, ante una sospecha o si un secreto aparece en un registro, se crea otra clave y se confirma que la antigua falla.

**Pérdida del PC.** Las claves SSH no se copian: se crean otras. Conserva otra vía de acceso para retirar las antiguas.

### 12.11 Lo que la primera versión no protege

| Límite | Consecuencia | Qué lo mejora |
|---|---|---|
| Trabajos en la misma cuenta | Uno puede leer sesiones, alterar `authorized_keys` o falsificar su recibo | Cuentas separadas; contenedor, en la fase 8 o antes de alojar código sin revisar |
| Agente con terminal | Puede inventar una aprobación o cambiar un plan guardado en su cuenta. En el PC corre con tu usuario, junto a la política, `runs.db` y las claves SSH | Dirigir planes desde otra cuenta; en el PC, nada todavía |
| Salida de red libre | Un programa puede enviar fuera lo que lea | Salida controlada, fase 8 |
| Claves dentro del trabajo | El programa puede copiarlas | Un intermediario, cuando código ajeno necesite una API |
| Máquina que miente | Inventario o resultados falsos | Reconstruir en una de confianza lo que se publica |

[Volver al índice](#indice)

---

<a id="s13"></a>

## 13. Gestión de costes

Aether limitará lo que autoriza. El corte de tiempo lo debe imponer el proveedor. Un saldo prepagado solo limita los conceptos que cubre si no hay recarga ni crédito; el importe de la factura no está garantizado. Por eso no habrá alquiler automático sin ese corte. El permiso llega en la fase 2 y el resto, en la fase 5 con C28, la unidad de dinero. Hasta entonces, un repositorio privado solo usará GitHub Actions sin método de pago o con un presupuesto de GitHub que detenga el uso. Todo es propuesta, salvo lo que cita código. Los precios, del 27-12-2026 y sin impuestos, están en T13.

### 13.1 Situación actual

Los presupuestos actuales miden después de gastar y, sin precio conocido, responden que todo está en orden (`src-tauri/src/persistence/budgets.rs:83-92`). Al alquilar se aplicará la regla contraria: sin precio, no hay máquina.

### 13.2 El permiso

El permiso viaja completo dentro de la petición y no se renueva. Fija el tiempo activo, el tiempo de máquina alquilada, la hora a partir de la cual nada puede seguir en marcha y el importe máximo (T6.9). La máquina solo puede reducirlo, y lo aplica aunque el PC esté apagado o el proveedor tarde en publicar el gasto. Pertenece a la ejecución: cada intento recibe lo que consumieron los anteriores y dispone solo del resto.

Con el PC apagado no se alquila una máquina de sustitución. Permitirlo será una opción de C37 (RunPod, fase 6) y exigirá guardar en una máquina propia una clave capaz de gastar (pregunta P8).

### 13.3 La ventana, con un ejemplo

La ventana es el tiempo máximo de máquina que cabe en el tope:

```
ventana = (tope / 1,10 − coste fijo) / precio por hora
reserva = (tiempo pedido × precio por hora + coste fijo) × 1,10
```

El 10 % es un margen propuesto, sin medir. Ejemplo con un tope de 10 USD y una `g2-standard-4` de Google en Iowa, con disco de 100 GiB:

| Concepto | Importe |
|---|---|
| [Máquina con GPU L4](https://cloud.google.com/products/compute/pricing/accelerator-optimized) | 0,706832 USD/h |
| [IPv4 en uso](https://cloud.google.com/vpc/network-pricing) | 0,005000 USD/h |
| [Disco](https://cloud.google.com/compute/disks-image-pricing), 100 × 0,000136986 | 0,013699 USD/h |
| **Precio por hora** | **0,725531 USD/h** |
| Salida de resultados, con el nivel de red estándar | 0 hasta 200 GiB al mes |
| **Coste fijo:** disco retenido 72 h | **0,986299 USD** |

La ventana es (10 / 1,10 − 0,986299) / 0,725531 = **11,17 horas (redondear hacia abajo al programar el corte)**. Si la máquina se necesita 9,5 horas, el coste estimado es 7,88 USD y se reservan 8,67. En Hugging Face Jobs, sin coste fijo, el mismo tope da 11,36 horas de una L4.

Para una máquina con estado se programa detener, no destruir (T14.3): si termina antes de su hora con el PC apagado, queda detenida y el disco sigue cobrándose hasta que se concilie y se borre el disco. La tarjeta y `/ausencia` lo dicen.

### 13.4 Reservas y topes

Antes de llamar al proveedor, una sola transacción comprueba los topes de la política aprobada y apunta la reserva (T7.3).

- **Topes iniciales (propuesta):** 10 USD por plan, 12 por día y 60 por mes, con las máquinas fijas incluidas (pregunta P5). Sin un tope global en la moneda del proveedor no se alquila.
- **Reserva abierta:** cuenta entera en todos los periodos hasta que consta que ya no existen la máquina, su disco ni su dirección. Después cuenta lo mayor entre lo estimado y lo facturado.
- **Plan entregado:** reserva completo su importe. Las series y pruebas cortas comparten el tope de su plan.
- **Tope superado:** se bloquea el gasto nuevo; nunca se borran datos.

### 13.5 Hasta tres apagados, según el destino, y un barrido

| Mecanismo | Dónde existe | Cuándo no basta |
|---|---|---|
| Supervisor del intento | Donde corre `aether-node` | Muere el supervisor |
| Temporizador del sistema, instalado como administrador | Google | Sistema bloqueado |
| Corte del proveedor | Destinos con `hard_stop: provider` | El disco puede seguir cobrándose |
| Barrido por etiqueta, al abrir Aether y cada hora mientras quede algo alquilado | El PC | El PC sigue apagado |

En un equipo propio se detiene el trabajo, no el equipo. El barrido borra solo lo que creó Aether y con los resultados comprobados; por lo desconocido pregunta. `/gasto` ofrecerá «Detener todo lo alquilado», con la lista de lo que se perdería, y `/equipos`, «apagar y borrar».

### 13.6 Qué garantiza cada proveedor

| Destino | Corte de tiempo | Tope en dinero del proveedor | Al terminar |
|---|---|---|---|
| GitHub Actions | Sí, 6 h por trabajo como máximo | Presupuesto que detiene el uso | Nada que borrar |
| Hugging Face Jobs | Sí, con un solo intento y espera limitada | Saldo prepagado, sin recarga automática | El disco se descarta |
| Google Compute Engine | Sí, con hasta 30 s de retraso | Ninguno | Borrar, o detener y pagar el disco |
| RunPod | Sí, normalmente en unos 90 s | Saldo prepagado, sin recarga automática | Se borra solo; tras el corte, lo borra Aether |
| Hetzner | No | Ninguno | Cobra hasta borrarlo: solo servidor fijo |

Las fuentes y los ajustes están en T13.2. Si el saldo no cubre la reserva, no se alquila. Sin corte del proveedor no hay alquiler automático ni se muestra un máximo garantizado; esta regla no es configurable.

### 13.7 Lo que pagarás aunque no alquiles nada

| Concepto | Al mes |
|---|---|
| Equipo tuyo encendido | Vatios × 0,73 = kWh; Aether no lo mide |
| Servidor de 16 GB, para compilar | [59,49 EUR en Hetzner](https://www.hetzner.com/cloud/regular-performance/); unos 111 USD en Google |
| Servidor de 4 GB, solo para agentes | 16,99 EUR en Hetzner; unos 31 USD en Google |
| Validar Compute en GitHub | 0 en un repositorio público; en uno privado, unos 1,21 USD por ronda, con 12 USD mensuales incluidos en la hipótesis de T13 |
| Suscripciones de modelos | Las que ya tienes |
| Restos de un alquiler | 10 USD por un disco de Google de 100 GiB; otros, en T13.5 |

La ronda supone 75 minutos en Windows y 76 en Linux, hasta que E0 (prueba en GitHub) los mida. Con tres a cinco rondas por unidad, las fases 1 a 4 costarían de 94 a 157 USD, sin descontar lo incluido.

El coste mensual de cada máquina fija se pide en el alta y aparece en `/gasto`; sus trabajos muestran «0 USD adicionales». El servidor de Google exigiría subir el tope mensual de 60 USD.

Un disco retenido caduca a las 72 horas (propuesta), salvo que guarde resultados sin recoger: entonces Aether avisa y no lo borra. Un precio ausente o con más de 7 días impide alquilar (propuesta). Cada moneda tiene su tope, sin conversiones.

### 13.8 Confirmaciones y política de autonomía

| Nivel | Ejemplos |
|---|---|
| 0. Se hace y se anota | Consultar, estimar, cancelar lo propio, lanzar una receta aprobada en una cuenta autorizada |
| 1. Se hace y se avisa | Otro intento dentro del mismo permiso |
| 2. Tarjeta Sí/No | Alquilar, enviar un proyecto a un destino nuevo, añadir o quitar una máquina |
| 3. Tarjeta «Autorizar» | Perder resultados, subir un tope, ampliar la política, crear un recurso permanente |

Las dos tarjetas existen hoy (`src-tauri/src/tui/chat/selector.rs:45`, `:51`). La de alquiler mostrará oferta, precio con su fecha, ventana, coste estimado, importe reservado, hora de fin, lo que seguirá cobrándose y qué datos salen del PC. Con un agente llevará dos líneas: «Máquinas», con su máximo, y «Modelos», con el tope que declares de esa cuenta o «sin tope conocido». Sin declararlo, un agente autónomo con clave de API no empieza en una máquina alquilada.

La política es el archivo `compute.json` (T6.9). Un cambio solo vale tras confirmarlo; un proyecto puede restringirla, nunca ampliarla, y ningún agente puede aplicarla a través de Aether. Sin tarjeta solo se admiten cuentas sin sesiones, claves ni secretos (sección 12.8); al principio, todo alquiler la pide (pregunta P6). `/autonomy stop` también impedirá iniciar trabajos y alquileres, y enumerará lo que sigue en marcha.

### 13.9 Historial

Cada importe se guardará como estimado, facturado o desconocido. La diferencia corregirá el margen del 10 %.

### 13.10 Lo garantizado, lo estimado y lo que no se controla

| Garantizado | Estimado | No controlable por Aether |
|---|---|---|
| El proveedor aplica el corte con su tolerancia, si lo ofrece | Coste total antes de lanzar | Factura final, impuestos y descuentos |
| El saldo limita el consumo cubierto si el proveedor bloquea el sobregiro | Duración del trabajo | Recursos creados fuera de Aether |
| No se alquila sin precio, reserva y tope libre | Tráfico de salida | Cambios de precio y errores del proveedor |
| Dos peticiones no reservan el mismo dinero, y los reintentos no lo amplían | Coste de los modelos | Lo que gaste un programa con una clave sin tope |

El tope de una clave de API se fija en la cuenta de su proveedor y tampoco es inmediato, como [advierte OpenAI](https://developers.openai.com/api/docs/guides/spend-limits).

[Volver al índice](#indice)

---

<a id="s14"></a>

## 14. Recuperación frente a fallos

Un trabajo entregado a otra máquina seguirá aunque se cierre Aether, se apague el PC o se corte la red, porque su estado está en el disco de la máquina que lo ejecuta. Si muere el proceso o la máquina, solo se conserva lo guardado: el último punto de control o nada. Aether dirá cuál de los casos ocurrió y nunca tomará la falta de respuesta como un final. Todo es propuesta, salvo lo que cita código.

### 14.1 Reconectar no es recuperar

| Texto en pantalla | Condición para mostrarlo |
|---|---|
| «Reconectado: el proceso nunca se detuvo» | Mismo intento, unidad del sistema, `boot_id` (identificador de arranque) y hora de arranque |
| «Reanudado desde las 03:45: se perdieron 12 min» | Intento nuevo que cargó un punto de control comprobado |
| «Reiniciado desde cero: se perdieron 3 h 10 min» | Intento nuevo sin punto de control |
| «Conversación reabierta en un proceso nuevo» | El CLI retomó su sesión, pero el proceso anterior terminó |

Los textos para lo incierto, como «Sin contacto desde las 02:14: no se sabe si sigue», están en la sección 8.6.

### 14.2 Reconciliación

Al abrir Aether o recuperar el enlace, el PC consulta los intentos sin final, pregunta por los desconocidos y compara los alquileres con el proveedor. Para un plan entregado **consulta al responsable, no lo sustituye**. En la máquina responsable, un temporizador de usuario llama a `aether-node tick` al arrancar y cada dos minutos mientras haya planes abiertos; también se concilia al terminar una unidad. No hace falta que el PC vuelva para despertar el plan.

Primero se busca el recibo. Si no está, se distinguen tres casos: no llegó a empezar, sigue en curso o se interrumpió. Un cerrojo libre no basta para elegir. La tabla T14.1 especifica las pruebas y la acción en cada caso.

**Cambiar de máquina.** Antes de cambiar, exigir un final comprobado o la retirada confirmada del intento anterior. Si el contacto nunca vuelve, las salidas excepcionales de T8.3 son limitadas: vencer el permiso no lo amplía y declarar una pérdida exige aceptar el riesgo. Nunca se repiten efectos externos automáticamente.

Hoy los intentos nocturnos pueden quedar en `uncertain` (`src-tauri/src/persistence/workbenches/night.rs:475-506`) y las cadenas en pausa (`src-tauri/src/persistence/pipelines.rs:211-217`). C4 corrige otra ventana: la misión se guarda después de lanzar y el error se ignora (`src-tauri/src/aether/dispatch/tools.rs:1030-1034`).

### 14.3 Qué se salva

Un corte del enlace retrasa la vista; un reinicio acaba con procesos, no necesariamente con archivos. El final de una máquina de pago no demuestra el final del trabajo. Antes de ordenar un borrado automático se comprueban en otro lugar las salidas obligatorias, los commits del agente, el final del registro y el recibo, incluso si el usuario no pidió ningún archivo. Si el proveedor corta antes, se buscan primero esas pruebas. T14.2–T14.4 explican las pérdidas, los cobros pendientes y la recuperación sin el PC.

### 14.4 Reintentos por clase

Solo reintenta Aether; los reintentos de otras herramientas se desactivan porque ocultarían repeticiones y coste. Un reintento es un intento nuevo. `retry.max` cuenta los reintentos adicionales al primer intento, y todos comparten el tiempo y el dinero del mismo permiso.

| Causa | Regla |
|---|---|
| Red, máquina perdida o interrupción (`infrastructure`, `lost`, `preempted`) | Hasta `retry.max`, con espera creciente, si `effects` es `none` o `idempotent` |
| No hay capacidad | Esperar o probar la siguiente oferta autorizada; no consume reintentos |
| Memoria o disco insuficientes | No repetir en las mismas condiciones: liberar espacio o proponer otra máquina |
| Entorno roto (`environment`) | Una repetición en copia limpia, dentro del mismo intento, si la receta la pide en `recheck`; después, preguntar |
| El programa terminó con error (`code`) | No se crea otro intento. `recheck` puede repetir en copia limpia o en la revisión base para saber si el fallo es inestable o ya existía |
| El tiempo o el dinero restante no alcanza para otro intento | No reintentar; la ejecución queda en `waiting` y pregunta |
| Límite de tiempo o dinero agotado | Nunca |
| Sesión, cuota o permiso de una herramienta (`needs_user`) | Esperar; no consume reintentos |
| `effects: external` | Nunca sin preguntar: pudo enviar, publicar o borrar algo |

Los agentes y las órdenes libres usan `external` por defecto. Reabrir una conversación no repite el último turno: antes se muestran los cambios encontrados en la copia de trabajo.

### 14.5 Duplicados

El identificador y el intento se guardan antes de enviar, con `synchronous=FULL`. La máquina crea la carpeta de forma exclusiva: si recibe la misma petición, concilia el arranque según T14.1; si cambia el contenido, responde `conflict`. Para crear una máquina, primero se guarda una etiqueta única y, tras una respuesta perdida, se busca antes de repetir.

La promesa es limitada: **un solo intento vigente en el registro y un solo resultado aceptado**. Puede haber dos procesos durante un corte, como también advierte [Kubernetes para sus trabajos](https://kubernetes.io/docs/concepts/workloads/controllers/job/). Un resultado tardío se conserva y se muestra, pero no sustituye al vigente. El motor nocturno ya descarta lo que llega fuera de plazo o tras una pausa (`src-tauri/src/aether/workbench/night/engine.rs:252-276`).

### 14.6 Cancelar y pausar

Cancelar seguirá este orden:

1. Guardar `desired: stop` y enviar `cancel` a la máquina.
2. Crear el archivo `stop` y avisar al proceso con la señal de su sistema.
3. Esperar `stop_grace_s`.
4. Cerrar el grupo completo: el [grupo de control de systemd](https://www.freedesktop.org/software/systemd/man/latest/systemd.kill.html) en Linux o el objeto de trabajo de Windows, como ya hace Aether (`src-tauri/src/aether/child_process.rs:43-64`).
5. Comprobar que no queda ningún proceso, conservar las salidas parciales y escribir el recibo.
6. Si es alquilada, comprobar fuera de ella los resultados, detener o borrar según T14.3 y cerrar el gasto solo al confirmar que no quedan recursos facturables.

Hasta que consta el paso 5 se muestra «Cancelación pedida, sin confirmar».

| Nivel de pausa | Qué hace | Disponibilidad |
|---|---|---|
| 1. Plan | No inicia pasos nuevos; termina el actual | Siempre |
| 2. Congelar | Detiene el proceso y mantiene memoria y máquina; el coste continúa | Posterior |
| 3. Parar con punto de control | Guarda, termina como `suspended` y libera la máquina; después reanuda en otro intento | Solo si el programa lo admite |
| 4. Punto de control transparente | Guarda el proceso desde fuera | No previsto; [CRIU no admite procesos con dispositivos físicos abiertos](https://criu.org/What_cannot_be_checkpointed) |

### 14.7 Trabajos abandonados

- **Sin actividad.** Si la receta fija `idleSecs`, un proceso sin salida, CPU ni GPU durante ese tiempo se detiene y acaba en `timed_out`. Si no lo fija, a los 15 minutos se avisa con «Parece detenido» y no se detiene.
- **Terminado, pero cobrando.** El aviso indica el importe diario y cómo liberar lo que queda.
- **Alquilado y a la espera de una persona.** Al vencer `on_wait_user_s`, guarda, el intento acaba en `suspended`, se intenta liberar el cómputo y se conserva la pregunta; el disco puede seguir cobrándose.

### 14.8 Relojes

Hoy el plazo nocturno se compara con la hora del sistema (`src-tauri/src/aether/workbench/night/schedule.rs:36-39`), que puede saltar. El supervisor medirá los límites con el reloj de arranque [`CLOCK_BOOTTIME`](https://man7.org/linux/man-pages/man2/clock_gettime.2.html), que sigue contando durante una suspensión: un equipo suspendido también consume su permiso y su tiempo activo. En un agente, la espera entre encargos no consume tiempo activo, pero sí acerca la hora de fin.

Cada 30 segundos (propuesta) guardará en `state.json` el tiempo consumido, el reloj de arranque y la hora real. Tras un reinicio sumará el intervalo real si la hora está sincronizada; si no, marcará «reloj dudoso» (`doubtful` en el recibo) y pedirá una decisión, sin renovar el tiempo. La hora de corte del proveedor actúa en cualquier caso.

### 14.9 Puntos únicos de fallo

| Pieza | Si falla | Mitigación | Lo que queda sin cubrir |
|---|---|---|---|
| PC | No se aprueba ni se empieza nada fuera de los planes entregados | Copia de `runs.db`; acceso SSH alternativo | La gestión, hasta reponerlo |
| Máquina responsable del plan | Se detienen los pasos siguientes | Estado en disco; traslado confirmado por el usuario | No hay relevo automático |
| Un único servidor siempre encendido | Paran los agentes, horarios y planes que aloja | Copia de resultados fuera de él | Nada continúa hasta que vuelva |
| Cuenta de nube, GitHub o modelo | No se crea, valida o continúa | Otro destino autorizado de antemano | Bloqueo de la propia cuenta |
| Almacén de datos | No entran datos ni salen puntos de control | Reintento; copia local mientras quepa | Pérdida si solo existía esa copia |
| Contraseña de restic | La copia no puede abrirse | Guardarla en dos lugares | Sin contraseña no hay recuperación |

Con dos equipos y la red cortada, un relevo automático podría dejar a ambos al mando. Trasladar un plan exigirá confirmar que el responsable anterior está detenido.

### 14.10 Copiar y restaurar `runs.db`

Aplicar la retención de 7.6: copia diaria local, siete generaciones, y copia adicional fuera del PC solo cifrada con una clave que no esté allí. No se copian claves SSH ni sesiones. `VACUUM INTO` produce [una instantánea coherente](https://www.sqlite.org/lang_vacuum.html), pero puede interrumpirse: usar un nombre temporal, comprobar integridad y publicar mediante renombrado.

1. Abrir sin enviar órdenes. Excluir al PC antiguo, emitir otra identidad de registro y renovar las claves y autorizaciones en los destinos. Una copia antigua no prueba que una orden siga pendiente.
2. Leer recibos y planes de cada máquina; preguntar por recursos y reservas a cada proveedor. Mantener en duda lo que no tenga prueba y bloquear nuevo gasto que dependa de ello.
3. Revalidar permisos y topes con la persona. Antes de volver a mandar, conciliar la autoridad de cada ejecución y elevar su `epoch` por encima del observado. No desplazar a un responsable aún activo (T14.4).

Sin copia solo se reconstruye lo que los otros destinos conserven. No se infieren permisos, saldos ni aprobaciones del hecho de encontrar archivos.

[Volver al índice](#indice)
