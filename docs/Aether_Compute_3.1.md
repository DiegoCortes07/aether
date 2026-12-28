# Aether Compute 3.1 · Plataforma personal de cómputo distribuido

**Propuesta para decidir · 27 de diciembre de 2026 · Sin autorización de ejecución.** Si quieres aprovechar tus créditos de Google Cloud, empezaría por una compilación Linux en una máquina temporal de **Google Compute Engine**. No necesitas Hugging Face. Antes de gastar, hay que comprobar qué cubre el crédito y cuánto podría quedar a tu cargo. El plan no modifica Aether ni autoriza accesos, transferencias o alquileres.

> **Qué cambia en 3.1.** Google pasa a ser la primera nube de alquiler. Una máquina creada por ti permite probar la idea antes de construir el alquiler automático. Se añaden el control de créditos y una ruta de datos y entrenamiento sin Hugging Face. La [procedencia y los cambios](#anexo-c) distinguen esta propuesta de la revisión de 3.0, conservada en Git (`34640c03`). La 2.2 se conserva aparte.
>
> **Alcance de la evidencia.** Las rutas, líneas, medidas y consultas externas heredadas corresponden al estudio sobre `a75488a6`, no a una nueva ejecución. El cierre contrasta los cambios hasta `156275cf` con material local. Los enlaces y precios son referencias históricas: antes de gastar habría que confirmar tarifa, región, cuenta y condiciones. No se consultó internet ni se probaron proveedores en este cierre.

[Encargo para el agente](#encargo-agente) · [Índice](#indice) · [¿Me sirven los créditos?](#creditos) · [Piloto de dos horas](#piloto-google) · [Costes](#s13) · [Ejemplos](#s25) · [Fases](#s26) · [Preguntas](#s30) · [Cobertura](#anexo-a) · [Recuperación y revisión](#anexo-c)

## Resumen para decidir

**Conclusión.** La propuesta es viable sobre el papel si Aether se limita a dirigir: lanzar, limitar, vigilar, recoger y comparar trabajos que ejecutan herramientas ya existentes. El agente deja de ser el centro y pasa a ser una de las clases de trabajo, junto con compilar, probar, entrenar o procesar datos. Los objetivos originales se conservan: ver desde el PC los agentes de otra máquina, lanzarlos allí, darles tareas y apagar el PC.

**Tres decisiones distintas:**

| Si quieres… | Primera opción | Cuándo parar |
|---|---|---|
| Saber si el beneficio te sirve | Revisar el saldo aplicado y los cargos cubiertos, sin encender nada | Si exiges cero cargos y no hay bloqueo efectivo del proveedor, no alquilar |
| Liberar tu PC mientras compilas o usas agentes | Una VM Linux por horas, primero manual y luego gestionada si se justifica | Si no mejora el resultado o complica la recuperación y la factura, conservar el método actual |
| Obtener y probar el `.exe` de Windows | Mantener el recorrido independiente de GitHub Actions o un equipo Windows autorizado | Una prueba Linux no certifica el binario de Windows |

**¿Y con 300 USD de crédito?** Si se confirman para ese proyecto, probaría primero una sola VM por horas, no un servidor encendido todo el día. [Comparación con 40 y con 300 USD](#escenario-300), sin sumar las asignaciones.

**No hay que hacer las tres cosas.** Para decidir sobre Google basta empezar por el [piloto](#piloto-google); ni una cuenta de Hugging Face ni publicar la rama son requisitos de ese piloto.

**La arquitectura en cinco líneas.**

1. Cada trabajo es una **ejecución** aprobada, con código fijado, límites y uno o varios intentos.
2. **Google Compute Engine** aporta una máquina Linux temporal para trabajos que necesitan un sistema completo. **GitHub Actions** sigue siendo el primer ejecutor integrado para validar commits publicados en Windows y Linux, sin administrar un servidor.
3. En cada máquina Linux propia hay un programa pequeño, `aether-node`, que se usa por SSH. **No hace falta un proceso permanente de coordinación de Aether**: systemd sostiene el trabajo y el disco de esa máquina guarda su estado.
4. El PC lleva el registro: máquinas, topes, gasto e historial. Si se apaga, solo continúa lo que otro destino ya aceptó y puede resolver sin nuevas decisiones.
5. Si no activas Compute, la meta es cero procesos, preguntas o configuración adicionales. Habrá que medirlo.

**Qué obtendrías si se aprueba cada fase.**

| Fase | Al terminarla puedes | Unidades |
|---|---|---|
| 0. Pruebas sin construir | Saber si un crédito sirve para una compilación Linux corta; medir Actions y, por separado, los cinco CLI y la continuidad con el PC apagado | 0 |
| 1. Base local | Validar cualquier commit en GitHub e integrar y recuperar misiones con más seguridad | 4 |
| 2A. Compilar en GitHub Actions | Decir «compila esta rama fuera» y recibir el `.exe` con la evidencia de pruebas, o los errores | 4 |
| 2B. Compilar por SSH | Usar un servidor propio o una VM Linux que ya aprovisionaste, incluso con cambios sin publicar; aún administras tú el alquiler | 9 |
| 3. Ver y manejar agentes remotos | Abrir desde la lista del PC la terminal de un agente que vive en otra máquina | 4 |
| 4. Lanzar allí y apagar el PC | Dejar agentes, series y trabajos nocturnos en tus máquinas, con aviso al terminar | 5 |
| 5. Alquilar | Pedir una VM de Google con topes, crédito estimado, hora de fin y limpieza; añadir Hugging Face Jobs solo si conviene | 5 en el inventario, incluida la opción |
| 6. Datos y GPU | Entrenar con puntos de control, comparar y continuar en otra GPU | 7 |
| 7. Automatización | Que un guion o un agente encadene trabajos dentro de un límite; flujos declarativos solo si hacen falta | 5 |
| 8. Amplitud | Servicios, más nubes, Windows y macOS propios, conversación nativa… | Cada pieza, con su condición |

**Tamaño de referencia de 3.0.** Los rangos son una estimación por tamaño de unidad, no una medida. El primer resultado útil (fase 1 y tramo 2A) son 8 unidades y entre 3.500 y 12.300 líneas cambiadas. La **primera versión funcional** (fases 1 a 4) son 26 unidades y entre 15.800 y 50.700. Las fases 1 a 7 suman 43 unidades y entre 25.500 y 82.600. La base estudiada tenía unas 408.000 líneas de Rust. La revisión adelantó el primer resultado y, a la vez, aumentó el total: varias piezas estaban calculadas por debajo de su coste. Las 43 unidades conservan sus identificadores para comparar versiones. No son requisitos para probar Google. Falta estimar la ampliación de créditos y almacenamiento de 3.1, y descontar las opciones que no se construyan.

**Plazos.** No se dan fechas, porque lo que limita el ritmo es validar cada unidad en otra máquina y esa duración aún no se ha medido. Sí hay esperas conocidas: dos semanas en la prueba E3, dos semanas de uso al cerrar la fase 1, que pueden coincidir con ellas, y un mes de uso después de la fase 4.

**Lo que conviene saber antes de decidir.**

| Idea | Respuesta |
|---|---|
| «La máquina más potente» para compilar | No basta con potencia: el `.exe` se prueba en Windows, y una parte de la compilación de Aether avanza casi en serie. El beneficio que se busca es liberar memoria del PC y poder validar varias ramas sin hacerlas esperar en su cola |
| Control absoluto del gasto | Depende del proveedor. Un saldo sin recarga solo limita lo cubierto si la cuenta bloquea el sobregiro. En Google se propone limitar el tiempo de máquina, no se garantiza el importe de la factura |
| Mover un agente o un entrenamiento en marcha | Un proceso vivo no se traslada. Se cierra, se guarda y continúa otro intento. Sin punto de control, un entrenamiento empieza de cero |
| Ahorrar dinero usando máquinas de pago | Casi nunca: se ahorra tiempo y se libera el PC. Un servidor de nube siempre encendido cuesta cada mes aunque no trabaje (sección 22) |
| Diez máquinas como una sola | Son diez máquinas con una lista común. Para un entrenamiento, probar primero una GPU mayor: la red doméstica puede eliminar la ventaja de repartirlo |
| Agentes limitados por Aether | Los límites se cumplen a través de Aether. Un agente con terminal puede hacer todo lo que permita su cuenta del sistema; por eso los agentes y las compilaciones usan cuentas distintas |
| Privacidad en un mercado de GPU barata | No existe: el dueño del equipo puede leer lo que ejecutas |
| Un motor de flujos propio, adaptadores para cinco nubes, escalado y relevo automáticos | Complejidad sin uso actual. Cada uno tiene una condición que lo abre |

**Recomendación.** Primero contrasta el beneficio con Cloud Billing (P4). Si el gasto potencial te parece aceptable, decide si autorizas una sola VM de prueba, dos horas como máximo y sin sesiones de agentes. Compara el tiempo total, la memoria que libera en tu PC, el coste bruto, el descuento realmente aplicado y los recursos que quedan. Si basta el manejo manual, no construyas todavía el alquiler automático.

**Qué hace falta para decidir.** El piloto es una variante acotada de E2, no un permiso para E1, E3 ni E4. Para E0, independiente, confirma la visibilidad del repositorio (P15), una referencia ya publicada, el coste y los permisos de T23.1–T23.2. Si no hay rama apta, publicarla sería otra decisión. Las [ocho preguntas iniciales](#s30) cubren el resto de la fase 0. Si dos semanas de uso con las herramientas actuales resuelven el problema, detente ahí.

<a id="encargo-agente"></a>

## Encargo inicial para el agente de desarrollo

**Texto para enviar junto con este documento si se decide iniciar el desarrollo:**

> Lee primero el `AGENTS.md` de la rama asignada y comprueba el estado actual del repositorio. Usa Aether Compute 3.1 como diseño, no como descripción de funciones existentes. **El primer entregable es C1, no las 43 unidades.** Contrasta el flujo actual de validación con [26.4](#s26), [27.2](#s27) y [T23.10](#t23); reutiliza lo que ya haga el repositorio. Si C1 ya se cumple, muestra la evidencia y evita duplicarlo.
>
> El objetivo de C1 es poder pedir manualmente la validación de un commit exacto en Windows y Linux. Rechaza un SHA abreviado; comprueba que el origen validado sea el solicitado. Por sistema, distingue las pruebas del código de las del ejecutable, conserva resultados y artefactos disponibles e identifica los fallos previos solo si hay evidencia de referencia. No presentes una plataforma omitida como aprobada. Respeta el límite de 150 minutos y resuelve P16 antes de imponer una nueva versión de Rust al proyecto.
>
> Limita los cambios a C1 y su documentación. Trabaja en la rama asignada, sin publicar, integrar ni disparar flujos. No ejecutes pruebas ni compilaciones en el PC del usuario. Entrega archivos afectados, commit o cambios pendientes, comprobaciones efectivamente realizadas y pasos de validación externa. Si falta una decisión, identifica qué bloquea y qué se puede entregar sin asumirla.

**Por qué C1 si el objetivo es Google.** C1 permite comprobar cada cambio posterior del propio Aether. No sustituye el [piloto de Compute Engine](#piloto-google), que puede evaluarse sin construir C1. Son decisiones independientes: el agente puede trabajar en el primer entregable sin iniciar sesión en Google, crear máquinas, gastar créditos ni transferir código.

**Mapa para los siguientes encargos, no autorización para ejecutarlos:**

| Hito | Resultado que debe poder demostrarse | Qué no desbloquea por sí solo |
|---|---|---|
| Base y 2A | Recuperar el resultado de una validación del SHA correcto; E0 es la prueba separada de Actions | Publicación automática de ramas |
| 2B y fases 3–4 | Usar un Linux ya autorizado por SSH, recuperar resultados y dejar tareas aceptadas con el PC apagado | Propiedad o permiso de borrado sobre la VM |
| C27 y C28 | Con un proveedor simulado, rechazar una doble reserva y distinguir crédito aplicado, pendiente y vencido (T7.3, T13.6, T23.9) | Facturación real ni acceso a ninguna cuenta |
| C31 y C30 | Tras E4, crear una sola VM por solicitud, recuperar el resultado, apagar y conciliar los recursos; después comparar destinos | Alquilar sin permiso o sustituir Google por otra nube |
| C35, C32–C34 | Recuperar un entrenamiento real desde un punto verificado sin C29 | Más cuota, otro proveedor o gasto adicional |

Los importes de 40 y 300 USD son **escenarios**, no valores predeterminados que deban programarse. Ninguna credencial, proyecto de facturación o asignación personal debe quedar en el código, en ejemplos de prueba reales ni en el repositorio.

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

La versión 3.1 conserva casi todas las garantías de 2.2 y cambia su base: la unidad pasa del agente al trabajo, el estado se guarda en la máquina que ejecuta y ninguna necesita un servicio de Aether siempre encendido. Se retiran la sincronización continua de copias y la configuración extensa por proyecto. «§» remite al plan 2.2; el anexo B lo recorre entero.

### 3.1 Qué aportó 2.2 y se conserva

- Un solo campo nuevo al crear un agente, «Ejecutar en», y ninguna sustitución silenciosa (sección 15.3).
- Una aprobación ligada al destino, que se invalida si algo cambia (sección 6.9).
- La intención guardada antes de enviar y un «inicio incierto» que impide lanzar dos veces (secciones 8.6 y 14.5).
- Contratos distintos para ejecutar trabajos y para alojar agentes (sección 6.7).
- Correcciones con límite: una avería de infraestructura nunca provoca un cambio de código (sección 17.6).
- Los archivos pesados se quedan donde se generan (sección 10.5) y las credenciales nunca se copian (sección 12.6).
- «Ya puedes apagar este PC» solo aparece con condiciones comprobadas (sección 8.6).

### 3.2 Qué cambia y por qué

| Plan 2.2 | Plan 3.1 | Motivo |
|---|---|---|
| El agente es el centro | El trabajo es la base y el agente, una de sus clases | Compilar o entrenar necesitan los mismos límites, estados y reintentos |
| Un trabajador persistente de Aether en cada servidor (§4) | `aether-node`, el programa de cada máquina, se inicia por SSH o por systemd y termina al acabar | Hay menos que instalar y proteger |
| Una autoridad activa por proyecto (§3) | Registro, responsable del plan y ejecutor (sección 4.3) | Permite apagar el PC sin trasladar el proyecto |
| Copias sincronizadas en cada equipo (§3) | El commit exacto viaja con Git por SSH | No hay que decidir qué copia tiene razón |
| Tablas nuevas en la base existente (§3) | Archivo nuevo, `runs.db` | Se puede volver a la versión anterior |
| Traspaso en siete pasos (§6) | «Continuar allí»: se cierra el turno y otro intento parte de él | Un único escritor, sin protocolo propio |
| Continuidad en las últimas fases (P6 y P7) | Apagar el PC entra en la fase 4 | Es un objetivo original y no exige alquilar |
| Compute Engine, Actions y Colab a la vez (P4) | Probar Google manualmente desde E2. Actions abre 2A; Google es el primer alquiler gestionado en la fase 5 | Permite contrastar créditos sin construir la gestión de máquinas ni sustituir las pruebas de Windows |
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
│ Actions │  │ Linux     │   │  Google Compute Engine   │
│ Windows │  │ aether-   │   │  Hugging Face Jobs       │
│ y Linux │  │ node      │   │  RunPod                  │
└─────────┘  └─────┬─────┘   └────────────┬─────────────┘
                   │                      │
                   └──────────┬───────────┘
                              ▼
        ALMACÉN DE DATOS (Cloud Storage, Hugging Face, B2 o R2)
        los datos grandes no pasan por el PC
```

Los destinos tienen dos formas. Un **ejecutor** acepta un trabajo completo y devuelve un resultado: GitHub Actions y Hugging Face Jobs. Un **proveedor de máquinas** entrega un equipo que hay que preparar, vigilar y borrar: Google Compute Engine. Son dos contratos distintos porque exigen cosas distintas; mezclarlos obligaría a rehacerlos al añadir el tercero. Elegir Google primero no convierte una máquina en un ejecutor ni hace obligatorio implementar otro proveedor.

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

Las ejecuciones se guardarán en un archivo SQLite nuevo, `runs.db`. En el PC es un índice de lo que consta en las máquinas; en la máquina responsable de un plan entregado, el mismo esquema guarda ese plan. La base de 3.0 prevé 23 tablas; cada unidad añade solo las suyas y la primera añade siete. La extensión de créditos de C28 (T7.3) está pendiente de diseño físico y no entra en ese recuento. `radar_memory.db` no cambia. El SQL está en T7. Todo es propuesta.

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
| C27, interfaz común | `stores` | Almacenes declarados; cada adaptador habilita los que sabe usar |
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

**Qué significa «Google primero».** No cambia la máquina que elegiste ni obliga a sacar datos del PC. Solo ordena las propuestas del grupo de alquiler cuando no expresaste otra preferencia. Primero se exige compatibilidad, confianza, permiso para los datos, capacidad real, plazo y presupuesto. Si Google no pasa, se explica el motivo; no se contrata otra nube, otra región ni una GPU por sustitución silenciosa.

| Trabajo | Primera configuración que comparar | Qué justifica subir o cambiar |
|---|---|---|
| Agente interactivo | Linux pequeño, sin GPU, durante una sesión | Memoria medida, CLI compatible y autorización para alojar esa sesión |
| Compilar y probar en Linux | 4 vCPU, 16 GB, disco de 100 GiB | Comparar con 8 vCPU y 32 GB solo si mejora el coste por resultado o evita falta de memoria |
| Probar un binario de Windows | Ejecutor Windows autorizado | Una VM Linux más grande no resuelve el requisito |
| Entrenar | Una GPU que cumpla la memoria mínima | Solo tras confirmar cuota, capacidad, tarifa, cobertura y recuperación de un punto de control |

**Colocación completa, fase 5 (C30).** Tras los mismos filtros:

1. **Grupo.** El primero que conserve alguna máquina.
2. **Cribas.** En cada criterio siguen las que no se alejan del mejor valor más de un 15 %, o de 30 segundos si es más. Si el mejor coste es cero, solo siguen las de coste cero. Sin historial, la criba de tiempo se omite y se indica.
3. **Empates.** Gana el PC; después, la que tenga la copia preparada o los datos; después, una propia; entre nubes equivalentes, la preferida (Google si no se indicó otra); por último, el identificador menor.

Así, una ventaja menor de 30 segundos o del 15 % deja el trabajo en el PC. Ejemplo inventado, con tres máquinas en un mismo grupo: `nube-1` tardaría 28 min por 0,14 USD; `nube-2`, 40 min; `taller`, 31 min por 0 USD adicionales. El límite de tiempo, 28 × 1,15 = 32,2 min, excluye a `nube-2`; entre las otras dos, el coste decide por `taller`.

Pasar a un grupo de pago solo genera una propuesta, salvo que la política lo permita dentro de un tope (sección 13.8). La petición guarda las máquinas autorizadas; cualquier otra se niega a empezar. El coste usado para descartar ofertas es bruto; el posible descuento se muestra por separado.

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
| Entradas declaradas y almacén | Contrato común; Cloud Storage con Google o espacio privado del ejecutor opcional | C27 y C31 o C29, fase 5 |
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

C27 define `inputs`, sus versiones exactas y cómo declarar un almacén. C31 aporta la ruta de Google y C29, la de Hugging Face. Si el destino no admite una entrada, su forma de copia o su montaje, se rechaza antes del alquiler (T6.3). Una compilación por SSH sin entradas externas no necesita un almacén.

### 10.5 Por qué no baja nada grande sin pedirlo

1. Una salida `bring` que supere los 100 MB por ejecución, o su `maxMb`, pasa a `offer` con un aviso; la ejecución sigue siendo `ok`.
2. Lo ofrecido queda en la máquina, o en el almacén si es temporal, con tamaño, caducidad y coste.
3. Una descarga manual muestra antes bytes y duración estimada.
4. Se anota cada transferencia hecha por Aether: «A tu PC: 1,2 MB de resultados; 0 de datos».

El piloto de Actions ya rechaza archivos fuera de la lista aprobada (`src-tauri/src/aether/cloud/evidence.rs:89-111`).

### 10.6 Datos grandes

| Situación | Herramienta | Motivo |
|---|---|---|
| Ya están en Google Cloud Storage o van a quedarse allí | `gcs` | Copia de una versión concreta; comprobar huella, permisos, ubicación y coste de salida antes de moverla |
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

- **En Google:** para compilar basta recoger directamente por SSH. Para datos que deban sobrevivir a la VM, comparar un almacén privado de Cloud Storage en una ubicación compatible con el trabajo con la copia local. Facturar almacenamiento, operaciones y tráfico por separado; nunca dar por incluida la retención.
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
| `container` | Nubes que solo aceptan imágenes, o Linux con dependencias difíciles. Imagen fijada por su huella | No prueba un `.exe` ni aísla código ajeno (sección 12.4) | Fase 5, contrato C27; solo en adaptadores que lo anuncien, como C29 |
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

El PC comprueba los mecanismos 2, 3 y 5 antes de enviar, y la máquina los repite con las reglas que recibió en el alta o desde «Permisos» (sección 6.9). Eso detecta errores y limita al responsable de un plan; no protege de quien tenga la clave. El enlace al nodo propio viaja por SSH, sin abrir un puerto de Aether. Los servicios externos usan sus propias interfaces y canales autenticados; no heredan las garantías de SSH.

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

**Límite de esa protección.** La denegación controla lo que Aether entrega o deja consultar por sus interfaces. No impide que una terminal lea archivos accesibles a su cuenta. Si esa cuenta ya puede leer datos restringidos no autorizados para su modelo, no es un destino apto: antes hay que separarlos mediante cuentas y permisos del sistema o aislar la ejecución. Separar claves SSH sin separar los archivos no resuelve el problema.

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

Aether limitará lo que autoriza. El corte de tiempo lo debe imponer el proveedor. Un saldo prepagado solo limita los conceptos que cubre si no hay recarga ni crédito; el importe de la factura no está garantizado. Por eso no habrá alquiler automático sin ese corte. El permiso llega en la fase 2 y el resto, en la fase 5 con C28, la unidad de dinero. Hasta entonces, un repositorio privado solo usará GitHub Actions sin método de pago o con un presupuesto de GitHub que detenga el uso. Todo es propuesta, salvo lo que cita código. Los precios heredados, sin impuestos, están en T13. Para usar un crédito de Google, empieza por [13.11](#creditos).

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

- **Ejemplo de topes brutos, no valores autorizados:** 10 USD por plan, 12 por día y 60 por mes, con las máquinas fijas incluidas (pregunta P5). Sin un tope global en la moneda del proveedor no se alquila.
- **Reserva abierta:** cuenta entera en todos los periodos hasta que consta que ya no existen la máquina, su disco ni su dirección. Después cuenta lo mayor entre lo estimado y lo facturado antes de descuentos.
- **Plan entregado:** reserva completo su importe. Las series y pruebas cortas comparten el tope de su plan.
- **Tope superado:** se bloquea el gasto nuevo; nunca se borran datos.

### 13.5 Hasta tres apagados, según el destino, y un barrido

| Mecanismo | Dónde existe | Cuándo no basta |
|---|---|---|
| Supervisor del intento | Donde corre `aether-node` | Muere el supervisor |
| Temporizador del sistema, instalado como administrador | Google | Sistema bloqueado |
| Corte del proveedor | Destinos con `hard_stop: provider` | El disco puede seguir cobrándose |
| Barrido por etiqueta, al abrir Aether y cada hora mientras quede algo alquilado | El PC | El PC sigue apagado |

El barrido del PC busca recursos de la cuenta. No es el temporizador del responsable: este último solo concilia los planes que aceptó y puede funcionar mientras el PC esté apagado (T14.4).

En un equipo propio se detiene el trabajo, no el equipo. El barrido borra solo lo que creó Aether y con los resultados comprobados; por lo desconocido pregunta. `/gasto` ofrecerá «Detener todo lo alquilado», con la lista de lo que se perdería, y `/equipos`, «apagar y borrar».

### 13.6 Qué garantiza cada proveedor

| Destino | Corte de tiempo | Tope en dinero del proveedor | Al terminar |
|---|---|---|---|
| GitHub Actions | Sí, 6 h por trabajo como máximo | Presupuesto que detiene el uso | Nada que borrar |
| Hugging Face Jobs | Sí, con un solo intento y espera limitada | Saldo prepagado, sin recarga automática | El disco se descarta |
| Google Compute Engine | Sí, con hasta 30 s de retraso | Ninguno | Detener y pagar el disco hasta comprobar las salidas y autorizar el borrado |
| RunPod | Sí, normalmente en unos 90 s | Saldo prepagado, sin recarga automática | Al salir puede desaparecer; tras un corte, conciliar antes de borrar |
| Hetzner | No | Ninguno | Cobra hasta borrarlo: solo servidor fijo |

Las fuentes y los ajustes están en T13.2. Si se exige prepago, el saldo debe cubrir la reserva. Un crédito promocional de Cloud no demuestra que exista ese bloqueo. Sin corte del proveedor no hay alquiler automático ni se muestra un máximo garantizado; esta regla no es configurable.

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

El coste mensual de cada máquina fija se pide en el alta y aparece en `/gasto`. Solo se muestran «0 USD adicionales» si ejecutar el trabajo no cambia lo que se paga. Una VM de Google por horas sigue teniendo coste aunque la administre el usuario. Mantener encendido todo el mes el servidor de 16 GB del ejemplo excedería el tope mensual ilustrativo de 60 USD incluso si hubiese créditos.

A las 72 horas se revisa el disco retenido. Si falta recoger resultados, Aether avisa y no lo borra; la fecha no garantiza el fin del cobro. Un precio ausente o con más de 7 días impide alquilar (propuesta). Cada moneda tiene su tope, sin conversiones.

### 13.8 Confirmaciones y política de autonomía

| Nivel | Ejemplos |
|---|---|
| 0. Se hace y se anota | Consultar, estimar, cancelar lo propio, lanzar una receta aprobada en una cuenta autorizada |
| 1. Se hace y se avisa | Otro intento dentro del mismo permiso |
| 2. Tarjeta Sí/No | Alquilar, enviar un proyecto a un destino nuevo, añadir o quitar una máquina |
| 3. Tarjeta «Autorizar» | Perder resultados, subir un tope, ampliar la política, crear un recurso permanente |

Las dos tarjetas existen hoy (`src-tauri/src/tui/chat/selector.rs:45`, `:51`). La de alquiler mostrará oferta, precio con su fecha, ventana, coste estimado, importe reservado, hora de fin, lo que seguirá cobrándose y qué datos salen del PC. Con un agente llevará dos líneas: «Máquinas», con su máximo, y «Modelos», con el tope que declares de esa cuenta o «sin tope conocido». Sin declararlo, un agente autónomo con clave de API no empieza en una máquina alquilada. En Google también se muestran el crédito estimado, su fecha de consulta, los conceptos excluidos y el importe que se arriesga si el descuento no llega. Aceptar la tarjeta nunca aplica un beneficio pendiente.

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

<a id="creditos"></a>

### 13.11 ¿Me sirven los créditos de Google AI Ultra?

**Para probarlo, sí; para prometer una factura de cero, no.** El beneficio que interesa es el que aparece en Google Developer Program como «créditos mensuales de IA generativa y Cloud». Su descripción incluye «any Google Cloud product». Eso justifica evaluar Compute Engine antes de contratar otro servicio. No prueba que una máquina concreta, su disco, una GPU o todo el tráfico estén cubiertos. Tampoco significa que una suscripción pague por sí sola cualquier consumo de modelos, GitHub, Hugging Face o RunPod.

**Lo que cambia la decisión en este caso:**

| Lo que se ve | Qué cuenta para el plan |
|---|---|
| Una asignación ya aplicada, con «$» y un vencimiento | Solo su saldo restante confirmado en la moneda de facturación, para el proyecto y conceptos elegibles |
| Otra asignación con «$», pendiente de aplicar y con otro vencimiento | Cero disponible hasta que el titular la aplique y figure en la cuenta correcta |
| Un crédito adicional anunciado por 300 USD | Verificar origen, saldo remanente, restricciones y vencimiento propios. Comprobar que no sea otra vista de una concesión ya registrada |
| La palabra «mensuales» y dos fechas de caducidad | Registrar cada concesión por separado. No multiplicar el saldo por doce, extrapolar una renovación, sumar pesos y dólares ni suponer que se acumulan |

El beneficio mensual no debe confundirse con la prueba gratuita de Google Cloud. Si los 300 USD provienen de esa prueba, se aplican sus propias condiciones: confirmar fecha real de fin, restricciones de GPU y qué sucede al agotarse o pasar a pago. No proponer un cambio de modalidad para desbloquear recursos automáticamente. No se presupone que los beneficios se puedan combinar ni quién decide cuál se descuenta primero. **La cuenta del proveedor es la fuente del descuento efectivo.** Aether no almacena los datos privados de esa cuenta en el repositorio.

**Antes de lanzar, elige qué riesgo aceptas:**

| Preferencia | Conducta de Aether |
|---|---|
| «No acepto ningún cargo a mi medio de pago» | No iniciar si el proveedor no demuestra un bloqueo de todos los cargos posibles, incluidos los que siguen tras apagar. En esta propuesta no se ha demostrado para Google |
| «Solo si se estima cubierto» | Exigir saldo reciente y aplicable para toda la reserva, incluido margen y retención. Mostrar que aun así existe riesgo y exigir aceptación del importe bruto. Si falta información, bloquear |
| «Prefiero usar créditos, pero acepto pagar hasta mi tope» | Mostrar la parte cubierta estimada y pedir autorización sobre el bruto. Lo incierto se trata como no cubierto, nunca como gratuito |

Los topes por plan, día y mes se comprueban **antes del descuento**. Un aviso de presupuesto no detiene la factura. Una VM apagada puede conservar disco, instantáneas o una IP de pago; los datos retenidos para recuperar un resultado no se borran por agotar el saldo.

**Ejemplo de uso, no saldo observado.** Imagina una sola asignación confirmada de 40 USD. Puedes apartar 5 USD por prudencia y distribuir los otros 35 entre compilaciones (20), agentes (10) y una prueba de GPU (5), sin reservar ninguna máquina. Es un reparto de prioridades, no permisos. Si la GPU no tiene cuota o no conviene, se deja sin usar. El momento de ampliar una partida es antes de autorizar el siguiente trabajo.

Otra posibilidad con los mismos 40 USD, **en lugar de ese reparto**, sería usar 4 vCPU y 16 GB durante 4 h al día, 30 días. Con los precios de T23.1, si se libera la IPv4 al finalizar cada sesión pero se conserva el disco todo el mes:

| Concepto | Cálculo ilustrativo en USD |
|---|---:|
| CPU y dirección, 120 horas | 120 × (0,134 + 0,005) = 16,68 |
| Disco de 100 GiB, mes entero | 100 × 0,10 = 10,00 |
| Coste bruto estimado | **26,68** |
| Previsión con margen del 10 %, redondeada hacia arriba | **29,35** |
| Holgura sobre los 35 planificables | **5,65** |

No incluye salida de datos, impuestos ni servicios adicionales. No se descuentan dos veces el disco ni los 5 apartados. No es un plan de 30 días preaprobado: cada sesión necesita su ventana, sus topes y un saldo vigente. Si solo se cubre la CPU, el cálculo del posible pago cambia aunque el coste bruto sea idéntico.

<a id="escenario-300"></a>

#### Si se confirman 300 USD para Compute Engine

Esta comparación usa **solo** esa asignación, suponiendo que los 300 USD siguen disponibles y que cubren CPU, dirección y disco. No cuenta con las asignaciones anteriores. Los 90 días sirven para comparar dos patrones de uso, **no** son una fecha de vencimiento atribuida al crédito.

| Uso de la misma VM de 4 vCPU y 16 GB | Bruto ilustrativo | Lectura práctica |
|---|---:|---|
| Una prueba de dos horas y borrado inmediato | 0,31 USD | Comprobar primero qué cargos cubre realmente. Reservar también la posible retención (T23.1) |
| Dos semanas, 24 h al día | 51,31 USD | Solo si E1 y E3 necesitan continuidad real; no es el coste de probar una compilación |
| 4 h al día durante 90 días, conservando el disco | 80,04 USD | 360 h × 0,139 + tres mensualidades de disco de 10. Con margen: 88,05 USD |
| 24 h al día durante 90 días, disco prorrateado | 329,83 USD | 2.160 h × (0,139 + 10/730). Supera los 300 incluso antes del margen |

Son **alternativas**, no partidas que se suman. La proyección de 4 h diarias redondea el disco a tres meses completos por prudencia; al cotizar se usa el tiempo facturable real. Ninguna cifra incluye tráfico adicional, impuestos, almacenamiento externo ni uso de modelos. Si caduca antes, se acorta la proyección. Si el titular usa el mismo saldo para otros proyectos, se descuenta ese consumo antes de proponer otro trabajo.

**Recomendación:** piloto → comprobar factura y limpieza → sesiones bajo demanda → medir si merece la pena mantener un entorno. Si el crédito desapareciera mañana, ¿seguiría compensando esa rutina a precio bruto? Si no, suspender nuevas reservas al perder cobertura y revisar los recursos que siguen cobrando. No convertir el saldo inicial en un gasto mensual permanente.

**Al acercarse el vencimiento**, proponer un aviso a siete días y otro a un día con saldo, fecha y trabajos útiles ya solicitados que quepan. Sin trabajo pendiente, solo informar. No inventar una tarea, iniciar una VM, renovar, reintentar ni cambiar de proveedor para «aprovechar» el saldo. La regla técnica y los ejemplos de conciliación están en T13.6.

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

Al abrir Aether o recuperar el enlace, el PC consulta los intentos sin final, pregunta por los desconocidos y compara los alquileres con el proveedor. Para un plan entregado **consulta al responsable, no lo sustituye**. Si la máquina responsable está disponible y su gestor de servicios de usuario sigue activo aun sin sesión abierta, un temporizador de usuario llama a `aether-node tick` al arrancar y cada dos minutos mientras haya planes abiertos; también se concilia al terminar una unidad. No hace falta que el PC vuelva para despertar el plan.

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

---

<a id="s15"></a>

## 15. Integración con las interfaces actuales de Aether

Con un solo PC, Aether se verá igual que hoy. Las novedades son cinco órdenes, una línea en la pantalla de inicio de agentes y cuatro vistas (trabajos, equipos, ausencia y gasto), y casi todas aparecen solo al añadir otra máquina. El chat seguirá siendo el centro y ocupará todo el ancho. Todo es propuesta, salvo lo que cita código. Las cifras de los dibujos son inventadas; los códigos C son unidades de trabajo (sección 26) y los P, preguntas (sección 30).

### 15.1 Qué cambia según lo que tengas

| Situación | Qué se ve |
|---|---|
| Un solo PC | Nada nuevo en pantalla. `/compilar`, que ya puede usar GitHub Actions, y `/equipos` existen, pero ningún aviso invita a usarlas |
| Una máquina dada de alta | «Ejecutar en» al iniciar un agente, `@máquina` junto a los agentes que no están en este PC, y `/llevar` y `/ausencia` entre las sugerencias |
| Algo alquilado encendido | Una línea bajo las cuotas con el precio por hora y la hora de fin |

La disposición no cambia: el chat primero, después el detalle y al final la lista de agentes (`src-tauri/src/tui/layout.rs:1-6`). No se añade ninguna tecla global ni ningún panel fijo.

### 15.2 Órdenes

Ninguna de estas cinco existe entre las 84 actuales (`src-tauri/src/tui/commands.rs:67`).

| Orden | Qué hará | Fase | Convivencia con lo actual |
|---|---|---|---|
| `/compilar [receta] [aquí\|en <máquina>]` | Sin argumentos, abre la lista de trabajos con la compilación del proyecto lista para pedir. Con receta, propone destino y dice por qué | 2 | Irá detrás de `/computer`, para que `/comp` siga completando `/compact` (`src-tauri/src/tui/commands.rs:114`) |
| `/equipos [nombre]` | Máquinas: ver, añadir y quitar | 2 | Sin choque |
| `/llevar <agente> [a <máquina>\|aquí]` | «Continuar allí» y la vuelta | 4 | Sin choque |
| `/ausencia` | Dice qué seguirá y qué se detendrá si apagas este PC, y ofrece llevar los agentes locales. Nunca apaga nada | 4 | Irá detrás de `/autonomy` |
| `/gasto` | Dinero de máquinas y modelos; detener todo lo alquilado | 5 | «gasto» sugiere hoy `/cost` (`src-tauri/src/tui/commands.rs:195`) y una prueba lo fija (`src-tauri/src/tui/commands/tests.rs:79`): cambian ambos |

Todo se podrá pedir también en lenguaje natural, con o sin acentos. En el repositorio de Aether, el PC no compila ni prueba salvo petición expresa (`AGENTS.md:9-11`); `/compilar aquí` equivaldrá a frases que ya la expresan, como «compila en este PC» (`src-tauri/src/aether/cloud_policy.rs:43-70`).

**Quién controla qué.** Cada orden nombrará a las demás:

| Orden o archivo | Controla |
|---|---|
| `/cost` | Consumo de modelos: tokens y gasto estimado (`src-tauri/src/tui/commands.rs:123`) |
| `/budget` | Topes de ese consumo: globales, por proyecto y por misión (`src-tauri/src/tui/commands.rs:133`) |
| `/gasto` | Gasto y topes de máquinas. Enseña además el consumo de modelos |
| `/autonomy` | Qué puede hacer Aether en este PC sin preguntar (`src-tauri/src/tui/commands.rs:132`) |
| `compute.json` | La política de Compute: máquina por defecto, qué empieza sin tarjeta y topes de máquinas (T6.9). Se cambia desde el chat |

`/autonomy stop` será el freno común. Hoy apaga la autonomía al instante, sin confirmación (`src-tauri/src/persistence/autonomy.rs:317-320`). Además impedirá que empiece ningún trabajo o alquiler sin una tarjeta nueva. Lo que ya está en marcha o entregado a otra máquina sigue: la respuesta lo enumera y ofrece detenerlo.

### 15.3 Tarjetas

**Compilar.** Usa los botones actuales del chat (`src-tauri/src/tui/chat/selector.rs:45`):

```
 ▌ Compilar notas · a1b2c3d y 2 archivos sin confirmar
 ▌ En taller ~11 min, 0 USD · aquí ~19 min y ocupa 7 GB de memoria
 ▌ Vuelve: notas (Linux, 14 MB). No se instala ni se abre
 ▌ Límites: 90 min · sin gasto · 1 reintento si falla la máquina
   1  Sí     2  No     3  Otra respuesta
```

- La primera vez que un proyecto va a una máquina, la tarjeta avisa de que viaja todo su historial de Git.
- Al alquilar añade importe máximo, hora de fin y lo que se seguirá cobrando después.
- Si trabaja un agente, el dinero ocupa dos líneas, «Máquinas» y «Modelos», porque Aether no puede limitar lo que gasta una clave de API. Un agente autónomo con clave no va a una máquina alquilada hasta que declares el tope de esa cuenta (sección 13.8).
- Borrar resultados sin recoger, subir un tope o ampliar la política exigen la tarjeta fuerte «Autorizar», que ya existe (`src-tauri/src/tui/chat/selector.rs:51`).

**Iniciar un agente.** La pantalla de inicio es hoy la única confirmación (`docs/launch-picker.md:3`), y Enter solo autoriza lo que se ha podido dibujar (`src-tauri/src/tui/provider.rs:819-825`):

```
 Para qué: corregir el cierre de sesión en Linux
 Ejecutar en: taller-agentes · Linux · libre · proyecto autorizado                 e cambia
 Dónde: rama y carpeta propias desde a1b2c3d de main
 Además: viajan 2 archivos sin confirmar y las instrucciones aprobadas

 ⬡ codex  ›  gpt-5.3  ›  alto
 Enter lanza · Esc cancela
```

«Ejecutar en» tendrá una línea propia que nunca se recorte (C22): al final de «Dónde:», el límite de dos líneas por dato (`src-tauri/src/tui/provider.rs:232`) podría ocultar la máquina sin bloquear Enter. Sin otras máquinas no se dibuja. La letra `e` está libre (`src-tauri/src/tui/keys.rs:1751-1773`).

### 15.4 Agentes de varias máquinas

Los agentes seguirán agrupados por proyecto, no por máquina:

```
 notas                      2 activos · 1 en reposo · 1 sin contacto
 ❯ ● ✻ claude                     opus-5-5      trabajando    2m
   ◆ ⬡ codex @taller-agentes      gpt-5.3   espera permiso    5m
   ○ ❀ gentle-shell                              en reposo   18m
   ◌ ✻ claude @portatil           opus-5-5    sin contacto   12m
```

- Al estrecharse la lista, el modelo cede antes que el nombre, como ya ocurre (`src-tauri/src/tui/roster.rs:421-438`), y la máquina cuenta como parte del nombre.
- «sin contacto» no equivale a «terminada»: se calcula con la hora de la última comprobación (sección 8.6).
- Hoy el grupo sale de la ruta del proyecto (`src-tauri/src/tui/tree.rs:22-24`). La fila remota deberá traer la identidad del proyecto, porque su ruta será otra.
- Enter abrirá la terminal remota a pantalla completa, igual que una local (fase 3).

### 15.5 Las cuatro vistas

**Trabajos** (`/compilar`, C8). En curso arriba y los últimos 50 debajo, de cualquier máquina:

```
 Trabajos                                            1 en marcha · 1 en cola · f solo fallidos

 ❯ + compilar notas     a1b2c3d y 2 archivos sin confirmar                     Enter prepara
   ● compilar notas     alquilada-1      paso 2 de 3, visto ahora    14 min   ~0,02 USD
   ○ pruebas-web        taller           espera memoria               3 min   —
   ✓ verificar aether   GitHub Actions   correcto                    71 min   0 USD
   ✕ compilar notas     taller           falló: 2 pruebas nuevas      9 min   0 USD
```

Una serie ocupa una fila que se despliega. Los horarios van al final, con pausa y borrado. Enter abre una ejecución: motivo de la elección, avance, tiempo frente al habitual, coste y máximo, uso de la máquina, final del registro y parada.

**Equipos** (`/equipos`, C12):

```
 Equipos                                    3 encendidos · 1 sin contacto · ahora ~0,10 USD/h

   equipo        estado                     haciendo           CPU   memoria    GPU   disco libre
 ● este-pc       encendido                  2 agentes          41 %  11/16 GB   —     212 GB
 ● taller        encendido                  pruebas de notas   88 %  52/64 GB   —     1,1 TB
 ◌ portatil      sin contacto desde 16:05   no se sabe         —     —/8 GB     —     —
 ● alquilada-1   encendido hasta 19:30      compilar notas     63 %   9/32 GB   —     140 GB

 ~ estimado   — sin dato     Enter detalle · n añadir · a apagar y borrar · x quitar · Esc volver
```

**Ausencia** (`/ausencia`, C24):

```
 Si apagas este PC
 Sigue                    compilar notas · alquilada-1, hasta las 19:30
 Puede pararse a esperar  codex @taller-agentes · si necesita un permiso no previsto
 No empezará              pruebas-web · está en la cola de este PC
 Se detendrá              claude · revisar textos, codex · búsqueda por etiqueta

 Máquinas  máximo 0,50 USD          Modelos  tope de Anthropic, 20 USD, declarado por ti
 Llevar a taller-agentes:   1 los dos    2 elegir    3 dejar que se detengan
```

Solo dirá «Ya puedes apagar este PC» cuando cada máquina haya confirmado que guardó su plan. Hasta entonces dirá «No apagues este PC: el plan no está entregado». Un trabajo suelto que una máquina ya aceptó sigue sin el PC desde la fase 2.

**Gasto** (`/gasto`, C28). Muestra máquinas (ahora, hoy, mes, topes y coste mensual de las fijas), modelos en línea aparte y lo que quizá siga cobrando. **Detener todo lo alquilado** pide parar cada trabajo, guarda sus resultados y borra las máquinas. Si algo se perdería, lo enumera y exige «Autorizar». Lo que el proveedor no confirme queda como «Liberación pendiente», con su precio por hora.

**En Google, la primera pantalla responde «¿qué me puede costar?».** Por asignación muestra moneda, estado, saldo comunicado y a qué hora, compromisos aún no reflejados, disponible estimado y caducidad. Por trabajo separa bruto estimado, reserva, descuento previsto, importe que podría pagar el usuario y, cuando consten, bruto facturado, crédito aplicado y cargo neto. «Sin confirmar» es distinto de cero. `/equipos` identifica quién creó la VM, quién puede borrarla, hora del corte y recursos que siguen cobrando. El chat y la interfaz de terminal usan los mismos datos que `/gasto`, no una estimación del modelo.

### 15.6 Las siete herramientas del chat

El modelo rellena campos; el código valida, calcula y escribe la tarjeta. Un esquema describe una llamada y nunca la autoriza, como hoy (`src-tauri/src/aether/native_schemas.rs:5`). Si falta un dato, el chat pregunta una sola cosa. Cada herramienta crece con su fase y C40 completa lo que falte.

| Herramienta | Qué hace, y desde qué fase |
|---|---|
| `run_plan` | Prepara una tarea (2), un agente o una serie (4), un alquiler (5), un entrenamiento (6) o un guion (7) |
| `run_change` | Cancela y repite (2); suspende y fija qué hacer al terminar (4); reanuda desde un punto (6) |
| `run_query` | Estado, registro y recibo (2); informe de ausencia (4); métricas y comparación (6) |
| `machine_query` | Ficha y diagnóstico (2); agentes (3); alquiladas (5); GPU (6) |
| `machine_change` | Añade, da permisos y quita (2); prepara los CLI (3); apaga y borra (5) |
| `spend_query` | «¿Aquí o fuera?» (2); gasto, ofertas y ahorro (5) |
| `policy_change` | Máquina por defecto (2); qué empieza sin tarjeta (4); topes y alquiler (5) |

**Se confirma** gastar, sacar datos del PC, añadir o borrar una máquina, perder trabajo y cambiar una regla. **No se confirma** consultar, estimar ni cancelar algo propio (sección 13.8). El código, y no el modelo, seguirá interpretando la respuesta (`src-tauri/src/aether/protocol.rs:1126-1135`), y por voz solo se podrá decir «no» (`src-tauri/src/tui/chat/panel.rs:242-246`). Si la conversación leyó texto remoto, toda acción pide tarjeta mientras ese texto siga en el historial que recibe el modelo (sección 12.8).

### 15.7 Tus doce frases

| N.º | Frase (resumida) | Qué hace Aether | Qué no cumple al pie de la letra | Fase |
|---|---|---|---|---|
| 1 | Compila Aether en la más potente, prueba y trae el `.exe` | Propone destino, tiempo y coste; trae el `.exe` con su recibo | Elige la más rápida que sirva para Windows. Si el repositorio es privado, unos 0,76 USD por vez (sección 17.9) y memoria sin confirmar; E0 lo comprueba | 2 |
| 2 | Prueba lo de todos los agentes terminados, sin mi PC | Lista las entregas y sus commits; una serie las prueba | «Terminado» es una entrega sin cambios pendientes | 4; una a una, 2 |
| 3 | Entrena de noche, 24 GB, puntos cada 15 min, 10 USD | Muestra oferta y horas que caben en el tope | Solo hay puntos si el programa los guarda; quizá no termine | 6 |
| 4 | La opción más económica | Compara el coste total de cada oferta | Solo proveedores conectados; sin prueba corta no hay total | 5; con GPU, 6 |
| 5 | 20 experimentos en paralelo y compara | Serie de 20 y tabla de resultados | 20 a la vez solo si hay plazas y dinero | 6 |
| 6 | Procesa 100 GB fuera y devuelve el informe | Pide permiso para esos datos y trae el informe | Vuelven también registro y recibo; el borrado se pide, no se demuestra | 5 o 6, según el almacén |
| 7 | Primero mis equipos; alquila si no caben | Guarda la regla, con espera de 30 min (P7) | Cada alquiler se propone, no se hace solo | 2; alquiler, 5 |
| 8 | Máquinas, qué hacen y cuánto gasto | Abre equipos y gasto | Sin respuesta es «sin contacto», no «apagada». Gasto estimado | 2 y 3; dinero, 5 |
| 9 | Al terminar guarda, apaga y avisa | Fija los tres pasos | Sin copia comprobada, Aether no pide borrar; el proveedor aún puede cortar | 6 |
| 10 | Reanuda en otra GPU | Propone el último punto válido y el tope restante | Continúa desde un archivo; no traslada el proceso | 6 |
| 11 | ¿Aquí o en la nube? | Tiempo y coste de cada destino | Sin historial responde «no tengo mediciones» | 2; precios, 5 |
| 12 | ¿Cuánto ahorré este mes? | Horas, y con cuántos trabajos se pudo comparar | Nadie midió lo que no se ejecutó aquí; suele ahorrar tiempo, no dinero | 5 |

### 15.8 Tres niveles de detalle

1. **Tarjeta:** qué, dónde, cuánto y qué vuelve. No nombra SSH, Docker ni puertos.
2. **Detalle:** receta, órdenes exactas, límites, motivo de la elección y conexión.
3. **Edición:** el archivo de la receta. Guardar un cambio invalida la aprobación.

Un error sigue el mismo orden: qué pasó, qué se conserva y qué se puede hacer; el mensaje técnico, en el segundo nivel. La excepción es el alta de una máquina.

### 15.9 Añadir una máquina

Es el único momento en que se pega una orden (C11). Antes, el equipo debe tener Linux x64 con systemd y un servidor SSH al que puedas entrar desde este PC.

1. En `/equipos`, `n`. Se escribe la dirección y se elige un uso: compilar, alojar agentes o continuar planes.
2. Aether entra con tu propia sesión SSH, copia el programa del nodo y comprueba su huella.
3. Muestra una sola orden para pegar allí con permisos de administrador, y qué cambia: crea una cuenta sin privilegios, permite que sus trabajos sigan al cerrar la sesión e instala una clave que solo admite las órdenes del nodo.
4. Comparas la huella del servidor con la que se ve en su propia pantalla o en la consola del proveedor. Si no coinciden, no se envía nada.
5. Aether deja de usar tu sesión, entra con la clave nueva y enseña el resultado:

```
 taller · compilar
 ✓ huella confirmada     ✓ clave restringida     ✓ un trabajo sobrevive al cerrar la sesión
 ✓ 64 GB · 1,1 TB libres · Rust 1.93 · Node 24     falta clang
 ! se suspende a los 30 minutos                                             s impedirlo
 Enter autorizar un proyecto · Esc terminar, sin ningún proyecto autorizado
```

| Fallo frecuente | Remedio que se muestra |
|---|---|
| No responde | Comprobar que está encendido, su dirección y que tiene instalado el servidor SSH |
| Rechaza la clave nueva | El servidor limita qué cuentas entran: añadir la nueva a esa lista |
| El trabajo muere al cerrar la sesión | Falta systemd o el permiso para seguir sin sesión: repetir la orden como administrador |

Cada uso es una cuenta distinta (`taller`, `taller-agentes`, `taller-planes`) y repite el paso 3, para que lo que se compila no alcance las sesiones ni las claves (sección 12.4).

### 15.10 Avisos y qué queda fuera

La política de avisos del sistema existe, pero ninguna pantalla la usa (`src-tauri/src/notify.rs:233-235`). La fase 3 avisará dentro de Aether y la fase 4 añadirá un canal externo (P14) con frases fijas, sin enlaces ni petición de respuesta: solo invita a abrir Aether.

Avisarán seis hechos: una pregunta pendiente, el final de lo encargado, un tope alcanzado, una sesión caducada, una máquina sin contacto con trabajo dentro y una que quizá siga cobrando. Los de una serie se agrupan. El resumen «Mientras no estabas» incluirá las demás máquinas; hoy solo existe en la interfaz «Riel · Órbita» (`src-tauri/src/tui/away.rs:1-3`).

Sin tu PC se puede contestar con `ssh -t` a la máquina desde otro equipo. El teléfono espera a la fase 8 (sección 29.1).

[Volver al índice](#indice)

---

<a id="s16"></a>

## 16. Compatibilidad con los cinco tipos de agentes

Los cinco CLI pueden abrirse en una terminal remota con la misma pieza que hoy los abre en el PC, y cuatro tienen además un modo autónomo en el motor nocturno; falta OpenCode. Ninguno está probado en un servidor. La mayor incógnita es la sesión de cada cuenta: cuánto dura y si puede leerla un proceso sin escritorio. La prueba E1 de la fase 0 (sección 23.7) debe responderlo antes de empezar la fase 3. El detalle por CLI está en T16.

Claude (sesiones SSH de Claude Desktop y Remote Control) y Codex (conexiones remotas) ya permiten dirigir sus agentes en otra máquina. La prueba E3 los usa dos semanas y la sección 21 los compara con esta propuesta.

### 16.1 Instalación e inicio de sesión en un servidor Linux

El usuario instala cada CLI y entra con la orden oficial, sin navegador en el servidor (T16.1). La unidad C21 (los cinco CLI, fase 3) detectará, guiará y comprobará, pero no leerá ni guardará ninguna sesión.

- **Cuenta separada.** Los agentes viven en una cuenta del sistema distinta de la que compila, como `taller-agentes`. Así, una dependencia maliciosa que se ejecute al compilar no alcanza las sesiones (sección 12.6). Dentro de esa cuenta no hay separación: cada agente puede leer las sesiones de los demás CLI.
- **Usuario normal.** Claude Code [rechaza su modo sin permisos como root](https://code.claude.com/docs/en/permission-modes).
- **Paquete completo de Aether.** Pide Linux x64 con glibc 2.35 o posterior (`docs/installation.md:14`).

### 16.2 Reglas de cuenta de cada proveedor

| CLI | Lo que dicen sus condiciones | Regla propuesta en Aether |
|---|---|---|
| Claude Code | Un tercero [no puede recoger, guardar ni intermediar](https://code.claude.com/docs/en/legal-and-compliance) credenciales. El usuario sí puede entrar en el programa sin modificar. Los límites suponen un uso «ordinary, individual». Para entornos sin navegador ofrece [`claude setup-token`](https://code.claude.com/docs/en/authentication), un token de la suscripción que dura un año | Sesión o token propios en una máquina propia; si no, clave de API |
| Codex | Recomienda [la clave de API para automatizar](https://learn.chatgpt.com/docs/auth/ci-cd-auth). Admite su archivo de sesión solo en infraestructura privada de confianza, sin trabajos simultáneos que lo compartan | Una sesión por máquina, sin copiar el archivo |
| Antigravity | Permite [usar el CLI sin interfaz y envolverlo con otra](https://www.antigravity.google/terms). Prohíbe usar sus credenciales en software ajeno y repartir una cuenta | Solo el programa oficial |
| Gentle Shell y OpenCode | Rigen las condiciones del proveedor de modelos. Anthropic destina la suscripción a [sus propias aplicaciones](https://code.claude.com/docs/en/legal-and-compliance) | Clave de API, salvo que el proveedor autorice otra cosa |

Aether añade reglas propias, más prudentes:

- Una suscripción trabaja desatendida en una sola máquina a la vez.
- Las suscripciones no se usan en máquinas temporales ni ajenas. Es prudencia, no una prohibición de todos los proveedores: el token quedaría expuesto. Allí se usa una clave de API.
- En una máquina alquilada, un agente autónomo con clave de API no empieza hasta que declares el tope de esa cuenta. La tarjeta lo muestra aparte, en la línea «Modelos» (sección 13.8).
- El proveedor del modelo recibe el código que lee el agente. Un proyecto `restricted` no admite agentes sin una autorización que nombre a ese proveedor (sección 12.4).

Las preguntas P12 y P29 piden decidir qué cuentas trabajarán en el servidor. Esta tabla resume los textos públicos del 27-12-2026 y no sustituye una consulta al proveedor.

### 16.3 Matriz de lo que Aether admite hoy

La tabla describe el código actual en local; T16.2 añade más filas y la evidencia.

| Capacidad | Claude Code | Codex | Antigravity | Gentle Shell | OpenCode |
|---|---|---|---|---|---|
| Terminal interactiva | Sí | Sí | Sí | Sí | Sí |
| Turno autónomo | Sí | Sí | Sí | Sí | No |
| Reanudar en la misma máquina | Sí | Sí | Sí | Sí | Sí |
| Web en una misión | Sí | Sí | No | No | Sí |
| Límite de uso visible | Sí | Sí | Parcial | Parcial | No |
| Funciona en un servidor | Sin probar | Sin probar | Sin probar | Sin probar | Sin probar |

Cuatro puntos necesitan trabajo antes de usarse fuera:

- **Variables.** El modo autónomo entrega a todos la misma lista corta, que protege pero excluye las claves de API y lo que Antigravity necesita para leer su sesión. C21 definirá una lista por CLI (T16.3). Los agentes locales conservan su entorno, del que solo se retiran más claves.
- **Configuración del proyecto.** Claude Code sin terminal [ejecuta sin preguntar](https://code.claude.com/docs/en/headless) las órdenes automáticas y los servidores de herramientas del repositorio. Solo se usará en proyectos autorizados y con esa configuración aprobada. C21 fijará además la versión de cada CLI.
- **Web.** El puente actual se cierra con la interfaz (`src-tauri/src/aether.rs:748`). En remoto se abrirá en la máquina del agente.
- **Cuota y permisos.** Hoy se deducen de palabras del mensaje (`src-tauri/src/aether/workbench/night/drivers.rs:63-78`). C23 (agente remoto) usará los tipos de error de cada CLI. Con la cuota agotada, el agente espera la renovación y avisa; nunca cambia de cuenta (pregunta P26).

OpenCode autónomo queda para la fase 8, cuando haga falta sin supervisión y su modo por turnos esté comprobado.

### 16.4 Conversación, instrucciones y herramientas

- **«Continuar allí»** (C25, fase 4) abre una conversación nueva en la otra máquina, igual para los cinco CLI. Viajan el código exacto, las instrucciones aprobadas y un resumen (sección 8.4 y pregunta P24).
- **La conversación original** se queda en los archivos de su CLI y en la base actual de Aether. Trasladarla se pospone hasta superar una prueba por CLI (sección 29.1). OpenCode es el primer candidato, porque exporta e importa sesiones oficialmente (T16.4).
- **Las instrucciones, skills y comandos** viajan desde la fase 3, archivo por archivo y con aprobación, porque pueden contener rutas o datos privados.
- **La memoria Engram y los servidores MCP** (programas que dan herramientas al agente) de otras máquinas esperan a la fase 8.
- **`aether_run`** (C39, fase 7) permitirá que un agente pida un trabajo (sección 19.5).

### 16.5 Qué debe demostrar E1

Los pasos comunes están en la sección 23.7 y las comprobaciones de cada CLI, en T16.5. Para ofrecer un CLI en remoto debe cumplirse todo esto:

1. Entra sin navegador y sin copiar archivos desde el PC.
2. Su proceso depende de la unidad de systemd, no de la conexión SSH. Si depende de la conexión, la prueba no cuenta.
3. Una tarea de más de una hora termina aunque se corte SSH.
4. La sesión sigue válida tras reiniciar el servidor y a las 48 horas.
5. En los cuatro con modo autónomo, un turno que pide un permiso se detiene y dice cuál.

El fallo de un CLI no detiene el plan: el selector lo marcará «solo en el PC» o «solo con clave de API», con el motivo. Si ninguno conserva su sesión 48 horas, la compilación remota de la fase 2 sigue siendo válida y las fases 3 y 4 se replantean (sección 24.5).

[Volver al índice](#indice)

---

<a id="s17"></a>

## 17. Compilación remota

Compilar fuera será una ejecución normal de clase `task`: el código exacto va a otra máquina, allí se compila y se prueba, y al PC vuelven el recibo y los archivos pedidos. El primer ejecutor integrado será GitHub Actions, que no exige tener un servidor y es el único con Windows hasta la fase 8. Para una sola compilación con el PC libre, la ventaja de tiempo será pequeña o nula. El valor está en liberar sus 16 GB de memoria, no esperar turno y validar varias ramas a la vez.

Hoy ya hay dos flujos que trabajan fuera del PC. `ci.yml` prueba Windows y Linux en cada pull request (`.github/workflows/ci.yml:3-6`). `release.yml`, lanzado a mano sin marcar la casilla de publicar, prueba, compila y deja los ejecutables para descargar (`.github/workflows/release.yml:7-12,84-90`). Lo que no está validado es el piloto `aether-cloud.yml`, que se lanza desde Aether (`docs/cloud-integration.md:3`). Lo demás es propuesta.

### 17.1 De la orden al ejecutable en el PC

| Destino, por orden de llegada | Unidades | Qué hace falta |
|---|---|---|
| GitHub Actions, Windows y Linux | Tramo 2A: C7 (ejecutor) y C8 (`/compilar`). Lo abre E0, que lanza a mano los flujos actuales | Un commit ya publicado en GitHub |
| Máquina Linux propia, por SSH | Tramo 2B: C9 a C16 y C17. Lo abren las pruebas E1 a E3 | Un equipo dado de alta |
| Google Compute Engine, Linux por SSH | E2 manual; en 2B se puede registrar una VM ya creada. C31 automatiza su ciclo tras E4 y C28 | Proyecto, acceso autorizado, precio y límite de tiempo; crédito solo si se confirma |
| Alternativa: Hugging Face Jobs con CPU, Linux | Fase 5: C29. Puede seguir al tramo 2A con C9 (supervisor), C27 y C28 (topes de dinero) | Saldo prepagado |

El recorrido es el mismo en los destinos compatibles:

1. **Pedir.** Con `/compilar` o una frase en el chat. La tarjeta muestra receta, destino, límites y última duración medida.
2. **Fijar el código.** Un commit; en una máquina propia, también los cambios sin confirmar.
3. **Elegir destino.** Aether descarta los que no tienen el sistema o las herramientas. Entre los demás decide el usuario o el valor por defecto del proyecto.
4. **Ejecutar.** El trabajo continúa aunque se apague el PC.
5. **Traer.** El PC descarga a un archivo temporal, compara la huella y renombra. No ejecuta nada.
6. **Informar.** Un fallo del código va al agente que lo escribió.

### 17.2 Lenguajes

Una receta sirve para cualquier lenguaje, porque sus pasos son órdenes. La detección automática cubre hoy Rust, Node, Python, Go y .NET (`crates/aether-worktrees/src/detect.rs:11-17`); en los demás hay que escribir la receta. Crear un `.exe` desde Linux es posible en Go y .NET con límites y, en Rust, solo como experimento (T17.2).

### 17.3 Qué se compila y qué se prueba en cada sitio

| Destino | Sistema | Límite conocido |
|---|---|---|
| GitHub Actions | Windows y Linux | [14 GB de disco](https://docs.github.com/en/actions/reference/runners/github-hosted-runners). Repositorio público: 4 procesadores y 16 GB de memoria; privado: 2 y 8 GB (27-12-2026) |
| Máquina propia | Linux | Para publicar, glibc 2.35 como máximo (`.github/workflows/release.yml:92-97`) |
| Google Compute Engine | Linux x64 | Punto de partida: 4 vCPU, 16 GB de memoria y 100 GiB de disco; comparar desde cero y con caché |
| Hugging Face Jobs | Linux | [8 procesadores, 32 GB de memoria y 50 GB de disco](https://huggingface.co/docs/hub/jobs-pricing) (27-12-2026); velocidad sin medir |
| El PC | Windows | Memoria y turno |
| Windows propio y Apple | El suyo | Fase 8 |

No se sabe si Aether cabe en 14 GB. E0 lo medirá; T17.3 da la alternativa.

Un recibo de confianza con `tested_on` del mismo commit, plataforma y receta de prueba aprobada acredita **código probado** en esa plataforma, aunque sea de otra ejecución (6.8). Solo se dirá **ejecutable probado** si consta una prueba sobre ese archivo y su misma huella. Si falta ese vínculo se indica «binario sin probar» y no se publica. Un informe rápido no sustituye a la batería completa exigida. Pasar en Wine no cuenta: la suite comprueba rutas propias de Windows (`.github/workflows/ci.yml:57`).

### 17.4 Copia preparada y cambios sin confirmar

Cada máquina propia conserva una carpeta por proyecto, confianza, plataforma y entorno. Git la actualiza y Cargo recompila solo lo afectado. Eso existirá solo en Linux propio. GitHub empieza de cero y recupera, como mucho, las dependencias ya compiladas (`.github/workflows/release.yml:42`), así que Windows se compilará entero hasta la fase 8. Nunca se copia `target` entre máquinas, porque podría darse por válido código antiguo. Lo que se publica se compila en limpio.

Los cambios sin confirmar viajan a una máquina propia como una instantánea, con `git push` por la misma conexión SSH (C13), sin tocar la rama ni el índice. Quedan fuera los archivos ignorados y los que parezcan secretos. Su recibo lleva `publishable: false`: no sirve para publicar ni para dar un commit por verificado.

GitHub solo compila lo que está en GitHub. Enviarle una instantánea exige publicar una rama temporal (C17), con un permiso propio del proyecto (pregunta P11). **Borrar la rama no borra el contenido:** GitHub advierte de que los commits [siguen accesibles para quien conozca su identificador](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository). En un repositorio público quedarían publicados para siempre, y Aether no enviará instantáneas a ninguno. La alternativa es otro repositorio, privado y sin secretos.

### 17.5 Resultados y procedencia

Los cinco ejecutables de Windows ocupan 57,6 MB (medido), menos de los 100 MB que se traen solos. El recibo identifica código, receta, entorno, pasos y huella de cada archivo; el actual no guarda entorno ni archivos (`crates/aether-worktrees/src/verify.rs:149-158`). La huella demuestra que llegó lo que la máquina registró, no que la máquina sea honrada. Los nombres se comprueban con las reglas de Windows antes de escribir (sección 12.7).

### 17.6 Fallos, destinatario y reintentos

| Clase | Ejemplo | Acción automática | Quién lo recibe |
|---|---|---|---|
| `code` | Falla el programa o una prueba que antes pasaba | Ninguna | El agente que escribió el código, solo con los fallos nuevos |
| `code`, ya fallaba | Todas las pruebas que fallan ya fallaban en el commit base | Ninguna | Usuario; no se atribuye al agente |
| `environment` | Falta una herramienta o su versión es otra | Una repetición en limpio, si la receta la pide | Usuario, con la orden exacta |
| `infrastructure` | Máquina, red, disco o memoria | Hasta `retry.max` reintentos en máquinas autorizadas | Usuario, si se agotan |
| `needs_user` | Licencia, sesión o permiso | Esperar | Usuario |

Tras un fallo, el orden será:

1. El error se muestra en cuanto aparece, con la marca «comprobando si ya fallaba».
2. Aether busca un recibo del commit base con la misma receta y el mismo entorno. Si existe, compara las listas de pruebas y no ejecuta nada.
3. Si no existe, repite solo las pruebas fallidas, en limpio y en la base, con un límite de tiempo propio (30 minutos, propuesta).
4. La corrección automática espera a ese resultado.

Si una prueba pasa al repetirla, el resultado es correcto y queda señalado como inestable. Si falta una de las dos listas, se muestra «La base también falla» y se pregunta (T8.3).

El agente recibe paso, orden, primeros errores y commit, como texto no confiable. Tendrá como máximo dos correcciones automáticas (propuesta). No puede cambiar la receta aprobada ni las plataformas exigidas, y sus cambios en archivos de pruebas se destacan antes de integrar.

Hoy no se puede clasificar así. Un programa que no arranca cuenta como error de código (`crates/aether-worktrees/src/verify.rs:444-449`), y la verificación completa del 27-12-2026 terminó con 19 pruebas fallidas de origen desconocido.

### 17.7 Cuándo no compilar fuera

| Situación | Por qué | Conviene |
|---|---|---|
| Comprobación rápida | 14 s en el PC; fuera, 24 s aun con la misma velocidad | PC |
| Una compilación final, con el PC libre | 312 s; fuera tendría que ir 1,2 veces más rápido | PC, hasta medir la máquina |
| Pruebas completas y `.exe`, con el PC libre | 47 min; en GitHub, unos 75 | PC |
| Cambios sin confirmar y repositorio público | Quedarían publicados para siempre | PC o máquina propia |
| Más de 14 GB de disco | No cabe en el ejecutor estándar de GitHub | PC o máquina propia |
| Pruebas con el escritorio, controladores o dispositivos del PC | Fuera no existen | PC |

El repositorio de Aether es una excepción: sus normas excluyen el PC (17.10).

### 17.8 Hechos medidos en este repositorio

- La verificación completa ocupó 2.512 s en el PC, el 93 % de su límite (`.aether/project.json:10`). Una máquina un 8 % más lenta lo agotaría sin ningún error.
- Una compilación esperó turno 3.592 s.
- La carpeta `target` compartida llegó a 97,8 GiB en dos días y llenó el disco.
- Dos compilaciones simultáneas se interrumpieron por falta de memoria.
- La memoria máxima de una compilación está sin medir.

Fechas y orígenes: T17.8.

### 17.9 Ejemplos de equilibrio

| Caso en que compensa | En el PC | GitHub, estimado |
|---|---|---|
| Pruebas completas y `.exe`, tras una hora de espera por el turno | 107 min | 75 min |
| Cuatro agentes terminan a la vez, con pruebas en frío | 34 min en fila | 14 min |

La estimación **supone** que GitHub es 1,6 veces más lento que el PC y no cuenta la preparación; E0 la sustituirá por medidas. En un repositorio público es gratis. En uno privado, cada validación de Windows costaría al menos 0,76 USD: los 12 USD mensuales del plan gratuito darían para 15. Hasta que exista C28, Aether solo lo usará en privado sin método de pago o con un presupuesto de GitHub que detenga el uso. Alquilar cuatro máquinas propias sale peor, por el disco que conservan (T17.9).

### 17.10 Aether como caso propio

`AGENTS.md:9` prohíbe compilar y probar en el PC, salvo petición expresa (`AGENTS.md:11`). Por eso la primera unidad del plan es C1, un flujo manual que prueba y compila un commit exacto en Windows y Linux. Solo con autorización aparte se podría avanzar `develop` al candidato validado; nunca `main`. También fijará la versión de Rust, porque hoy cada flujo instala la estable del día (`.aether/cloud.json:16,39`).

La validación exige dos recibos satisfactorios de la batería completa y de los binarios requeridos, uno por sistema, del mismo candidato exacto. `/merge` seguirá negado aquí mientras falte un recibo válido de ese commit, emitido por una máquina autorizada (C8). La pregunta P18 decide si pedir el trabajo desde Aether cuenta como asignar esa máquina.

La receta completa, la firma de los ejecutables (pregunta P17) y las licencias están en T17.10.

[Volver al índice](#indice)

---

<a id="s18"></a>

## 18. Machine Learning y cargas GPU

Aether no entrenará modelos. Elegirá la máquina, limitará el gasto, comprobará los puntos de control y conservará el resultado; entrenar, guardar el estado y buscar hiperparámetros lo harán las herramientas que ya existen. Se evaluará primero una VM de Google con una GPU y almacenamiento privado independiente de la máquina. El entrenamiento y la recuperación no requieren una cuenta de Hugging Face. La fase 6 no empieza hasta que haya un entrenamiento real que sirva de prueba.

Hoy no existe nada de esto. La única carga de GPU del código es la voz local con CUDA (`src-tauri/src/voice/whisper.rs:1`), y los modelos locales se consumen, pero no se despliegan (`src-tauri/src/assistant_local.rs:1-6`).

### 18.1 Campos de la receta y plantillas

La receta gana campos opcionales, cada uno con la unidad que lo usa. No se reserva ninguno antes.

| Campo | Para qué | Unidad |
|---|---|---|
| `checkpoint` | Puntos de control y reanudación | C32 |
| `needs.gpu`, `metrics`, `stopWhen` | Pedir una GPU, comparar y parar antes | C33 |
| `trial` | Prueba corta antes de un alquiler largo | C34 |

El núcleo no sabrá qué es una época ni un modelo: una simulación larga usará los mismos campos. Entrenar, evaluar e inferir por lotes serán recetas corrientes. La búsqueda con Optuna (C38) solo se construye si un caso la pide; los cuadernos interactivos y servir modelos quedan para la fase 8 (T18.1).

### 18.2 Puntos de control

El programa de entrenamiento debe cumplir cinco condiciones:

1. Guardar modelo, optimizador, planificador, generadores aleatorios, paso y posición en los datos.
2. Terminar cada guardado con una señal inequívoca.
3. Cargar el punto que se le indique.
4. Anotar el paso.
5. Guardar y salir cuando se le pida parar.

«Guardar cada 15 minutos» depende de ese código, no de Aether. Un ayudante opcional de Python (C34) lo resolverá en las bibliotecas que solo guardan por pasos o épocas. Aether avisará si pasa el doble del intervalo sin un punto nuevo (propuesta).

Un punto pasa por cuatro estados: `written`, escrito; `complete`, con su señal de final; `uploaded`, subido y comprobado; y `proven`, cuando una reanudación avanzó más allá de su paso. Aether reconoce la señal de las bibliotecas habituales (T18.2). Sin señal reconocida no hay reanudación automática. Conserva los últimos y el mejor, y nunca borra el último verificado antes de verificar otro. Tampoco abre su contenido, porque puede ejecutar código.

### 18.3 Reanudar en otra máquina

La reanudación será automática en la misma GPU y, si la receta lo permite, en otra NVIDIA con memoria suficiente y la misma precisión; en ese caso los números serán distintos. Pasar de NVIDIA a AMD es otro experimento, no una reanudación.

Antes se confirma que el intento anterior terminó, se comprueban las huellas y se descuenta lo ya consumido en intentos, tiempo y dinero: el presupuesto es de la ejecución, no de cada intento. Después, el primer paso debe ser posterior al guardado. Si aparece el paso 1, el programa ignoró el punto y Aether lo detiene.

Alquilar una sustituta con el PC apagado está desactivado por defecto (pregunta P8). Sin ese permiso, la ejecución espera con el punto conservado.

### 18.4 Compatibilidad antes de pagar

La comprobación tendrá tres momentos:

1. **Antes de alquilar.** Se filtran las ofertas por memoria y versión de CUDA. No cuesta nada.
2. **Al llegar.** Una sonda usa memoria real y hace una operación en PyTorch, antes de copiar datos.
3. **Antes del trabajo largo.** Una prueba corta ejecuta pocos pasos, guarda y reanuda. Gasta dentro del mismo tope, mide velocidad, memoria y tamaño del punto, y corrige la estimación.

T18.4 contiene la tabla de versiones de PyTorch, CUDA y ROCm, con fecha. Lo que no figure aparecerá como «sin comprobar».

### 18.5 Métricas, parada, comparación y búsqueda

El programa escribirá métricas y progreso en un archivo. Aether mostrará la última cifra, una curva y una tabla de experimentos con métrica final, coste, duración, commit y datos.

La parada temprana cubrirá cuatro casos: valor no numérico, objetivo alcanzado, estancamiento y GPU ociosa. La métrica de selección se fija antes de lanzar. Tras muchas pruebas, el mejor resultado puede deberse al azar: Aether propondrá repetir los mejores con otras semillas y dirá que no hay un ganador claro si la diferencia es menor que la variación entre ellas.

### 18.6 Varias GPU

Varias GPU en una máquina no exigen nada nuevo: es una orden de `torchrun` en la receta. Un intento corre en una sola máquina; usar varias queda para la fase 8. Repartir un modelo grande entre equipos de casa no es realista: intercambiar 14 GB en cada paso a 1 Gbps lleva unos 112 segundos (estimación). Conviene una GPU mayor o varios experimentos independientes.

### 18.7 Proveedores

| Orden | Proveedor | Por qué | Tope en dinero |
|---|---|---|---|
| 1 | Google Compute Engine (C31) | GPU solo con cuota, disponibilidad, precio y almacenamiento comprobados. Comparar coste por entrenamiento recuperable | Ninguno demostrado; un crédito no bloquea cobros |
| 2, opcional | Hugging Face Jobs (C29) | [Monta su almacén](https://huggingface.co/docs/hub/jobs-configuration) con los puntos y evita administrar la VM | Saldo prepagado sin recarga, si se confirma el bloqueo |
| 3, si aporta una mejora | RunPod (C37) | Comparar GPU, preparación, volumen y salida; necesita C35 | Verificar prepago, recarga y cargos del volumen |
| Sin adaptador | Modal | Incluye un crédito mensual, útil para probar a mano | Sin comprobar |

Los precios están en T13. **Se comparan por coste hasta terminar, no por hora**, con la velocidad de la prueba corta. Sin ella, Aether muestra las ofertas y no declara ninguna más económica.

Un trabajo de Hugging Face puede esperar GPU [hasta 24 horas por defecto](https://huggingface.co/docs/hub/jobs-configuration). Aether limitará también esa espera, para que nada siga en marcha después de la hora aprobada.

### 18.8 Registro de modelos y reproducibilidad

El registro (C34) será un índice local: nombre, versión, huella, métricas y la ejecución de la que salió el modelo, con su commit, datos y entorno. Publicar un modelo siempre pedirá confirmación.

Aether garantiza que cada resultado queda **registrado** y puede volver a ejecutarse con las mismas entradas. No garantiza números idénticos: PyTorch [tampoco lo hace entre versiones ni plataformas](https://docs.pytorch.org/docs/2.16/notes/randomness.html).

### 18.9 Qué garantiza cada parte y orden de cierre

| Aether | El código de entrenamiento | El proveedor |
|---|---|---|
| No alquila sin precio ni por encima del tope | Guarda el estado completo y a tiempo | Corta a la hora fijada |
| Un punto disponible está verificado en el almacén | Reacciona a la parada | Tiene la GPU anunciada |
| No borra el último punto válido | Continúa en la posición correcta de los datos | Emite la factura final |
| Llama reanudación solo a la que avanza | Produce un modelo de calidad | Avisa, o no, de una interrupción |

El cierre seguirá este orden: última métrica, exportación, subida, verificación de huellas, final del registro, **recibo, siempre el último en subir**, petición de borrado, confirmación de que la máquina ya no existe y aviso. Sin el recibo y todas las salidas obligatorias comprobadas fuera, Aether no pide borrar. El corte de un ejecutor efímero puede ocurrir antes; no se garantiza entonces la última escritura. Si falta la confirmación, el mensaje será «modelo guardado, cierre pendiente», no «terminado».

### 18.10 Por qué esperar a un entrenamiento real

Faltan datos que decidirían el diseño: qué biblioteca se usa, cuánto ocupa un punto, cuánto dura el trabajo y dónde están los datos. Tampoco habría con qué probar una reanudación.

La fase se abre con un entrenamiento manual reproducible en una sola GPU: duración, tamaño de datos, métrica y un punto recuperado (P19 y P20). Sirve un equipo disponible o una VM de Google autorizada. Para automatizar la ruta de Google se necesitan C28, C31 y el almacén comprobado de C35; C32 valida los puntos. C29 es una alternativa, no una dependencia.

[Volver al índice](#indice)

---

<a id="s19"></a>

## 19. Workflows y automatizaciones

La automatización empezará con guiones: un programa corto pide trabajos a Aether con la orden `aether run`, espera sus recibos y decide el paso siguiente, dentro de un límite aprobado por ti. Los agentes usarán la misma puerta. Un formato declarativo de flujos, con su motor, solo se construirá si dos flujos reales no se pueden escribir bien así. Todo es propuesta para la fase 7 (C39, la puerta; C41, C42 y C43, lo condicional), salvo los horarios, que llegan en la fase 4 (C26). El detalle está en T19.

### 19.1 Un guion que se puede repetir

Este guion encarga un cambio a Codex, lo prueba y le devuelve los fallos, hasta tres pasadas:

```js
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
const aether = (...args) => JSON.parse(execFileSync("aether", ["run", ...args], { encoding: "utf8" }));
const pedir = (clave, trabajo) => aether("request", clave, JSON.stringify(trabajo));
const esperar = clave => aether("wait", clave)[0];
const bien = r => r.outcome === "ok" || r.verdict === "preexisting";
const { objetivo } = JSON.parse(readFileSync(process.env.AETHER_PARAMS, "utf8"));

pedir("codex", { recipe: "implementar", params: { objetivo } });
let entrega = esperar("codex"), prueba;
for (let n = 1; n <= 3 && bien(entrega); n++) {
  pedir(`probar-${n}`, { recipe: "project:verify.full", code: entrega.commit });
  prueba = esperar(`probar-${n}`);
  if (bien(prueba) || prueba.class !== "code" || n === 3) break;
  pedir(`corregir-${n}`, { to: "codex", task: "Corrige estos fallos", evidence: [`probar-${n}`] });
  entrega = esperar(`corregir-${n}`);
}
process.exitCode = prueba && bien(prueba) ? 0 : 1;
```

Cada petición crea una ejecución **hija** con una clave fija, como `probar-2`. Si la máquina se reinicia, el guion vuelve a empezar por la primera línea: ante una clave que ya existe, Aether no lanza nada nuevo y, si la hija terminó, devuelve su recibo. Así llega en segundos al punto del corte. Para ello, claves y decisiones solo pueden depender de parámetros y recibos, no de la hora ni del azar (T19.2).

Un guion cubre dependencias, paralelismo, condiciones, bucles y esperas en un lenguaje que ya existe. Puede escribirlo el chat o un agente; su commit queda fijado al aprobarlo.

### 19.2 Reglas comunes

- **Cuándo acaba el paso de un agente.** Cuando su encargo queda en `done`, aunque el agente siga vivo para corregir después. Un encargo de edición sin commits nuevos cuenta como fallido, como hoy en las cadenas (`src-tauri/src/aether/pipeline/coordinator.rs:259-261`).
- **Pruebas ligadas al código exacto.** Una comprobación o revisión vale solo para el commit que recibió.
- **Qué vuelve al agente.** Solo los fallos de clase `code` que no existían ya en el commit base (`preexisting`).
- **Qué no se corrige con código.** Una avería (`infrastructure`) crea otro intento, según `retry`. Si falla el entorno o hace falta una persona, el trabajo se detiene: un agente no debe «arreglar» una herramienta que falta.
- **Texto no confiable.** Un registro o la opinión de un agente puede provocar otra pasada, nunca superar el máximo, integrar ni ampliar un límite.

### 19.3 Ejemplo A: implementar, verificar y revisar

El guion completo, de unas 40 líneas, está en T19.3 con sus recetas.

| Lo que pediste | Qué ocurre |
|---|---|
| 1. Codex implementa en una rama | Agente en `taller-agentes`, la cuenta con las sesiones de los CLI |
| 2 y 3. Una máquina compila y otra prueba | A la vez: GitHub Actions compila en Windows y `taller` prueba en Linux |
| 4 y 5. Los errores vuelven a Codex y los corrige | Otro encargo al mismo agente, con los recibos |
| 6. Se verifica otra vez | Hasta tres pasadas en total |
| 7. Claude revisa | Solo lee y entrega hallazgos con su gravedad. Un bloqueante gasta otra pasada |
| 8. Tú decides | La vista muestra cambios, recibos, hallazgos y coste, y ofrece preparar la integración, pedir cambios o descartar |

El peor caso son 10 ejecuciones, 6 turnos de agente, 8,5 horas sin contar esperas de turno y 1,80 USD si el repositorio es privado (T19.4). El ejemplo B, experimentos con GPU, está en la sección 25.6.

### 19.4 Aprobación, parada y PC apagado

**Aprobación.** Una sola tarjeta muestra qué recetas puede pedir el guion, en qué máquinas, cuántas veces, cuánto tiempo y con qué dinero. Cambiar algo, también el commit del guion, exige otra.

**Decisión final.** «Preparar integración» abre la confirmación de `/merge`, que ya existe (`src-tauri/src/aether/dispatch/integrate.rs:1-6`). Nada se integra solo.

**Cancelación.** Impide peticiones nuevas y pide parar a todas las hijas. Se lee «Cancelación pedida, sin confirmar» hasta tener todos los recibos. Los commits entregados se conservan. Liberar lo alquilado es obligación de Aether, no del guion.

**PC apagado.** Si el plan se entregó a `taller-planes`, la cuenta que decide sin el PC, el guion continúa hasta el final. Si no, las hijas en marcha terminan y las siguientes esperan a que vuelvas.

### 19.5 La puerta: `aether_run`

La orden `aether run` y la herramienta `aether_run` permiten consultar, pedir, esperar y cancelar lo propio (T19.1). Lo que se puede pedir está en un **sobre**, la clave `delegated` de la receta: vacío por defecto y aprobado por ti.

| La petición | Resultado |
|---|---|
| Cabe en el sobre | Se ejecuta y se descuenta de él |
| No cabe | Queda como propuesta en una tarjeta. Quien la hizo recibe `pending` y sigue |
| Está prohibida | Se rechaza sin tarjeta |

- **Prohibido siempre:** subir sus límites, añadir máquinas, cambiar permisos, leer secretos, integrar, publicar, aprobar o crear horarios.
- **Dinero:** sin importe en el sobre, toda petición con coste queda como propuesta. Un agente solo puede proponer un alquiler; un guion puede iniciarlo si la tarjeta que aprobaste incluía ese importe.
- **Sin crecimiento:** una hija no puede pedir otras, las peticiones idénticas de un agente se unen y hay como máximo tres propuestas pendientes (propuesta).

Estos límites se cumplen en lo que pasa por Aether. Un agente con terminal puede hacer todo lo que permita su cuenta del sistema; por eso no la comparte con las compilaciones ni con las claves (sección 12.11). La pregunta P13 decide si puede lanzar pruebas sin preguntar, que equivale a ejecutar su propio código en esa máquina.

Hoy existe un puente MCP por misión, limitado a la web y a Claude Code y OpenCode (`src-tauri/src/aether/mission_web/launch.rs:49-50`, `:62-68`). Servirá de base cuando C2 saque su clave de los argumentos (`src-tauri/src/aether/mcp_bridge.rs:123-129`). Codex, Antigravity y Gentle Shell usarán la orden; que los cinco la usen bien está sin confirmar. La auditoría ya llama `aether_run` a las órdenes que ejecuta el chat (`src-tauri/src/aether.rs:514`): C39 deberá distinguir ambos usos.

### 19.6 Horarios

Un horario lanza una receta en una máquina concreta, aunque el PC esté apagado, mediante un temporizador de systemd (T6.9). La integración aplazada actual (`src-tauri/src/persistence/schedules.rs:1-4`) es otra cosa y no cambia.

| Campo | Qué decide |
|---|---|
| `when` | Días, hora y zona horaria |
| `code.branch` | Rama. Se usa su último commit que ya esté en la máquina, y el recibo dice cuál es y de cuándo |
| `missed` | Con la máquina apagada, `one` recupera una sola cita perdida; `none`, ninguna |
| `startWithinSecs` | Retraso máximo con el que aún puede empezar |
| `expires` | Fecha en que deja de lanzarse |

Se aprueba una vez, con receta, máquina y límites. Si la ejecución anterior sigue viva, la cita se omite. Si la receta cambia, el horario queda «detenido: la receta cambió» y pregunta. Se pausa o retira desde la lista de trabajos.

### 19.7 Formato declarativo, solo si hace falta

Sería una receta `workflow` con pasos declarados. Ganaría dos cosas: la tarjeta mostraría todos los pasos antes de empezar y el flujo podría esperar días una respuesta sin ocupar nada. A cambio, Aether mantendría un lenguaje y un motor propios, entre 2.300 y 7.000 líneas más.

Se abre cuando dos flujos reales no puedan escribirse bien como guion. T19.5 conserva el borrador y T19.6, el ejemplo A en ese formato.

### 19.8 Qué pasa con lo actual

Los encargos nocturnos, las cadenas (`/pipelines`) y la comparación de dos modelos (`/compare`) siguen como están (pregunta P25). Solo si se construye el motor, C43 los convertirá en recetas y retirará el código antiguo cuando pasen los mismos casos de prueba. Lo ya empezado terminará con su motor. Detenerse entre C42 y C43 obligaría a mantener dos motores.

[Volver al índice](#indice)

---

<a id="s20"></a>

## 20. Tecnologías existentes que conviene reutilizar

Aether se apoyará en OpenSSH, systemd y Git para trabajar en tus otras máquinas; en GitHub Actions para validar sin servidor y en Google Compute Engine para alquilarlo; y en las herramientas de cada proyecto, para compilar o entrenar. Ningún gestor de clústeres o de nubes sirve como base; dstack es el único que convendría conectar más adelante. Quien trabaje solo en local no instalará ni arrancará nada nuevo. Licencias, compatibilidad y costes están en T20.

### 20.1 Reglas para adoptar una herramienta (propuesta)

Una herramienta externa entra solo si cumple las ocho reglas:

1. **Es opcional.** Aether trabaja en local sin ella y, si falta, dice cómo instalarla.
2. **No manda sobre el estado.** La referencia es el registro de Aether; la herramienta aporta un identificador externo.
3. **No repite por su cuenta.** Sus reintentos y sus reinicios automáticos se desactivan. Repetir es siempre un intento nuevo.
4. **Se declara dónde funciona:** en qué sistema corre la propia herramienta y qué sistemas ofrecen las máquinas que maneja.
5. **No copia credenciales** a las máquinas que crea. Si lo hace por defecto, se configura para impedirlo.
6. **Se llama como proceso aparte**, con la versión probada anotada. Con una versión desconocida, Aether pide confirmación antes de crear nada. Si la instala Aether, comprueba su huella.
7. **Su licencia se revisa antes de repartirla.** La opción inicial es detectar la que ya instaló el usuario.
8. **Se puede quitar** sin perder la lectura de los trabajos anteriores.

Un adaptador de alquiler propio necesita además un motivo que dstack no cubra. Hoy ese motivo es que el proveedor corte el cómputo a la hora fijada y, de los destinos elegidos, lo cumplen tres: Hugging Face Jobs, Google y RunPod. Modal también corta, pero no se prevé un adaptador (T20.3). El siguiente destino, incluidos Slurm y Kubernetes, irá por dstack, salvo que dstack no sirva.

### 20.2 Qué se usa y cuándo

El tramo 2A de la sección 26 usa GitHub Actions y el 2B, máquinas propias.

| Para qué | Herramienta | Cuándo |
|---|---|---|
| Compilar y probar en Windows y Linux sin máquina propia | GitHub Actions, con los flujos y la caché que el repositorio ya tiene (`.github/workflows/release.yml:42`) | Fase 1 para validar Aether; tramo 2A desde `/compilar` |
| Conectar con una máquina tuya y llevar el código | OpenSSH y Git; Aether ya llama a Git como programa externo (`crates/aether-worktrees/src/git.rs:31`) | Tramo 2B |
| Mantener vivos los trabajos y lanzar horarios | systemd | Tramo 2B; horarios, fase 4 |
| Instalar versiones de lenguajes | rustup, uv o mise, si el proyecto las declara | Tramo 2B |
| Llegar a un equipo detrás de un router | Tailscale o WireGuard, con instrucciones y sin código en Aether | Tramo 2B |
| Avisar con el PC apagado | ntfy (pregunta P14) | Fase 4 |
| Alquilar una máquina con disco, CPU o GPU | Google Compute Engine; Cloud Storage si los datos deben sobrevivir | Piloto manual en fase 0, alta por SSH en 2B, alquiler por Aether en fase 5 |
| Ejecutar por minutos sin administrar una máquina | Hugging Face Jobs y su almacén | Opción de la fase 5 |
| Entrenar | PyTorch, TensorFlow o lo que use el proyecto | Fase 6 |
| Datos en otro almacén, GPU en otro proveedor, búsqueda de parámetros | rclone y restic; RunPod; Optuna | Fase 6, solo si un caso lo exige |
| Más nubes y clústeres | dstack | Fase 8 |

Docker no es obligatorio en ningún caso. Hugging Face Jobs administra sus contenedores; en tus máquinas son una opción de la receta (sección 11).

### 20.3 Productos que ya cubren una parte

Claude y Codex ya permiten trabajar en un servidor propio. La prueba E3, dos semanas de uso real, los incluye antes de construir las fases 3 y 4 (agentes en otra máquina).

| Producto | Qué cubre | Qué falta para lo que pides |
|---|---|---|
| [Sesiones SSH de Claude Desktop](https://code.claude.com/docs/en/desktop-ssh) | Claude Code en un servidor, con la tarea en marcha aunque cierres el PC | Solo Claude Code. Para tareas de más de seis horas pide dejar el PC conectado, salvo en cuentas con un inicio de sesión más largo |
| [Conexiones remotas de Codex](https://learn.chatgpt.com/docs/remote-connections) | Codex en un servidor por SSH y traslado de una conversación entre equipos | Solo Codex. No aclara si la tarea sigue al desconectar |
| [Claude Remote Control](https://code.claude.com/docs/en/remote-control) | Manejar Claude Code desde la web o el teléfono, con avisos | Solo Claude Code, con suscripción |
| [Coder](https://coder.com/docs/coder-agents) | Entornos remotos con un agente propio, que puede delegar en otros | Un servidor permanente y plantillas que mantener, para una sola persona |
| [DevPod](https://devpod.sh/docs/what-is-devpod) | Entornos de desarrollo en contenedores | No lanza ni vigila trabajos; sin versión estable nueva desde marzo de 2025 |

En su documentación no aparece una lista única con los cinco CLI, ni recibos de compilación, ni un tope de gasto común. La comparación completa está en T20.4.

### 20.4 Lo que no se adopta

| Herramienta | Motivo |
|---|---|
| Nomad y HTCondor | Procesos residentes en cada equipo para muy pocas máquinas; no conocen ramas, agentes ni dinero. Nomad, además, no tiene licencia abierta |
| SkyPilot | Basta un gestor de varias nubes, y dstack cubre además Slurm. Queda como reserva |
| Ray como planificador | En Windows es [beta](https://docs.ray.io/en/latest/ray-overview/installation.html). Un proyecto puede usarlo dentro de su trabajo |
| Compilación distribuida de sccache y ejecución remota de Bazel | Exigen servidores con root o describir de nuevo cada proyecto |
| BuildKit administrado por Aether | `docker build` ya lo usa |

Las ideas que sí se aprovechan están en T20.2 y los demás descartes, en T20.3.

### 20.5 Condiciones para conectar dstack

dstack no usa hoy la hora de fin de los proveedores. Por eso su adaptador fijará siempre una duración máxima, que en dstack está [desactivada por defecto](https://dstack.ai/docs/reference/dstack.yml/task/), y no alquilará de forma automática ni mostrará un máximo garantizado (sección 13.6 y T20.5).

[Volver al índice](#indice)

---

<a id="s21"></a>

## 21. Alternativas arquitectónicas y sus trade-offs

Se recomienda usar primero GitHub Actions para compilar commits publicados y construir después, solo si las pruebas muestran que hace falta, un programa propio pequeño para tus máquinas, basado en `ssh`, systemd y Git. Ninguna otra opción cubre a la vez los cinco CLI en una sola lista, los cambios sin confirmar, los equipos propios y el dinero limitado. Lo que ya existe es la referencia que ese programa debe superar en la fase 0.

### 21.1 Requisitos que separan las opciones

La columna A describe el diseño, que hoy no existe. La H reúne Actions, `ssh -t` y las herramientas de Claude y Codex (sección 20.3).

| Requisito | A. Nodo propio | B. SkyPilot o dstack | C. Nomad, k3s o HTCondor | D. Guiones con ssh y systemd | E. Solo Actions | H. No construir |
|---|---|---|---|---|---|---|
| Ejecutar en Windows | Con Actions; equipo propio, fase 8 | No | Sí, salvo k3s | No | Sí | Con Actions |
| Cambios sin confirmar | Sí | Sí | No | A mano | No: exige publicar | A mano |
| Los cinco CLI en una lista | Sí | No | No | No | No | No |
| Sigue con el PC apagado | Sí | Con servidor aparte | Con servidor aparte | Sí | Sí | Sí, con límites |
| Corte puesto por el proveedor | Donde exista | No lo pide | No | A mano | Sí | A mano |
| Sin servicio permanente nuevo | Sí | No | No | Sí | Sí | Sí |

### 21.2 Comparación

La complejidad y la reversibilidad son juicios de diseño. Los datos con su fuente están en T20.6.

| Alternativa | Ventajas | Desventajas | Coste de funcionamiento | Complejidad | Reversibilidad |
|---|---|---|---|---|---|
| **A. Nodo propio pequeño y proveedores** | Un solo registro de código, límites, gasto y resultados, para agentes y trabajos; no exige Docker ni Python | Código propio que mantener: de 15.800 a 50.700 líneas hasta la primera versión (estimación, sección 26) | Ninguno sin máquinas; en ellas, un supervisor por trabajo vivo | Media-alta | Alta: archivos legibles y piezas separables |
| **B. Todo sobre SkyPilot o dstack** | Muchas nubes desde el primer día | Segundo registro de estado; equipos propios solo con Linux y, en dstack, con `sudo` sin contraseña | Un servidor | Baja para GPU; alta para agentes | Media |
| **C. Planificador de clúster** | Colas y reinicios probados durante años | No conoce ramas, agentes ni dinero | Procesos residentes en cada equipo | Alta | Baja |
| **D. Guiones con `ssh`, systemd y Git** | Casi todo está instalado; muy poco código | Sin registro común, reserva de dinero, Windows ni recogida comprobada | Ninguno | Crece con cada guion | Muy alta |
| **E. Solo GitHub Actions**, con sus máquinas o con un ejecutor en tu equipo | Ya funciona en Windows y Linux | Exige publicar el código; no sirve para agentes ni para trabajos largos en equipos propios | Minutos o, con ejecutor propio, un servicio que actualizar | Baja | Alta |
| **F. Separar primero motor e interfaz** | Varias interfaces a la vez | De 10.500 a 28.000 líneas (estimación) sin una capacidad nueva visible | Un proceso más en el PC | Muy alta | Baja |
| **G. Servicio residente o coordinador siempre encendido** | Reparte y alquila con el PC apagado | Guarda fuera de casa una clave capaz de gastar | Un servidor permanente | Alta | Media |
| **H. No construir Compute** | Disponible hoy | Una ventana por herramienta y por máquina; sin topes ni historial común | Ninguno nuevo | Nula | Total |

### 21.3 Por qué no se eligen y qué cambiaría la decisión

Si se cumple una condición, la decisión debe revisarse aunque ya se haya empezado. E0 a E3 son pruebas de la fase 0 (sección 23.7).

| Alternativa | Motivo principal | Qué cambiaría la decisión |
|---|---|---|
| B | El primer uso es compilar y alojar agentes, no alquilar GPU | Que casi todo el trabajo pase a ser entrenamiento en contenedores Linux, o que dstack use la hora de fin de los proveedores |
| C | Añade administración antes de que exista el problema | Varias personas o equipos que envíen trabajo a la vez, con esperas frecuentes. HTCondor se probaría primero |
| D | Cada carencia pide otro guion | Que, tras la fase 2, solo se use una máquina Linux y sin agentes |
| E | Sirve para commits publicados, y por eso va primero (tramo 2A); no cubre lo demás | Que E0 y E3 muestren que basta y que publicar ramas sea aceptable en tus proyectos (P11) |
| F | Mucho riesgo sin beneficio inmediato | Una de las tres condiciones de la sección 4.7 |
| G | Una máquina tuya ya puede continuar un plan entregado, sin proceso residente | Necesidad repetida de alquilar con el PC apagado. Sustituir una GPU perdida no la exige (P8) |
| H | Aún no se sabe si basta | Que cubra las dos semanas de E3: solo se haría la fase 1 (P3). Si Claude y Codex se bastan con sus herramientas y no usas los otros tres CLI, no se abren las fases 3 y 4 |

### 21.4 Por qué la elección no obliga a acertar a la primera

La opción A contiene a la E y a la D. Su primer destino es Actions; el segundo, una carpeta por intento, una unidad de systemd y `git push`. Si el proyecto se detiene en cualquiera de los dos, lo construido sigue siendo útil.

B entra cuando haga falta un cuarto destino de alquiler (sección 20.1). G y F siguen siendo posibles: el nodo puede volverse residente sin cambiar sus operaciones, y la entrega de tareas será una función compartida.

Lo difícil de deshacer son los formatos: la carpeta del intento, la receta, los identificadores y la regla de quién manda. Por eso el primer contrato contiene solo lo que se usa al principio y el resto queda como borrador (sección 28).

El argumento más fuerte contra A es su mantenimiento por una sola persona. Lo limitan dos reglas: como máximo tres adaptadores de alquiler propios y revisión del alcance al cerrar cada fase (sección 24.5).

[Volver al índice](#indice)

---

<a id="s22"></a>

## 22. Riesgos técnicos y operativos

Cuatro riesgos pueden hacer fracasar el proyecto, y ninguno es de programación: que las sesiones de los CLI no duren en un servidor, que no haya dónde validar tanto código, que el alcance crezca y que se construya algo que ya existe. La fase 0 comprueba tres; el alcance se vigila al cerrar cada fase. El mayor coste oculto es una máquina siempre encendida.

### 22.1 Riesgos principales

Probabilidad (P) e impacto (I) son juicios: alto (A), medio (M) o bajo (B). Los códigos C son unidades (sección 26); los E, pruebas de la fase 0 (23.7); los P, preguntas (30). Van en este orden: técnicos (1 a 6), operativos (7 a 11), dinero, seguridad (14 a 18) y mantenimiento.

| N.º | Riesgo | P/I | Medida | Señal temprana | Dónde se trata |
|---|---|---|---|---|---|
| 1 | Tras perderse una respuesta, un trabajo se ejecuta dos veces o dos máquinas dirigen el mismo plan | M/A | Carpeta exclusiva por intento; el silencio nunca autoriza otra máquina; se comprueba quién manda (sección 6) | Intentos «sin respuesta» | C9, C10, C24 |
| 2 | Un corte al lanzar un agente pierde su encargo. Hoy se guarda después y el error se ignora (`src-tauri/src/aether/dispatch/tools.rs:1031-1034`) | M/A | Guardar antes de lanzar | Terminales sin misión | C4 |
| 3 | Los procesos mueren al cerrar SSH o quedan vivos al detenerlos; hoy, fuera de Windows, solo se termina el directo (`crates/aether-worktrees/src/verify.rs:547-557`) | A/A | Una unidad de systemd por intento, con todo su árbol | Agente ausente; memoria ocupada sin trabajo | E1, C9, C11, C23 |
| 4 | La copia preparada da por bueno un resultado antiguo o llena el disco | M/A | Compilar en limpio lo que se publica; disco libre mínimo | Huella distinta de la compilación limpia | C14, C15 |
| 5 | El camino local y el remoto se separan con el tiempo | A/M | Entrega y criterio de final compartidos | Una función escrita dos veces | C6, C18 |
| 6 | Empeora el uso en un solo PC | M/A | Límite fijo de procesos, memoria y arranque (sección 24.1) | Medidas peores que las iniciales | E5 |
| 7 | No hay dónde validar: el repositorio prohíbe compilar y probar en el PC (`AGENTS.md:9`) | A/A | Validar en GitHub un commit exacto, antes que nada | Ramas terminadas que esperan | E0, C1 |
| 8 | No tienes una máquina Linux con systemd | M/M | Probar con una VM de Google temporal si se autoriza el coste; Actions no necesita servidor propio | Respuesta a P1 y P4 | C7, C11, C31 |
| 9 | El inicio de sesión de un CLI caduca o falla sin nadie delante | M/A | Admitir solo los CLI que superen la prueba; aviso | Fallos antes de 48 horas | E1, C21 |
| 10 | Se pierde una máquina, propia o alquilada, con trabajo sin recoger | M/A | Recibo, final del registro y commits a salvo antes de borrar | Días sin traer resultados | C13, C14, C24, C28 |
| 11 | Un CLI, un proveedor o un nodo cambia de versión. RunPod fijó la retirada de su API v1 para el [15-11-2026](https://docs.runpod.io/api-reference-v2/migrate-from-v1.md); `claude -p`, sin terminal, tendrá [otro modo por defecto](https://code.claude.com/docs/en/headless.md) | A/M | Versiones probadas y acordadas al conectar; lo desconocido no cuenta como éxito | Respuestas ilegibles | C10, C21, C27 |
| 12 | Una máquina o un disco siguen cobrándose sin trabajar, o esperan datos | M/A | Hora de fin del proveedor, barrido y «Detener todo lo alquilado» (sección 13.5); datos en el almacén antes de encender | Recurso con etiqueta y sin trabajo vivo | E4, C28, C31, C36 |
| 13 | La factura supera lo calculado. Hoy un gasto sin precio se da por correcto (`src-tauri/src/persistence/budgets.rs:86`) | M/M | Sin precio no se alquila; margen del 10 %; saldo prepagado sin recarga automática; hasta C28, Actions en un repositorio privado solo con un corte de gasto en GitHub | Diferencia mayor del 10 % | C7, C28 |
| 14 | Una dependencia que se ejecuta al compilar lee las sesiones de los CLI | M/A | Cuentas del sistema distintas para compilar y para los agentes (decisión D26) | Las dos tareas en la misma cuenta | C11, C21 |
| 15 | Un texto engaña a un agente, que con terminal puede hacer todo lo que permita su cuenta | M/A | Sin claves de gasto en esa cuenta; a través de Aether, límites vacíos por defecto (sección 12.8) | Peticiones ajenas a su encargo | C22, C39 |
| 16 | `claude -p` ejecuta los hooks y servidores MCP del proyecto [aunque nunca se haya confiado en la carpeta](https://code.claude.com/docs/en/headless.md) | M/A | Turnos autónomos solo en proyectos autorizados; aviso si cambia esa configuración | Hooks nuevos sin aprobar | C21, C23 |
| 17 | Código o datos privados llegan a quien no deben: proveedor del modelo, mercado de terceros o repositorio público, donde publicar no tiene vuelta atrás | M/A | Clase de datos por proyecto; rama temporal con permiso propio | Envíos rechazados | C12, C17 |
| 18 | Un servidor comprometido expone lo que guarda o devuelve un resultado manipulado | B/A | Clave restringida, cuarentena; lo que se publica se reconstruye en una máquina de confianza (sección 12.11) | Huella del servidor cambiada | C11, C13 |
| 19 | Un proveedor limita tu cuenta (sección 16.2) | M/A | Aether no copia sesiones; cada suscripción trabaja sin supervisión en una sola máquina (P29) | Avisos o cierres de sesión | E1, C21, C23 |
| 20 | Una persona no puede mantener tantos CLI, sistemas y proveedores | A/A | Solo Linux x64 al principio; máximo tres adaptadores de alquiler | Más horas en cambios ajenos que en producto | Cada fase |
| 21 | El alcance crece, o se construye algo que ya existe | A/A | Cada unidad cita un uso real; probar antes lo que existe (sección 20.3); sin un entrenamiento real no se programa la GPU | La fase 2 supera 25.900 líneas, su máximo estimado | E3 y cada fase |

### 22.2 Costes ocultos

**Lo que pagarás aunque no alquiles nada** (precios del 27-12-2026, sin impuestos; disco y red, en la sección 13):

| Concepto | Importe | De qué depende |
|---|---|---|
| Equipo propio encendido | Vatios × 0,73 = kWh al mes; con 60 W, unos 44 kWh | Tu tarifa. Aether no mide la electricidad |
| Servidor alquilado por meses, de 16 GB, para compilar Aether | [59,49 EUR en Hetzner](https://www.hetzner.com/cloud/regular-performance/); unos 111 USD en Google con [`e2-standard-4`](https://cloud.google.com/products/compute/pricing/general-purpose), disco de 100 GiB e IPv4 | Solo para agentes bastan 4 GB: unos 31 USD en Google con `e2-medium` y 30 GiB |
| Validar una unidad en GitHub | 0 en un repositorio público. En uno privado, unos 1,21 USD por validación en los dos sistemas: de 94 a 157 USD para las 26 unidades de la primera versión, con 3 a 5 validaciones cada una (estimación que E0 corregirá) | El plan gratuito [incluye 12 USD al mes](https://docs.github.com/en/billing/reference/product-usage-included) |
| Suscripciones y claves de los modelos | Las que ya pagas | Más máquinas no dan más cuota |
| Crédito de Cloud pendiente, agotado, vencido o no aplicable | Hasta el bruto de la ejecución y los residuos que sigan cobrando | Separar saldo, reserva y cargo final. Sin cobertura confirmada, no usar el descuento para decidir |
| Saldo prepagado de Hugging Face o RunPod | Lo que cargues | El primero [caduca](https://huggingface.co/docs/hub/billing) y el segundo [no se devuelve](https://docs.runpod.io/accounts-billing/billing.md) |

El coste mensual de cada máquina fija figura en su ficha y en `/gasto`; «0 USD adicionales» solo vale si el trabajo no amplía el gasto. El coste de la fase 0 está en T23.

Lo que sigue cobrándose con todo apagado está en la sección 13.7. Otros costes no se ven de antemano:

- **Administrar servidores:** actualizarlos, vigilar el disco y rotar claves. Aether avisa; no lo hace.
- **Arrancar en frío:** una máquina nueva tarda en ser útil, y ese tiempo se paga.
- **Atención:** demasiadas tarjetas se aceptan sin leer; por eso se aprueba un plan con límites y no cada paso.

### 22.3 Puntos únicos de fallo

La lista y su mitigación están en la sección 14.9. No se propone un relevo automático: con la red cortada podría dejar dos equipos al mando.

### 22.4 Cómo se usa esta lista

Las señales se revisan al cerrar cada fase. Un riesgo de impacto alto con su prueba pendiente detiene las unidades que dependen de él. Qué prueba abre cada fase está en la sección 26.

[Volver al índice](#indice)

---

<a id="s23"></a>

## 23. Estrategia de pruebas y validación

**Propuesta, no informe de resultados.** Antes de escribir el producto hay seis pruebas de viabilidad (E0–E5). Durante el desarrollo, separar pruebas reproducibles de la integración real con cada destino. Ni una prueba simulada ni una receta que escribió el propio agente bastan para autorizar una integración.

### 23.1 Dónde se ejecuta cada cosa

| Lugar | Qué se permite dentro del plan | Qué falta antes de ejecutarlo |
|---|---|---|
| PC de trabajo | Edición, lectura del diff y `git diff --check` | Para cualquier prueba o compilación local hace falta una petición expresa y concreta (`AGENTS.md:9-11`) |
| Máquina de validación | Batería completa y binarios de entrega para el candidato exacto (`docs/development.md:27-28`) | Asignación explícita; confirmar que están los commits y el historial de `develop`. Registrar sistemas ausentes |
| GitHub Actions | E0 o validación de un SHA exacto por C1 | Repositorio, referencia, identidad, acciones permitidas y presupuesto. Publicar una rama o artefacto requiere permiso propio |
| Máquina propia o proveedor | Solo los pasos acordados de T23 | Destino, operación, sesión, datos que salen, coste y limpieza. No asumir permiso por disponer de acceso |

Una rama trabajada en el PC se entrega con validación externa pendiente. La única candidata a integrar es la revisión exacta que supere los controles exigidos; si cambia la base se repiten. La autorización de integración sigue siendo independiente.

### 23.2 Niveles de prueba

| Nivel | Qué comprueba | Cómo |
|---|---|---|
| 1. Funciones puras | `decide()` (la función que elige el paso siguiente), recetas, colocación, ventana de dinero, clases de fallo | Tablas de casos y propiedades: el orden de entrada no cambia la máquina elegida; un salto del reloj no crea un intento nuevo |
| 2. Contrato | Los formatos de la sección 6 | Ejemplos versionados comunes (sección 23.5) |
| 3. Proceso | El supervisor de cada intento, `aether-node exec`, con programas de prueba | Se termina a la fuerza el supervisor, el programa o un proceso hijo en cada estado |
| 4. Enlace | El canal de órdenes, `aether-node serve`, por SSH | Contenedor con `sshd` real: retardo, pérdida, reloj desfasado, versiones distintas y una clave restringida que rechaza toda orden fuera de su lista (sección 12.3) |
| 5. Sistema | Unidades de systemd y su límite de duración, reinicio, disco lleno | Máquina virtual con systemd |
| 6. Dinero | Reservas, apagados y máquinas olvidadas | Proveedor falso |

Los niveles 1 a 3 se ejecutan en cada cambio, fuera del PC; el 6 se añade con las unidades de la fase 5. Los niveles 4 y 5 se ejecutan al cerrar cada unidad que toque el enlace o el nodo. Los niveles 1 y 2 corren en Linux y en Windows; los niveles 3 a 5, contra una máquina Linux, porque no habrá supervisor en Windows hasta la fase 8. Lo que depende de terceros solo lo comprueban E0 a E5 y la puerta de salida de cada fase. Está sin confirmar que las máquinas de GitHub permitan unidades de usuario de systemd; hasta comprobarlo, el nivel 5 se ejecuta en la máquina de validación.

Una prueba de arquitectura acompaña al nivel 1: falla si `decide()` nombra un programa, un proveedor o una herramienta concretos.

Los once casos que bloqueaban la entrega en 2.2 (anexo B.3) son pruebas obligatorias de la unidad que los cubre. Los que no aparecen en 23.4 se prueban con la máquina falsa: dos proyectos con el mismo nombre no comparten permisos, copia ni resultados; una receta por módulo respeta su `cwd`; un CLI instalado solo en la máquina remota se ofrece allí; y un commit con recibo correcto de Linux y fallido de Windows no se da por validado.

### 23.3 Máquina falsa y proveedor falso

Mismo contrato que los destinos reales, reloj controlable y disco que sobreviva al cierre del proceso. El doble permite perder una respuesta después de crear un recurso, cambiar la identidad del disco y hacer fallar almacenamiento, cuota o red por separado. T23.9 indica qué operaciones y observaciones se exigen. No reemplaza la prueba de que el proveedor cumple su garantía.

### 23.4 Matriz de cortes

Cortar antes y después de cada escritura y efecto relevante de T23.8. Reabrir sin limpiar el estado, repetir la petición y observar tanto la pantalla como los procesos, archivos, recibos y reservas. Debe haber una sola decisión vigente por ejecución y ningún segundo cobro por volver a consultar. Incluir reinicio del responsable sin PC, vencimiento con salidas pendientes y un recibo tardío. La incertidumbre no permite inferir un éxito ni iniciar otro intento.

### 23.5 Ejemplos de contrato compartidos

T6.10 fija los ejemplos que deben compartir cliente y nodo. Para cada operación se contrastan entrada, respuesta, error, estado que persiste y resultado de repetirla. Cubrir claves desconocidas, versiones anteriores, capacidades opcionales ausentes, permiso agotado y cancelación antes de lanzar. Los ejemplos ilustrativos con puntos suspensivos no son datos de prueba: usar identificadores y huellas completos al convertirlos en casos ejecutables.

### 23.6 Regresión frente a lo que funciona hoy

| Riesgo | Evidencia necesaria |
|---|---|
| Confundir una regresión con un fallo previo | Fijar base, receta, entorno y sistema. Comparar los fallos por nombre; un fallo previo sigue siendo fallo y se informa. Sin una base comparable no se etiqueta como previo. Para validar una entrega deben pasar los controles exigidos |
| Cambiar el camino local | Repetir entrega, pregunta, límite, cierre y reconexión con host local y doble. Una noche o cadena iniciada antes de actualizar la termina una sola vez su motor original |
| Perder datos al volver atrás | La versión anterior muestra el historial de `radar_memory.db`; comprobar por separado compatibilidad de lectura y escritura de `runs.db` según T7 |
| Añadir coste al PC o ruido al usuario sin máquinas | Comparar con la misma base con 0 y 20 destinos simulados (24.1). Sin Compute configurado no hay sondeo, procesos, ventanas ni preguntas nuevas |
| Aceptar evidencia ajena | Un informe con otro SHA, sistema, origen, receta o artefacto no habilita integración. Separar las pruebas del cambio de las del candidato integrado |

### 23.7 Pruebas reales que necesitan tu permiso

| Prueba | Qué decisión informa | Detalle |
|---|---|---|
| E0 · GitHub | ¿Se puede validar y recuperar el ejecutable sin servidor? Distinguir el SHA de origen del candidato combinado por el piloto | T23.2 |
| E1 · Cinco CLI | ¿Cuáles reciben el encargo, conservan sesión y dejan resultado con el PC apagado? | T23.3 |
| E2 · Compilación en servidor | ¿Cabe en una VM pequeña? ¿Cuánto cuesta liberarla y qué crédito se aplicó realmente? Separar caché fría y caliente | [Piloto](#piloto-google) y T23.4 |
| E3 · Dos semanas | ¿Qué faltó usando las herramientas existentes? Si nada, no construir el sistema distribuido | T23.5 |
| E4 · Google | ¿Qué queda cobrando después de detener, borrar o perder el contacto? | T23.6 |
| E5 · Referencia local | ¿Cuánto cuesta hoy el uso sin Compute? Si no se autoriza, registrar «sin medida», no una mejora | T23.7 |

Costes y permisos separados en T23.1; pruebas adicionales de cada unidad en T23.10. Ninguna prueba queda autorizada al aprobar el documento.

[Volver al índice](#indice)

---

<a id="s24"></a>

## 24. Métricas de rendimiento y criterios de éxito

Hoy hay pocas medidas y varias son de una sola toma, por lo que la prueba E5 (medidas base del PC) debe hacerse antes de prometer ninguna mejora. El éxito no se mide por compilar más rápido, sino por liberar el PC, no perder trabajo y no dejar nada cobrando. Todos los objetivos de esta sección son propuestas y cada uno indica cómo se comprueba. Las pruebas E0 a E5 están en la sección 23.7 y las unidades C1 a C43, en la 26.

### 24.1 Presupuesto para quien tiene un solo PC

Estos límites se aplican sin máquinas dadas de alta. Son presupuestos de diseño, no medidas sobre la rama de entrega. Las cifras heredadas preceden a cambios de rendimiento en la TUI: hay que volver a medir la misma base y el mismo escenario antes de comparar. Superar un límite impide publicar la versión.

| Métrica | Hoy | Límite | Cómo se mide |
|---|---|---|---|
| Procesos | Interfaz, host y observador | 0 más, también durante una ejecución: el trabajo local en Windows sigue el camino actual y el supervisor nuevo solo corre en máquinas Linux | Contar antes, durante y 10 min después |
| Memoria | Host 77 MB y observador 209 MB privados (una toma, 27-12-2026); interfaz sin dato | +5 MB en la interfaz | Diferencia tras 10 min, cinco repeticiones |
| Arranque | Sin dato | +20 ms y 0 conexiones | Mediana de 20 arranques con la red bloqueada |
| Preguntas y archivos nuevos | — | 0; `runs.db` aparece con la primera ejecución | Comparar `--setup` y la carpeta de datos |
| Base actual | 37 MB más 4 MB de registro de escritura (una toma) | 0 tablas nuevas | Comparar el esquema |
| Ejecutable | 35,5 MB | +1,5 MB | Tamaño del binario final |
| Bajar y subir en la lista, 5.000 sucesos | 16,7 ms de mediana y 24,0 de p95 (el 95 % de las mediciones queda por debajo) | Sin empeorar más que la diferencia entre dos series iguales | Mediciones de `src-tauri/src/tui/perf.rs`, con 0 y 20 máquinas simuladas |
| Escribir en el chat | 11,4 ms y 19,4 | Igual que la anterior | Igual que la anterior |
| Dibujar sin cambios | 9,0 ms y 13,1 | Igual que la anterior | Igual que la anterior |

Las tres últimas filas proceden de `docs/perf/general-9afa17.md:23-25`, con cinco agentes, en una máquina Windows y con perfil de depuración. No son cifras de la versión final. Las demás son lecturas únicas del diseño previo.

### 24.2 Compilar y probar

| Métrica | Hoy | Objetivo | Cómo se mide |
|---|---|---|---|
| Batería completa | Unos 2.512 s, deducidos de fechas de archivos; esa ejecución acabó con 19 pruebas fallidas. El límite es 2.700 s (`.aether/project.json:10`) | 0 cortes por reloj mientras haya avance; se separan inactividad y tope total | Recibo, por fases |
| Compilación final | 281 y 343 s, deducidos igual (sección 17.8) | Sin objetivo de velocidad hasta E2 (compilar a mano en un servidor) | Recibo, por fases |
| Sobrecoste de compilar fuera | Sin dato | 30 s como máximo entre enviar, comprobar y traer, con la copia preparada y un cambio menor de 5 MB | Suma de fases del recibo |
| Bytes enviados por cambio | 0,24 MB la última integración; 54 MB toda la historia | Solo los objetos que faltan | Tamaño del paquete Git |
| Espera del turno | 3.592 s en una ocasión | 0 s si hay una máquina apta libre | `run_stats` |
| Memoria del PC durante una compilación | Sin dato; dos simultáneas se interrumpieron en un equipo de 16 GB | +50 MB con la compilación fuera | Muestreo antes y durante |
| Disco de compilación | 97,8 GiB en dos días | Libres 10 GiB o el 10 %, lo mayor; dos copias preparadas por proyecto | Datos de disco de cada máquina y recibos |
| Fallos de red, memoria o disco presentados como error del código | Sin dato | 0 en la batería con fallos provocados | Nivel 3 de la sección 23.2 |
| Estimación de duración | No existe | Error menor del 25 % en la mitad de los casos, con tres o más ejecuciones comparables (sección 9.8) | Comparar tarjeta y recibo |

No se fija que «fuera» deba ser más rápido. La biblioteca principal se analiza casi en serie, de modo que más núcleos ayudan poco, y la ganancia segura es no ocupar el PC.

### 24.3 Fiabilidad, agentes y dinero

| Métrica | Hoy | Objetivo | Cómo se mide |
|---|---|---|---|
| Intentos vigentes de una misma ejecución | No aplica | Como máximo 1 en toda la matriz de cortes | Sección 23.4 |
| Trabajos mostrados como terminados sin recibo | No aplica | 0 | Igual que la anterior |
| Misiones locales sin registro tras un corte | Posible: se guardan después de lanzar (`src-tauri/src/aether/dispatch/tools.rs:1031-1034`) | 0 | Cortar justo después de lanzar |
| Estado correcto al reabrir Aether | Sin dato | En 5 s para tres máquinas accesibles | Prueba de enlace |
| Tecla a pantalla en una terminal remota | Sin dato | Retardo de la red más 25 ms en p95 | Retardo añadido de 50, 100 y 200 ms |
| Coste del nodo en la máquina remota | No aplica | 0 procesos persistentes sin trabajos, planes, horarios ni conexión; con un trabajo, 0,5 % de un núcleo y 10 MB como máximo (sección 9.9) | Medición de una hora en cada caso |
| Reservas por encima del tope | 0 en una prueba aislada, con ocho procesos y 200 peticiones (sección 7.2) | 0 | Proveedor falso |
| Máquinas alquiladas sin dueño | No aplica | 0 una hora después de su hora de fin | Barrido por etiqueta |
| Diferencia entre gasto calculado y factura | No aplica | Menos del 10 % en diez máquinas pequeñas | Conciliación en la fase 5 |
| Trabajo perdido al caer un entrenamiento | No aplica | Como máximo un intervalo entre puntos de control | Fase 6, corte provocado |

### 24.4 Cuándo se considera un éxito

Las fases 1 a 4 se dan por buenas si, durante un mes de uso real:

1. Al menos el 80 % de las baterías completas de tus proyectos se ejecuta fuera del PC. En el repositorio de Aether deben ser todas, salvo las que pidas de forma expresa (`AGENTS.md:9-11`).
2. Al menos cinco trabajos terminan con el PC apagado y ninguno se pierde ni se repite.
3. Ningún trabajo remoto obliga a copiar archivos o buscar procesos a mano.
4. El tiempo dedicado a mantener servidores y adaptadores es menor que el ahorrado.

Las fases 5 a 7 tienen un criterio propio en su puerta de salida (sección 26).

### 24.5 Criterios para recortar o abandonar

| Señal | Cuándo se comprueba | Decisión |
|---|---|---|
| Una tarea no puede entregarse, terminar y dejar su resultado con el PC desconectado, ni siquiera como servicio del usuario | E1 (los cinco CLI en un servidor) | Se detienen los agentes remotos y se revisa el motivo; no invalida por sí solo compilar en Actions |
| La sesión de un CLI no dura 48 horas en el servidor | E1 | Ese CLI no se ofrece en remoto, o solo con clave de API (sección 16.5). Si les ocurre a todos, las fases 3 y 4 no empiezan y se replantean; la fase 2 sigue siendo válida |
| Dos semanas de uso real quedan cubiertas con `ssh` y GitHub Actions | E3 (uso real de `ssh`) | Solo se construye la fase 1 |
| No se puede asegurar un máximo de un intento vigente tras un corte | Fin de C10 (canal SSH) | Se bloquean los destinos dependientes de ese canal. El tramo 2A no usa SSH y se evalúa por separado |
| Una fase exige traer al PC credenciales de CLI remotos o replicar una base entre máquinas | En cualquier diseño | La función se descarta |
| La fase 2 supera 25.900 líneas, el máximo estimado | Al revisar cada unidad | Se para y se revisa el alcance antes de seguir |
| Una unidad nueva no tiene un uso real que la pida | Antes de empezarla | No se empieza, o sustituye a otra |
| El gasto real supera al calculado en más del 10 % | Fase 5 | Se suspende el alquiler hasta explicar la diferencia |
| En una semana, más de una corrección automática cambia código por un fallo de infraestructura | Fases 2 y 7 | Se desactiva la corrección automática |
| Adaptar un proveedor o un CLI a cambios ajenos cuesta más horas que el producto en un trimestre | Cada trimestre | Se retira ese adaptador |

[Volver al índice](#indice)

---

<a id="s25"></a>

## 25. Ejemplos completos de flujos de ejecución

Los nueve ejemplos siguen el mismo recorrido: una receta describe el trabajo, una tarjeta lo autoriza, un intento lo ejecuta en una máquina y un recibo demuestra cómo terminó. Los tres primeros, el noveno y parte del octavo caben en la primera versión funcional (fases 1 a 4); los demás necesitan las fases 5 a 7. Nada de esto existe todavía, salvo lo que se cita del código actual.

`taller` es un servidor Linux propio, siempre encendido, con tres cuentas del sistema: `taller` compila y no guarda sesiones ni secretos, `taller-agentes` tiene las sesiones de los CLI y `taller-planes` continúa los planes con sus propias claves. Los códigos con la letra C son unidades de la sección 26. Nombres, tamaños y velocidades son ilustrativos; los precios, del 27-12-2026. Los pasos, recetas y cálculos completos están en T25.

### 25.1 Ejecutable de Windows con GitHub Actions

**Tramo 2A (C7, GitHub Actions; C8, `/compilar`).** Es el primer resultado útil y no exige servidor. La petición es «compila esta rama y tráeme el ejecutable de Windows».

Aether descarta las máquinas Linux, porque un `.exe` solo se da por probado en Windows, y también el PC, que en este repositorio solo puede editar (`AGENTS.md:9`). Queda GitHub. El commit debe estar ya publicado, como exige el piloto actual (`src-tauri/src/aether/cloud/github.rs:150-157`). La tarjeta muestra commit, duración, coste máximo y archivos que volverán. GitHub prueba y compila; Aether descarga solo lo aprobado y comprueba las huellas.

Los cambios sin confirmar llegan en el tramo 2B (C17), con una rama temporal y solo en un repositorio privado (pregunta P11).

**Coste.** Gratuito en un repositorio público; en uno privado, al menos 0,76 USD por vez, a [0,010 USD por minuto](https://docs.github.com/en/billing/reference/actions-runner-pricing), y el plan gratuito incluye [12 USD al mes](https://docs.github.com/en/billing/concepts/product-billing/github-actions): unas 15 ejecuciones. Hasta que exista el control de gasto (C28), Aether solo lo usará ahí sin método de pago o con un presupuesto de GitHub que detenga el uso. La prueba E0 dirá si la compilación cabe en esa máquina.

**Qué se ve:** «Ejecutable listo: compilado y probado en Windows, commit 156275c · sin firmar · [Abrir carpeta]». Aether no lo ejecuta.

**Si falla:** un error del código vuelve al agente que lo escribió. Si GitHub no contesta al lanzar, aparece «Envío sin confirmar en GitHub Actions» y se busca el trabajo antes de enviar otro.

### 25.2 Compilar y probar en un servidor propio, con cambios sin confirmar

**Tramo 2B (C13, código de ida y vuelta; C16, elección de máquina).** Codex trabaja en una misión y tiene cambios sin confirmar. La persona escribe `/compilar` y la tarjeta propone `taller`, la máquina habitual del proyecto.

Aether crea una instantánea, un commit privado con esos cambios, sin tocar los archivos de Codex, y la envía por SSH. La primera vez viaja todo el historial; la tarjeta lo dice. `taller` prueba y compila en la carpeta que conserva entre ejecuciones, y el PC trae el ejecutable de Linux. Una instantánea sirve para probar, no para publicar.

Si las pruebas fallan, el error se muestra enseguida, marcado «comprobando si ya fallaba». Aether busca el recibo del commit base; si no lo hay, repite solo las pruebas fallidas, en limpio y en la base.

| Resultado | Qué ocurre |
|---|---|
| Pasan al repetirlas | «Correcto al repetir en copia limpia». No se corrige nada |
| Todas fallaban ya en la base | «Ya fallaba antes de tus cambios». Codex no recibe nada |
| Alguna es nueva | Codex recibe solo las nuevas y un extracto del registro |

Se permiten dos correcciones (propuesta), igual que el tope nocturno actual (`src-tauri/src/aether/workbench/night.rs:267-280`). Un fallo de la máquina, la red o el disco nunca se envía a Codex.

**Integrar** lo decide la persona. Antes, Aether compara los archivos del resultado con los que siguen sin confirmar. Donde el PC solo puede usar Git, `/merge` exige un recibo válido de ese mismo commit, emitido por una máquina autorizada; el de una instantánea no basta.

**Qué se ve:** «Compilado y probado en taller · ejecutable de Linux listo» o «2 pruebas nuevas fallan; otras 3 ya fallaban · enviado a Codex (1 de 2)».

### 25.3 Tres agentes trabajando y el PC apagado

**Fase 4 (C23, agente remoto; C24, entrega del plan).** Codex, Claude Code y Antigravity tienen una tarea cada uno en `taller-agentes`. Antigravity solo estará si la prueba E1 demuestra que conserva su sesión sin escritorio (pregunta P29).

La persona escribe `/ausencia`. Aether enumera qué seguirá y qué se detendrá, y ofrece llevar al servidor los agentes locales (C25). Al aprobar, entrega el plan a `taller-planes`. Solo cuando esa cuenta confirma que lo guardó en disco aparece «Ya puedes apagar este PC».

- **Codex termina.** Entrega un commit y las pruebas que ejecutó él mismo. La comprobación independiente se pide al volver; encadenarla sin el PC llega con los guiones de la fase 7 (C39).
- **Claude Code pregunta** si conserva una columna antigua. Sale un aviso con una frase fija, sin contenido del proyecto. En una máquina propia, el agente espera sin límite mientras nadie necesite su memoria.
- **Antigravity falla.** Si agota su cuota, espera a la renovación sin cambiar de cuenta. Si su proceso muere, sus archivos se conservan y no se repite solo.

**Qué se ve al volver:** «1 entregado, pendiente de comprobar · 1 espera tu respuesta · 1 se interrumpió a las 03:12, con 4 archivos cambiados», con las acciones **Ver cambios**, **Responder** y **Reanudar**. No se ha integrado nada. `taller-planes` sigue dirigiendo esos trabajos hasta que terminen y el PC actúa a través de ella.

**Si falla la entrega:** el PC muestra «Entrega sin confirmar en taller-planes» y no decide nada sobre esos trabajos hasta conocer la respuesta.

### 25.4 Entrenamiento nocturno con tope de 10 USD

**Fase 6.** «Entrena este modelo durante la noche con una GPU de al menos 24 GB, guarda cada 15 minutos, no gastes más de 10 dólares, conserva el modelo, apaga la máquina y avísame».

**Primera opción: Google (C31, C35, C32–C34).** ¿Los 10 USD son un límite de lo que Aether puede autorizar o exiges que la factura nunca lo supere? En el segundo caso se descarta Google si no ofrece el bloqueo. En el primero, se compara una GPU disponible con la memoria pedida, se comprueba el almacén privado y se reserva el bruto, aunque se espere cubrirlo con créditos. Si falla la prueba corta, se detiene la VM; si el punto de control no se ha copiado, no se borra el único disco. [Coste y recorrido](#t25).

**Alternativa opcional: Hugging Face Jobs (C29).** Si se prefiere un ejecutor que gestione el contenedor, el ejemplo siguiente muestra cómo cambia la cuenta. No se puede pagar con el crédito de Google.

Aether muestra las ofertas y la persona elige la [L4, a 0,80 USD por hora](https://huggingface.co/docs/hub/jobs-pricing). La A10G cuesta 1,00: solo compensa si es más de 1,25 veces más rápida con ese programa, y aún no se ha medido. RunPod tiene ofertas más baratas, pero exige construir otro adaptador (C37); T25.4 compara las cinco opciones por lo que costaría terminar.

1. **Aprobar.** La tarjeta reserva 9,02 USD: 10 horas, la prueba corta y un 10 % de margen.
2. **Prueba corta.** Quince minutos como máximo para comprobar GPU, memoria, guardado y reanudación, y medir la velocidad. Si el resto no cabe en la reserva, Aether para y pregunta.
3. **Entrenar.** Cada 15 minutos se guarda un punto de control en el espacio privado de Hugging Face, sin coste hasta [100 GB](https://huggingface.co/docs/hub/storage-limits). El programa debe colaborar; Aether aporta un ayudante opcional.
4. **Cerrar.** Se exporta el modelo, se comprueba su huella, se confirma que el trabajo terminó y `taller-planes` avisa.

**Qué se ve:** «Entrenamiento terminado · eval_loss 1,31 · modelo guardado y comprobado · 6,60 USD calculados de 10».

**Si falla:** al acercarse la hora de fin, guarda, exporta el mejor punto y avisa. Una pérdida `nan` detiene el gasto. El corte lo aplica Hugging Face, aunque el PC y `taller` estén apagados; en ese caso, el aviso llega al abrir Aether.

### 25.5 Se pierde la máquina y se reanuda en otra GPU

**Fase 6, solo si se construye C37 (RunPod).** Un entrenamiento con tope de 10 USD debe acabar antes de las 09:00. El PC está apagado y dirige `taller-planes`. La persona ha permitido alquilar una sustituta, algo desactivado por defecto (pregunta P8).

A las 02:52 la RTX 4090 deja de responder. No se ordena borrarla. En este ejemplo RunPod confirma la pérdida del recurso y el almacén permite comprobar que no llegó un recibo. El último punto comprobado es de las 02:40. Tras registrar la interrupción y descontar 4,67 USD, se elige una A40 de 48 GB. Se estiman 3,53 USD hasta las 09:00. Con almacenamiento y margen se reservan en total 9,43 USD: cambiar de máquina no renueva el presupuesto. Sin confirmación, el trabajo seguiría en duda.

Si el primer paso registrado no es posterior al guardado, el programa ignoró el punto y Aether lo detiene antes de pagar dos veces lo mismo.

**Qué se ve:** «Reanudado desde las 02:40: se perdieron 12 min» y, en el detalle, «otra GPU; continuación equivalente, no idéntica».

**Si falla:** un punto dañado lleva al anterior. Sin GPU compatible, dinero o permiso para sustituir, la ejecución espera con el punto conservado.

### 25.6 Veinte experimentos comparados

**Fase 6 para lanzarlos y compararlos (C26, C33 y el destino elegido); fase 7 para encadenarlo todo con un guion (C39).** El ejemplo con C29 es alternativo: el presupuesto de Google no se transfiere al cambiar de nube.

1. Claude prepara el script y una prueba sin GPU comprueba que funciona. Hasta aquí no se alquila nada.
2. La persona revisa los cambios y aprueba una sola tarjeta para los 20 experimentos, de cuatro en cuatro, con 1,75 USD como máximo cada uno.
3. Una tabla muestra configuración, métrica, tiempo y coste. El criterio de elección se fija antes de lanzar y no lo decide un modelo.
4. El elegido se evalúa con datos que los experimentos no usaron. Vuelve el informe; el modelo queda en el almacén.

El máximo es de 37 USD y dura hasta 8 horas y 20 minutos, sin contar esperas. Supera los topes iniciales: antes hay que subir a mano los de dinero y los alquileres simultáneos, de uno a cuatro.

**Si falla:** con 17 correctos de 20 se compara con 17 y se nombran los que faltan; con menos de 10 no se elige ninguno. Si los primeros están muy cerca, Aether propone repetirlos con otras semillas.

Un formato declarativo (C41 y C42) solo se construirá si el guion resulta insuficiente. T25.6 contiene ambos.

### 25.7 Procesar 100 GB fuera y traer solo el informe

**Mover los datos antes de alquilar.** En Google, C31 permite la copia básica y C35–C36 añaden reanudación y catálogo. El cálculo siguiente usa la alternativa de Hugging Face (C29). Son 41.233 archivos en el PC, unos 62 GB comprimidos, con 20 Mbps de subida.

Un agente escribe el programa sin leer los datos y lo prueba con el 1 % de los archivos. Después Aether compara: 1,4 horas en el PC; fuera, unas 8 horas de subida y 2 de proceso, por menos de 0,10 USD. **Recomienda el PC** y lo explica.

Si la persona prefiere hacerlo fuera, los datos se suben antes de encender nada y una interrupción no obliga a empezar de cero. Solo vuelven el informe y un resumen, de 50 MB como máximo. El PC debe seguir encendido durante la subida, no durante el proceso.

Aether se niega si los datos son `restricted`, si falta permiso para ese destino o si no se conoce el precio.

### 25.8 Máquinas propias primero, alquiler solo si hace falta

**Fase 2 para usar equipos propios (C16); fase 5 para proponer un alquiler (C30, colocación completa).** La preferencia se guarda una vez, en `compute.json`.

| Situación | Decisión |
|---|---|
| `taller` cumple y está libre | Se ejecuta allí |
| Está ocupado | Espera su turno allí |
| La espera supera 30 minutos (P7) | Tarjeta: esperar gratis o alquilar, con importe máximo y hora de fin |
| Ningún equipo propio cumple | Se dice qué falta y se muestran ofertas |
| `taller` no responde | «Sin contacto desde las 14:20». Lo enviado no se duplica en otro sitio |

Cambiar a una máquina de pago nunca es silencioso. Si el trabajo ya esperaba en la cola de `taller`, Aether lo retira antes de lanzarlo en otra.

### 25.9 Un solo PC después de actualizar Aether

**Fase 1 y tramo 2A.** La persona actualiza y sigue como antes, sin asistentes, cuentas, preguntas ni procesos nuevos.

La fase 1 solo cambia lo interno: la misión se guarda antes de lanzarse e integrar es más seguro. Desde el tramo 2A, la primera misión o compilación crea `runs.db` y guarda duración y memoria máxima. El límite es de 20 ms más al abrir y 5 MB más de memoria, por comprobar con la prueba E5.

Si se cierra Aether a mitad de una compilación local, esta termina con el chat, como hoy (`src-tauri/src/aether/processes.rs:127-134`), y se muestra «Se interrumpió a las 18:40». Los agentes siguen en su host (`docs/terminal-host.md:3`).

Se puede volver a la versión anterior: `project.json` y `radar_memory.db` no cambian y `runs.db` sirve mientras sea compatible. Si `runs.db` no se puede abrir, Aether lo dice y no lanza trabajos con seguimiento; el chat y los agentes abiertos continúan.

[Volver al índice](#indice)

---

<a id="s26"></a>

## 26. Roadmap de implementación por fases

El primer resultado útil llega pronto: ocho unidades de trabajo bastan para pedir `/compilar` y recibir el ejecutable de GitHub Actions, sin servidor. La primera versión funcional, con agentes que siguen con el PC apagado, son las fases 1 a 4: 26 unidades. Cada fase deja algo utilizable y permite parar sin perder lo hecho.

**Cómo leer las cifras en 3.1.** La tabla conserva las 43 unidades y estimaciones del diseño de 3.0 para poder compararlo. Los identificadores indican responsabilidades, no el orden de construcción. C29 y C37 son opcionales. Hay que volver a estimar C27, C28, C31 y C35 antes de comprometer un calendario: el control de asignaciones y el almacenamiento de Google no estaban incluidos con este alcance.

### 26.1 Resumen

| Fase | Qué puedes hacer al terminar | Unidades | Líneas (estimación) |
|---|---|---|---|
| 0. Pruebas | Saber si el sistema es viable y si hace falta | E0–E5 | 0 |
| 1. Base local | Validar en GitHub y no perder misiones ni archivos | 4 | 800–3.800 |
| 2A. Compilar en GitHub | Pedir `/compilar` y seguir usando el PC | 4 | 2.700–8.500 |
| 2B. Compilar en tus máquinas | Lo mismo en equipos propios, también con cambios sin confirmar | 9 | 5.400–17.400 |
| 3. Ver y manejar agentes | Dirigir desde el PC agentes de otra máquina | 4 | 2.700–8.500 |
| 4. Lanzar allí y apagar | Dejar agentes, series y horarios en marcha con el PC apagado | 5 | 4.200–12.500 |
| 5. Alquilar | Usar máquinas de pago con tope de gasto | 5 | 3.100–10.000 |
| 6. Datos y GPU | Entrenar fuera, cortar y reanudar | 7 | 3.500–11.900 |
| 7. Automatización | Un agente o un guion encadena trabajos dentro de tus límites | 5 | 3.100–10.000 |
| 8. Amplitud | Lo que un caso real haya pedido | Según condición | Sin estimar |

**Tamaños.** S, hasta 400 líneas; M, 400–1.500; L, 1.500–4.000. Incluyen pruebas y documentación, sin contar el código que se borra. Para comprobarlos, la columna «Comparable» cita un módulo actual parecido, con sus líneas. Las rutas son relativas a `src-tauri/src/`; `worktrees/` es `crates/aether-worktrees/src/`, y «con pruebas» suma su archivo de pruebas.

**Reglas comunes.** Cada unidad se entrega en su rama con sus pruebas, y se valida en Windows y Linux fuera del PC. No puede añadir fallos a la lista conocida (sección 23.6) ni superar los límites de la sección 24.1. El commit validado avanza `develop`, con tu autorización; `main` no se toca. Los archivos y las demás pruebas de cada unidad están en T23.10.

### 26.2 Primera versión funcional: fases 1 a 4

Son 26 unidades y entre 15.800 y 50.700 líneas (estimación). La revisión del plan adelantó el primer resultado útil y a la vez subió el tamaño, que antes era de 13.900 a 44.000: el canal SSH (C10), el alta y los permisos de máquinas (C11 y C12) y la entrega del plan (C24) estaban infravalorados.

| Incluye | No incluye |
|---|---|
| Máquinas Linux x64 por SSH: propias, o de nube creadas a mano | Alquiler desde Aether (fase 5) |
| Compilar en Linux y Windows con GitHub Actions; en Linux, también en tus máquinas | Máquina Windows propia, macOS |
| Los cinco CLI en modo interactivo; cuatro en autónomo | OpenCode autónomo |
| Apagar el PC con trabajos, series o agentes ya entregados | Flujos declarados de varios pasos |
| «Continuar allí» con sesión nueva, código exacto y resumen (P24) | Trasladar la conversación original |

### 26.3 Fase 0. Pruebas sin construir

Los pasos y el coste están en T23. Cada prueba pide tu autorización. Para decidir si los créditos sirven, empezar por [P4 y el piloto breve de E2](#piloto-google); no esperar a integrar el resto.

**Qué obtienes sin escribir código.** Usar desde el PC un Aether instalado en el servidor, dar tareas a sus agentes y apagar el PC. Faltarán la lista única, compilar con una orden y los avisos.

**Qué abre cada una.** E0 (validar en GitHub) abre el tramo 2A. E1 (los cinco CLI en un servidor), E2 (compilar allí) y la conclusión de E3 (dos semanas de uso real) abren el 2B. La fase 3 exige además que un CLI conserve su sesión y que falte la lista única o uses los otros tres CLI. E4 (Google) precede a C31, y E5 (medidas del PC), a C2. La fase 1 no espera a E1, E2 ni E3. La comprobación de cobertura precede a cualquier propuesta de gasto en Google. Un piloto manual de E2 no sustituye E1, E3 ni E4.

### 26.4 Fase 1. Base local

Mejora Aether aunque nunca haya otra máquina.

| Unidad | Contenido | Comparable | Aceptación |
|---|---|---|---|
| C1, S. Validación en GitHub | Flujo manual para un commit exacto: batería completa y ejecutables en Windows y Linux, 150 minutos; versión de Rust fijada (P16) | `.github/workflows/aether-cloud.yml` (139) | Devuelve por sistema el resultado, los ejecutables y las pruebas que ya fallaban |
| C2, M. Host de terminales | Aceptar un host de otra compilación si sabe lo necesario; `host.json` privado; más claves retiradas del entorno | `terminal/host.rs` (1.350) | Otro usuario no lee `host.json`; ninguna línea de órdenes contiene la clave del puente MCP |
| C3, M. Integración local | `/merge` con la comprobación de la integración por lotes; una misión por carpeta, salvo `shared_branch` | `worktrees/integrate.rs` (1.060) | Un archivo ignorado que la rama pisaría detiene `/merge`, se nombra y no cambia nada |
| C4, S. Misión guardada | Guardarla antes de lanzar; un solo dueño de la recuperación | `persistence/missions.rs` (292) | Un corte tras lanzar conserva la misión; con dos procesos, solo recupera uno |

C1 va primero porque valida todo lo demás. C3 reutiliza `nothing_overwritten_ref` (`crates/aether-worktrees/src/integrate.rs:880`) y avanza con `--ff-only --no-overwrite-ignore`. C4 corrige que la misión se guarde después de lanzar y se ignore el error (`src-tauri/src/aether/dispatch/tools.rs:1031-1034`), con una función que ya existe (`src-tauri/src/persistence/missions.rs:161`).

**Puerta de salida.** Dos semanas de uso diario (propuesta), que pueden coincidir con E3, sin perder una misión y con los límites de la sección 24.1.

**Si se para aquí.** Aether local queda más seguro y sus cambios se validan sin tu PC.

### 26.5 Fase 2. Compilar y probar fuera (prioridad)

**Tramo 2A. Con GitHub Actions, sin servidor**

| Unidad | Contenido | Comparable | Aceptación |
|---|---|---|---|
| C5, L. `aether-run` | Tipos, contrato 1 mínimo, estados, permiso, aprobación y `decide()`, que elige el paso siguiente | `worktrees/verify.rs`, `worktrees/detect.rs`, `worktrees/config.rs`, con pruebas (2.216) | Los ejemplos se leen igual en los dos sistemas; una clave desconocida en un permiso se rechaza |
| C6, M. `runs.db` | Solo las tablas que se usan; tiempos y memoria máxima, también en local | `persistence/verify_receipts.rs`, con pruebas (1.008) | Una versión anterior abre y escribe la base; `radar_memory.db` no cambia |
| C7, M. GitHub Actions | Ejecutor para commits publicados, Windows y Linux; descarga con huella | `aether/github_ci.rs`, con pruebas (645) | Perder la respuesta no lanza dos veces; el recibo de un `.exe` probado lleva `windows-x64` en `tested_on` |
| C8, M. `/compilar` | Tarjeta, lista de ejecuciones, clases de fallo y error a quien escribió el código | `tui/chat/mission_card.rs`, `aether/comparison/preview.rs` (1.158) | Con fallos previos en la base y uno nuevo, el agente recibe solo el nuevo; un disco lleno nunca pide corregir código |

Hasta que exista C28 (dinero), C7 solo se usa en un repositorio privado sin método de pago o con un presupuesto de GitHub que detenga el uso. Con C8, `/merge` en un proyecto que prohíbe compilar en el PC se admite solo con un recibo válido del mismo commit, emitido por una máquina autorizada.

**Puerta de salida.** Diez `/compilar` seguidos de Aether en Windows y Linux, sin pasos manuales ni compilar en el PC (propuesta).

**Si se para aquí.** Tu prioridad queda cubierta para commits publicados.

**Tramo 2B. Con máquinas propias**

| Unidad | Contenido | Comparable | Aceptación |
|---|---|---|---|
| C9, L. Supervisor | `aether-node exec` para Linux: límites, permiso, fin de todo el árbol de procesos, recibo y distribución | `terminal/host.rs`; `verify/exec.rs`, con pruebas (2.958) | Con el PC apagado, un permiso vencido detiene el trabajo; matar el supervisor no deja procesos |
| C10, L. Canal SSH | Enviar, consultar y reconciliar tras un corte | `terminal/protocol.rs`, `terminal/client.rs` (3.656) | Fila `start` de la matriz de cortes, 100 repeticiones |
| C11, M. Añadir una máquina | Pantalla de alta: instalar el nodo, huella, clave restringida, sonda, ficha con coste y baja | `setup/claude.rs`, `setup/agy.rs` (660) | Una huella distinta bloquea la conexión; la baja dice qué queda allí |
| C12, M. Permisos | Permisos por proyecto que aplica la máquina, secretos y `/equipos` | `persistence/autonomy.rs`, `aether/autonomy_tools.rs` (746) | La máquina rechaza un proyecto sin permiso; ningún archivo conserva un secreto |
| C13, M. Código | Ida y vuelta por Git, cambios sin confirmar y cuarentena | `verify/snapshot.rs`, con pruebas (814) | Llega idéntico a lo aprobado; si choca con un archivo tuyo sin confirmar, se nombra antes de integrar |
| C14, M. Resultados | Salidas declaradas, disco mínimo y limpieza | `aether/cloud/evidence.rs`, `persistence/verify_receipts.rs` (430) | Si falta una salida obligatoria, el trabajo falla; un nombre peligroso para Windows se rechaza |
| C15, M. Entornos | Comprobar y preparar herramientas; copia preparada | `worktrees/detect.rs`, con pruebas (525) | Alternar dos commits da lo mismo que compilar en limpio |
| C16, M. Elección | Filtro por sistema y herramientas, destino por defecto, un trabajo pesado a la vez y última duración aquí y allí | `aether/dispatch/router.rs`, con pruebas (598) | La cola del PC no cambia; en el repositorio de Aether, el PC no es candidato |
| C17, S. Rama temporal | Cambios sin confirmar en GitHub Actions, con permiso propio (P11) | `aether/git_tools/publish.rs` (247) | Sin permiso no sale nada; nunca en un repositorio público |

En Windows, el trabajo local sigue el camino actual. Una ejecución aceptada por la máquina termina aunque apagues el PC. Una máquina de nube creada a mano se añade como cualquier otra; su precio, apagado y borrado quedan a tu cargo.

**Puerta de salida.** Otros diez `/compilar` en tu servidor, parte con cambios sin confirmar, y las filas de la matriz de cortes que nombran estas unidades (T23.8).

**Si se para aquí.** Los agentes siguen en el PC, pero ya no compiten con las compilaciones.

### 26.6 Fase 3. Ver y manejar agentes de otra máquina

| Unidad | Contenido | Comparable | Aceptación |
|---|---|---|---|
| C18, M. Extracción | Separar de la interfaz la entrega de la tarea y el criterio de «terminó» | `aether/first_task.rs` (639) | Las pruebas actuales no cambian de resultado |
| C19, M. Terminal remota | Abrir por SSH la terminal de un agente, sin puertos ni reenvíos | `tui/terminal_view/attached.rs` (925) | Al cortar la red, ninguna tecla llega a otra terminal y se muestra «sin contacto» con su hora |
| C20, M. Actividad | Estado, permisos y avisos remotos en Aether | `monitor.rs`, `notify.rs` (812) | Tras una hora sin conexión, cada aviso aparece una vez y en orden |
| C21, L. Los cinco CLI | Detección, inicio de sesión oficial, variables de cada CLI, equipamiento aprobado y web | `setup.rs`, `setup/` (2.681) | Cada CLI muestra versión, sesión y un turno de prueba; Aether no lee ni copia credenciales |

**Puerta de salida.** Una tarea real completa con cada CLI preparado, manejada desde el PC, con agentes y compilaciones en cuentas distintas.

**Si se para aquí.** Todos los agentes están en una lista, aunque se lancen a mano en el servidor.

### 26.7 Fase 4. Lanzar allí y apagar el PC

| Unidad | Contenido | Comparable | Aceptación |
|---|---|---|---|
| C22, M. «Ejecutar en» | Selector de máquina, política y aprobación ligada a la huella | `aether/launch_selection.rs`, `aether/dispatch/control.rs` (1.299) | Cambiar un byte aprobado invalida la aprobación |
| C23, L. Agente remoto | Modos interactivo y autónomo, encargos y vigilante | `aether/workbench/night/drivers.rs`, `aether/workbench/night/drivers/`, `aether/first_task.rs` (1.889) | Los mismos casos pasan en local y en remoto; un corte antes de escribir la tarea nunca da «terminada» |
| C24, L. Entrega y ausencia | Entregar el plan, decidir allí con el PC apagado, `/ausencia`, aviso externo e informe | `aether/workbench/night/engine.rs`, `aether/workbench/night/engine/pass.rs`; `away.rs`, con pruebas (1.545) | «Ya puedes apagar este PC» solo aparece con el plan aceptado; tras reiniciar el servidor, el plan continúa |
| C25, M. «Continuar allí» | Llevar tarea, código, instrucciones y resumen; ida y vuelta | `aether/edit/handoff.rs` (890) | Llegan los cambios sin confirmar; nunca hay dos agentes activos con la misma tarea |
| C26, M. Series y horarios | Varios elementos a la vez; horarios con temporizadores de systemd | `aether/workbench/night/schedule.rs`, `aether/workbench/night/daemon.rs` (551) | Veinte elementos, tres a la vez: uno falla y no se repiten los demás; una cita se dispara una vez |

OpenCode queda en modo interactivo, porque los turnos autónomos actuales no lo admiten (`src-tauri/src/aether/workbench/night/drivers.rs:134`).

**Puerta de salida.** Una noche con el PC apagado, una compilación, una serie y un agente. `/ausencia` debe decir qué seguirá y ofrecer llevar los agentes locales; por la mañana, el informe es completo y nada se ha repetido. Un mes después se revisa la sección 24.4.

**Si se para aquí.** El producto está completo para equipos propios.

### 26.8 Fase 5. Alquilar

**Orden recomendado: C27 → C28 → C31 → C30.** Primero el contrato y la reserva, después un destino explícito de Google y solo entonces la comparación automática. El alta segura y la transferencia de 2B se reutilizan; C31 requiere además E4. No hace falta crear primero una cuenta en otra nube. Si la VM manual de 2B resuelve el problema, se puede posponer toda la fase.

| Unidad | Contenido | Comparable | Aceptación |
|---|---|---|---|
| C27, M. Proveedores | Interfaces internas, registro, entradas, almacenes y proveedor falso | `aether/cloud/operations.rs`, `aether/cloud/state.rs` (534) | Crear y perder la respuesta no crea dos máquinas |
| C28, L. Dinero | Topes brutos, reservas de dinero y créditos, hasta tres apagados, búsqueda de olvidadas, `/gasto` y «Detener todo lo alquilado» | `persistence/budgets.rs`, `persistence/usage_ledger.rs`, `tui/chat/usage_card.rs` (1.902) | Peticiones simultáneas no superan el tope ni reservan dos veces el mismo saldo; sin precio no se crea nada |
| C31, M en 3.0. Google | Aprovisionamiento bajo demanda con fin obligatorio, identidad verificable y copia básica a Cloud Storage cuando haga falta | `aether/cloud/github.rs`, `aether/cloud/operations.rs` (438) | E4 desde Aether; ni duplicados ni recursos cobrando sin explicación. Recuperar antes de borrar |
| C30, M. Colocación | Grupos de máquinas, criterios, paso a la nube y reparto por memoria | `aether/dispatch/ranking.rs`, `aether/dispatch/router.rs`, con pruebas (897) | Dos trabajos que no caben juntos esperan y dicen por qué |
| C29, M. Hugging Face Jobs, opcional | Primero CPU y contenedor; GPU si aporta valor | `aether/cloud/github.rs`, `.github/aether-cloud/runner.mjs` (470) | Un único intento; espera y ejecución limitadas por el proveedor. Puede omitirse sin bloquear Google |

**Cuándo añadir C29.** Si evita administrar una VM para un trabajo corto o mejora el coste total medido. Puede construirse con C9, C7 y C28 y sus dependencias sin esperar a C31. Si no hay un caso concreto, no se construye.

**Puerta de salida.** En diez alquileres pequeños autorizados, comparar estimación y tarifa bruta facturada (objetivo: diferencia inferior al 10 %). Comprobar por separado créditos aplicados y neto, sin duplicar descuentos ni dejar recursos olvidados. Una factura pendiente no demuestra cobertura. No crear diez trabajos solo para completar la muestra.

**Si se para aquí.** Se alquila con tope, sin reanudar entrenamientos.

### 26.9 Fase 6. Datos y GPU

No empieza sin un entrenamiento real que sirva de prueba (P19). Para reanudar en otro equipo se adelanta C35 a C32. El catálogo completo, RunPod y la búsqueda automática esperan a que un caso los necesite.

| Unidad | Contenido | Comparable | Aceptación |
|---|---|---|---|
| C32, L. Puntos de control | Detección, subida, conservación y reanudación | `aether/edit/checkpoint.rs`, `aether/edit/handoff.rs`, con pruebas (2.696) | Uno a medias no se ofrece; se reanuda en otra máquina |
| C33, M. GPU y métricas | Sonda, compatibilidad, parada temprana y comparación | `aether/comparison.rs`, `aether/comparison/` (1.309) | Se descarta una máquina con menos VRAM de la declarada |
| C34, M. Entrenamiento | Recetas, ayudante de Python, prueba corta y registro de modelos | `persistence/response_benchmarks.rs`, con pruebas (927) | Un error de datos aparece antes de pagar horas |
| C35, M. Motores de datos | Copia verificable y reanudable sobre el almacén elegido, incluidos Google, `rclone` y `restic` según el caso | `verify/exec.rs` (672) | Cinco cortes en 10 GB repiten como máximo el 10 % (T23.8) |
| C36, M. Catálogo | Versiones, caché, coste de mover y privacidad | `persistence/live_journal.rs`, `persistence/live_tests.rs` (836) | Aether no transfiere datos `restricted` fuera de las máquinas autorizadas |
| C37, M. RunPod | Trabajo sin SSH que deja todo en un almacén | `aether/cloud/github.rs`, `aether/cloud/operations.rs` (438) | Termine con 0 o con 1, se ejecuta una vez y nada sigue cobrando |
| C38, S. Optuna | Búsqueda de parámetros sobre una serie | `.github/aether-cloud/runner.mjs` (297) | Reiniciar no repite las terminadas |

C36 no impide que un programa con red libre saque los datos que lee (sección 12.11). La máquina de sustitución con el PC apagado queda desactivada (P8).

**Puerta de salida.** El entrenamiento se corta a propósito, se reanuda en otra máquina y pierde como máximo un intervalo entre puntos de control.

**Si se para aquí.** C32 sirve para cualquier trabajo largo.

### 26.10 Fase 7. Automatización

C41, C42 y C43 (2.300–7.000 líneas) solo se abren si dos flujos reales no se pueden escribir bien como un guion que usa `aether_run`.

| Unidad | Contenido | Comparable | Aceptación |
|---|---|---|---|
| C39, M. `aether_run` | Un agente o un guion pide, espera y cancela trabajos dentro de tus límites | `aether/mcp_tools.rs`, `aether/mcp_serve.rs`, `aether/mcp_rpc.rs` (906) | Sin límites delegados solo propone; cien peticiones iguales dan una tarjeta |
| C40, M. Chat | Las siete herramientas completas | `aether/native_tools.rs`, `aether/native_schemas.rs` (975) | Cada una produce su tarjeta a partir de una frase |
| C41, M. Formato | Flujos declarados y su validador | `aether/pipeline.rs`, `aether/pipeline/tools.rs` (701) | Un `repeat` sin máximo se rechaza |
| C42, L. Motor | Decide los pasos en la máquina responsable | `aether/workbench/coordinator.rs`, `aether/workbench/night/engine.rs`, `aether/workbench/night/engine/pass.rs`, `aether/workbench/night/schedule.rs` (1.715) | Cortarlo en cada paso no repite efectos externos |
| C43, M. Retirada | Noche, cadenas y comparación como recetas (P25) | `aether/pipeline/coordinator.rs` (416) | Las noches nuevas dan el mismo resultado |

**Puerta de salida.** Un guion real encadena compilar, probar y corregir dentro de sus límites. Con C43, cinco noches seguidas con el motor nuevo.

**Si se para aquí.** Puede pararse antes de C42 o después de C43; entre ambas habría dos motores en mantenimiento.

### 26.11 Fase 8. Amplitud

Cada pieza se abre solo con su condición. La lista completa, con lo que queda preparado hoy, está en la sección 29.1.

[Volver al índice](#indice)

---

<a id="s27"></a>

## 27. Dependencias entre fases

**Para compilar en GitHub no hace falta montar un servidor ni terminar el canal SSH.** El orden recomendado de la sección 26 prioriza resultados útiles. Las dependencias de código de esta sección explican qué se puede separar; no sustituyen las pruebas de entrada, el permiso de cada operación ni la validación externa de cada unidad.

### 27.1 Grafo

Rutas principales, no todas las aristas. Cada flecha significa «habilita parte de».

```text
                  ┌─► GitHub Actions ─► /compilar ─────────────┐
contrato ─► datos ┤                                             ├─► elección ─► agentes ─► entrega
    │             └─► canal SSH ─► alta ─► permisos y entornos ─┘
    ├─► supervisor ────┘
    └─► proveedores ─► reserva ─► Google u otro destino autorizado
                     almacén verificable + supervisor ─► puntos de control ─► entrenamiento
```

### 27.2 Dependencias completas

En cada celda se lee «unidad: requisitos directos». El guion significa que no depende de otra unidad de código. Para una entrega acumulada se incluyen también los requisitos de los requisitos.

| Fase | Unidad: necesita |
|---|---|
| 1 | C1: — · C2: — · C3: — · C4: C3 |
| 2A | C5: — · C6: C5, C4 · C7: C5, C6 · C8: C6, C7 |
| 2B | C9: C5 · C10: C6, C9 · C11: C10 · C12: C11 · C13: C3, C10 · C14: C10 · C15: C9, C11 · C16: C12, C15, C8 · C17: C13, C7 |
| 3 | C18: — · C19: C2, C11 · C20: C19 · C21: C12, C19 |
| 4 | C22: C12, C16 · C23: C13, C20, C21, C22, C18 · C24: C22, C23 · C25: C23 · C26: C8, C24 |
| 5 | C27: C5 · C28: C6, C8, C27 · C31: C12, C14, C28 · C30: C16, C28 · C29 opcional: C9, C7, C28 |
| 6 | C32: C9, C35 · C33: C11, C8 · C34: C32, C33 · C35: C14, C27 · C36: C35, C30 · C37: C28, C35, C32 · C38: C26, C33 |
| 7 | C39: C22, C26 · C40: C24, C28, C39 · C41: C39 · C42: C24, C41 · C43: C42 |

- E0 abre 2A. E5 aporta la referencia antes del cambio de host (C2). El servidor propio se habilita tras E1, E2 y la conclusión de E3; si no aporta valor, se detiene esa ruta.
- La fase 3 necesita además al menos un CLI viable. La fase 4 exige demostrar entrega, recuperación y control con el PC apagado, no solo que una terminal se vea a distancia.
- Para Google se unen el acceso seguro y la copia de 2B con C27 y C28. C31 incorpora la gestión de la máquina, tras E4. C30 usa el adaptador disponible; puede desarrollar su lógica con el proveedor falso. No es necesario ejecutar C29 ni C37. Un proveedor real exige además consentimiento específico para cuenta, operación y destino.
- C35 comprueba la copia sobre un almacén declarado por C27. Para entrenar en la nube, añadir al camino de C32–C34 **un** destino compatible, no todos. En Google es C31 con su almacén; una máquina propia puede usar otro almacén autorizado.
- Entrenamiento exige un caso real. En automatización, C39 y C40 no requieren construir el motor de flujos. C41, C42 y C43 solo se abren con los dos casos de 26.10.

### 27.3 Camino crítico

Estas son cadenas, no el coste total de llegar al resultado: faltan ramas paralelas. Las cifras son estimaciones del borrador en líneas modificadas, sin convertirlas en fechas.

| Objetivo | Cadena | Líneas |
|---|---|---|
| Pedir una compilación | C5 → C6 → C7 → C8 | 2.700 a 8.500 |
| Elegir máquina propia | C5 → C9 → C10 → C11 → C12 → C16 | 5.700 a 16.500 |
| Entregar un plan, por número de unidades | C3 → C4 → C6 → C10 → C11 → C12 → C16 → C22 → C23 → C24 | 6.900 a 21.400 |
| Entregar un plan, por tamaño | C5 → C9 → C10 → C11 → C12 → C21 → C23 → C24 | 9.800 a 27.000 |
| Alquilar en Google | C5 → C27 → C28 → C31, más la rama de SSH y copia y la prueba E4 | Por estimar con crédito y almacenamiento |
| Ejecutar en Hugging Face Jobs (opcional) | C5 → C6 → C7 → C8 → C28 → C29 | 4.600 a 14.000 |

### 27.4 Qué puede avanzar en paralelo

La validación en GitHub, el host y la protección de archivos se pueden preparar por separado. Tras el contrato se pueden diseñar el supervisor y las interfaces de proveedor sin bloquear el registro. La extracción de la lógica de encargos puede adelantarse sin prometer todavía agentes remotos. Se propone no abrir más de dos unidades a la vez con una sola máquina de validación.

### 27.5 Archivos que tocan varias unidades

T23.10 relaciona cada unidad con sus archivos y casos de aceptación. En particular, hay que coordinar un solo turno de escritura en despacho de misiones, cliente de terminal, registro de herramientas del chat y comandos de la TUI. Separar primero la lógica reutilizable y después conectar la interfaz. Un cambio de orden por P31 no permite dos integraciones simultáneas de `develop`.

[Volver al índice](#indice)

---

<a id="s28"></a>

## 28. Decisiones que debemos tomar ahora para evitar futuras reescrituras

Estas decisiones afectan a datos guardados, a formatos que leerán otras máquinas o a identificadores. Cambiarlas después obligaría a migrar o a rehacer piezas ya usadas. Todo lo demás puede decidirse cuando llegue su fase, y varios formatos se dejan a propósito como borrador hasta que tengan un primer uso real.

### 28.1 Decisiones con respuesta recomendada

| N.º | Decisión | Respuesta recomendada | Qué habría que rehacer si se deja abierta |
|---|---|---|---|
| D1 | Unidad básica del sistema | La ejecución (`run`) con intentos; el agente es una clase | Cinco tablas distintas de «qué está en marcha», una por función |
| D2 | Quién crea los identificadores | Quien pide, antes de enviar nada | Toda la prevención de duplicados |
| D3 | Dónde está la verdad de un trabajo remoto | En el disco de la máquina que lo ejecuta; el PC tiene un índice | Cada máquina dependería de que el PC esté encendido |
| D4 | Carpeta del intento y reglas de su cerrojo | Las de la sección 6, con versión, desde el primer trabajo remoto | Un nodo nuevo no entendería los trabajos empezados por el anterior, o habría dos intentos vivos |
| D5 | Dónde se guarda la máquina | En el intento. El trabajo repartido entre varias añadirá su propia tabla cuando exista | Un trabajo no podría continuar en otra máquina sin perder su historia |
| D6 | Intención y hecho | `desired` separado de `state` | «Cancelado» y «cancelación pedida» serían lo mismo en todas las pantallas |
| D7 | Encargos de un agente | Tabla propia, separada de los intentos | Un flujo esperaría a que muera el proceso, no a que acabe la tarea |
| D8 | Dónde viven las recetas | `.aether/recipes/`, sin tocar `project.json` | Los Aether ya instalados rechazarían el proyecto |
| D9 | Datos nuevos | Archivo nuevo `runs.db`, con versión que separa compatibilidad y pasos; la base actual no se migra | Volver a la versión anterior sería imposible |
| D10 | Estados | Texto validado en Rust, sin listas cerradas en SQL | Reconstruir tablas por cada estado nuevo |
| D11 | Aprobación | Huella sobre los bytes exactos que viajan, con máquinas, límites y recetas | Habría que invalidar todas las aprobaciones guardadas |
| D12 | Permiso | Viaja entero, no se renueva y la máquina solo lo reduce | Apagar el PC detendría los trabajos |
| D13 | Presupuesto | Pertenece a la ejecución; cada intento recibe lo ya consumido | Cada reanudación autorizaría de nuevo el gasto completo |
| D14 | Dinero | Enteros con moneda; «desconocido» es distinto de cero y bloquea alquilar | Historial de gasto sin valor |
| D15 | `effects` | Campo obligatorio; `external` por defecto en agentes y órdenes libres | Repeticiones con efectos dobles |
| D16 | Proveedor y ejecutor | Dos interfaces separadas | Rehacer la interfaz con dstack o Slurm |
| D17 | Reintentos | Solo los hace Aether; los de otras herramientas, y sus reinicios automáticos, se desactivan | No se sabría cuántas veces se ejecutó ni cuánto costó |
| D18 | Procedencia de cada dato de una máquina | Medido, descubierto, declarado por el proveedor, por ti o desconocido | Rehacer inventario, elección y vistas |
| D19 | Medir desde el primer día | Duración por fases, memoria máxima y estado de la copia, también en local | Lo que no se registró no se recupera; sin ello no hay estimación ni ahorro |
| D20 | Quién decide si un trabajo cabe | La propia máquina, con su cola; nunca el PC desde fuera | Dos sitios creerían tener la misma memoria libre |
| D21 | Compilado y probado | Dos campos distintos en el recibo | Se podría publicar un `.exe` que nunca se ejecutó en Windows |
| D22 | Tamaño del primer contrato | Solo lo que usa compilar. Cada campo posterior llega con la unidad que lo usa, como opcional anunciado por la máquina | Congelar formatos sin uso obligaría antes a una versión 2 |
| D23 | Permisos por máquina y proyecto | Denegados por defecto y enviados a la propia máquina | Pasar de permitido a denegado rompería lo que ya funcione |
| D24 | Quién manda sobre una ejecución | `owner` y `epoch` viajan fuera de la petición congelada; una máquina rechaza un `epoch` menor desde la primera versión | Dos equipos podrían dirigir el mismo plan tras una respuesta perdida |
| D25 | Rutas de otra máquina | Tipo propio que el PC nunca normaliza con reglas de Windows | Errores difíciles de detectar en cada función que use rutas |
| D26 | Qué es una máquina dada de alta | Una cuenta del sistema. El mismo equipo puede tener una para compilar, otra para agentes y otra para dirigir planes | Separar después las sesiones, los secretos y las compilaciones obligaría a dar de alta todo otra vez |

Quedan reservados, sin uso todavía, los campos `sig` (firma del recibo) y `actor` (persona que pide).

### 28.2 Lo que conviene hacer ya, aunque Compute no se construya

Son las cuatro unidades de la fase 1 (sección 26.4):

1. **Validar en GitHub un commit exacto**, en Windows y Linux, con la batería completa y los ejecutables finales, y fijar la versión de Rust (C1).
2. **No entregar a cada agente claves que no necesita** y proteger el archivo con la clave del host de terminales (C2).
3. **Evitar que `/merge` sobrescriba un archivo ignorado**, con la comprobación que ya usa la integración por lotes (C3).
4. **Guardar la misión antes de lanzar el agente** (C4). Hoy se guarda después y el error se ignora (`src-tauri/src/aether/dispatch/tools.rs:1033`). Un corte en ese momento deja la terminal y una línea de auditoría, pero no el encargo ni su vínculo con la misión.

### 28.3 Cómo se mantiene reversible cada una

Los formatos llevan número de versión y rechazan lo que no entienden cuando se trata de permisos o límites. Quitar una máquina, un proveedor o una herramienta externa no impide leer trabajos anteriores. Dejar de usar Compute consiste en dejar de crear ejecuciones: la base, las misiones y el chat actuales no dependen de él.

`runs.db` no es del todo prescindible. Sin una copia se recuperan los recibos que siguen en tus máquinas, pero se pierden la lista de máquinas, los permisos, los topes, las aprobaciones, el gasto, los trabajos locales y los recibos de GitHub Actions. Por eso Aether guarda siete copias diarias en el propio PC (sección 14.10).

Una decisión es menos reversible que las demás: publicar código en un repositorio público. Borrar la rama no borra su contenido.

[Volver al índice](#indice)

---

<a id="s29"></a>

## 29. Funcionalidades que conviene posponer deliberadamente

Posponer no es olvidar: cada pieza tiene una condición que la abre y se dice con exactitud qué queda preparado hoy. Las que no convienen se separan al final, con su alternativa.

### 29.1 Se posponen

| Funcionalidad | Por qué esperar | Qué queda preparado | Qué la abre |
|---|---|---|---|
| Mover la conversación original de un agente | Depende del formato interno de cada CLI, que cambia sin aviso | Un intento suspendido y otro que continúa con `resume_from` | Una prueba de conformidad superada para ese CLI y esa versión |
| Formato declarativo de flujos y su motor | Un guion que pide trabajos por `aether_run` ya puede encadenar, repetir y esperar | Trabajos hijos con clave estable y borrador del formato (T19) | Dos flujos reales que no se puedan escribir bien como guion |
| Servicios de larga duración y cuadernos | Ningún uso actual los pide | La clase `service` está reservada; sus campos no existen todavía | Un servicio que se quiera mantener más de una semana |
| Máquina Windows propia como destino | GitHub Actions ya compila y prueba en Windows | El supervisor declara sistema y capacidades | Disponer del equipo y de la licencia de Visual Studio, o que el disco o la memoria de GitHub no basten |
| WSL2 en otro PC con Windows | systemd funciona dentro, pero la instancia puede cerrarse aunque haya servicios. Sirve para trabajos cortos, no para agentes con el PC apagado ni para dirigir planes | Se añade como una máquina Linux más | Tener un segundo PC con Windows y ningún Linux; se prueba en E1 |
| macOS | Exige equipos Apple y adaptar partes propias de Linux | Sistema y arquitectura en la receta | Un proyecto que lo necesite |
| Más nubes, Slurm y Kubernetes mediante dstack | Cada destino añade mantenimiento y riesgo de gasto | Las dos interfaces de proveedor | Necesitar un cuarto destino de alquiler o tener acceso real a un clúster |
| Adaptadores como programas externos | Hoy todos los escribiría Aether; un protocolo publicado sin autores ajenos solo añade mantenimiento | Las mismas operaciones, como interfaz interna | Que alguien ajeno quiera escribir uno, o la llegada de dstack |
| Un trabajo repartido entre varias máquinas | Requiere red rápida dentro de un mismo proveedor | Nada todavía: añadirá su tabla y su campo | Un modelo que no quepa en una máquina con varias GPU |
| Mercado de terceros (Vast.ai, RunPod Community) | El dueño del equipo puede leer lo que se ejecuta | Nivel de confianza por oferta y clase de datos | Datos y código que podrían ser públicos |
| Cola compartida entre varios orígenes | Con un solo origen, el PC basta | `owner`, `epoch` e identificador del registro | Dos equipos que lancen trabajo a la vez |
| Aislamiento en contenedor y salida de red controlada | Pide permisos de administrador en cada servidor. Mientras tanto separan las cuentas del sistema (D26) | Nada todavía: exigirá dos campos nuevos en el permiso | Ejecutar código ajeno sin revisar o admitir a otra persona |
| Escalado automático de máquinas | Exige una máquina encendida con una clave que puede gastar | Reserva previa y hora de fin obligatoria | Tres meses de gasto previsto que coincida con el facturado |
| Interrumpir un trabajo para dar paso a otro | Solo es seguro con puntos de control | `desired: suspend` | Colas frecuentes con trabajos que guardan su estado |
| Memoria Engram y servidores MCP en otras máquinas | Copiar una memoria crea dos versiones que hay que reconciliar | Lista de equipamiento con huella | Uso real de agentes remotos y la falta observada |
| MLflow, W&B y paneles de métricas | Con pocas ejecuciones basta la comparación de Aether | Nada todavía; será un enlace en la ejecución | Más de unas decenas de experimentos por proyecto |
| Agentes alojados por su proveedor | Las interfaces consultadas están en vista previa | La interfaz de ejecutor | Que sean estables y acepten el flujo de verificación |
| Ver los trabajos desde el teléfono | Es otro producto; el aviso cubre lo urgente. Para Claude ya existe Remote Control | Sucesos con posición y el aviso externo | Uso frecuente fuera de casa |
| Separar el motor de la interfaz | No aporta por sí mismo ninguna de las capacidades pedidas | Funciones de entrega y de final compartidas | Una de las tres condiciones de la sección 4.7 |

### 29.2 No conviene construirlo

| Idea | Motivo | Alternativa |
|---|---|---|
| Un planificador de clúster propio | Sería el Kubernetes propio que se quería evitar | La cola en disco de cada máquina; Slurm o Kubernetes existentes, a través de dstack |
| Un adaptador propio por cada nube | Multiplica el mantenimiento para una sola persona | Tres propios (Hugging Face Jobs, Google y RunPod); el siguiente, por dstack |
| Un sistema de almacenamiento propio | rclone, restic y Hugging Face ya lo resuelven | Aether guarda nombres, lugares y permisos |
| Una caché distribuida entre todas las máquinas | Con menos de diez equipos cuesta más de lo que ahorra | Un almacén como origen y una copia por máquina |
| Relevo automático del registro o del responsable | Con dos equipos puede haber dos al mando a la vez | El estado queda en disco y continúa al volver |
| Entrenar un modelo grande entre equipos de casa | La red doméstica es el cuello de botella | Una GPU mayor o varios experimentos independientes |
| Alojar servicios públicos o de producción | Aether no ofrece alta disponibilidad ni guardias | Un proveedor de alojamiento |
| Suscripciones personales en máquinas temporales o ajenas | Codex lo limita a infraestructura privada de confianza. Claude permite un token de suscripción creado por el usuario; no usarlo ahí es una regla prudente de Aether, porque el token quedaría expuesto | Clave de API con tope, o una máquina propia permanente |
| Detectar instrucciones maliciosas como barrera de seguridad | Los filtros publicados se han saltado con ataques adaptativos | Limitar lo que un texto puede provocar |
| Integrar o publicar de forma automática | Una revisión automática lee el mismo contenido que escribió otro agente | El flujo termina en una decisión humana |

### 29.3 Por dónde se cortaría si hubiera que elegir

La primera decisión es si compensa Google por horas. Basta una prueba acotada de E2 para decidir si seguir investigando. Si se implementa, conservar la fase 1, 2A para validar en GitHub, 2B para equipos propios o una VM ya creada, y 3–4 para los agentes. Después, si se repite la administración manual, automatizar Google con C27, C28 y C31. No añadir Jobs o RunPod sin una ventaja medida, ni empezar la fase 6 sin un entrenamiento real o la segunda mitad de la 7 sin dos flujos que la justifiquen.

[Volver al índice](#indice)

---

<a id="s30"></a>

## 30. Preguntas abiertas que requieren tu decisión

Cada pregunta trae una recomendación. Las del primer grupo son las que hacen falta para empezar la fase 0; el resto puede responderse al llegar a su fase.

### 30.1 Antes de empezar

| N.º | Pregunta | Recomendación | Qué cambia según la respuesta |
|---|---|---|---|
| P1 | ¿Qué equipos tienes, con qué sistema, cuánta memoria y cuáles pueden quedarse encendidos? | Usar uno propio con Linux, o en el que puedas instalarlo. Para compilar Aether, 16 GB; solo para agentes, 4 GB. Si no lo hay, evaluar una VM por horas antes de plantear dos semanas completas (T23) | Sin máquina, solo se puede avanzar con GitHub Actions, que ya cubre el tramo 2A |
| P4 | ¿Qué asignación de Cloud está aplicada, en qué moneda, a qué proyecto, hasta cuándo y para qué cargos? | Contrastar cada una con Cloud Billing. Confirmar renovación, compatibilidad y si se admite algún cargo no cubierto. Si se exige cero y no hay bloqueo, no alquilar | Viabilidad del piloto y gasto máximo aceptable |
| P15 | ¿El repositorio de Aether es público o privado en GitHub? | Dato necesario para E0, no para el piloto privado por SSH | En uno privado, la máquina de Windows es menor y consume minutos incluidos o de pago |
| P12 | ¿Aceptas que un servidor propio guarde sesiones de tus CLI y código en claro? | Sí, en un equipo de tu plena confianza y en una cuenta distinta de la que compila. En la misma cuenta, cualquier dependencia que se ejecute al compilar podría leer esas sesiones | Sin ello no puede alojar agentes con el PC apagado |
| P29 | ¿Qué cuentas trabajarán en el servidor, y cuáles sin nadie delante? | Empezar con una sola, en una sola máquina. Para Codex sin navegador hay que activar el código de dispositivo en ChatGPT; si Antigravity no conserva la sesión sin escritorio, dejarlo en el PC | Qué se prueba en E1 |
| P27 | ¿Autorizas medir en tu PC una batería completa y una compilación final (prueba E5)? | Sí, una sola vez; `AGENTS.md` exige una petición expresa | Sin ella, la comparación usa tiempos deducidos de fechas de archivos |
| P28 | ¿Qué validará el código de Compute, en Linux y en Windows? | GitHub Actions para los dos. El servidor de P1, además, si tiene 16 GB o más. Exige publicar la rama que se valida | Sin validación externa no se puede dar por terminada ninguna unidad |
| P3 | Si el Aether del servidor abierto desde tu terminal, GitHub Actions y las herramientas de Claude y Codex cubren dos semanas de trabajo real, ¿te basta con la fase 1? | Decidirlo con el resultado de la prueba E3, no antes | Evita construir algo que ya tienes |

### 30.2 Alcance y orden

| N.º | Pregunta | Recomendación |
|---|---|---|
| P31 | ¿Basta una VM de Google creada por ti o quieres que Aether la gestione? | Probarla manualmente antes de automatizar. Si compensa, Google primero; conservar SSH y Actions. Jobs solo ante una ventaja medible |
| P2 | ¿Hay o habrá un equipo tuyo siempre encendido? | Sí, aunque sea modesto. Con él, las noches no cuestan alquiler |
| P24 | ¿Aceptas «Continuar allí» con una sesión nueva y un resumen, en lugar de la conversación original, en la primera versión? | Sí; la conversación nativa se añade por CLI cuando su prueba pase |
| P25 | ¿Aceptas empezar la automatización con guiones y dejar las noches y cadenas actuales como están hasta que dos flujos reales justifiquen un motor nuevo? | Sí; evita mantener dos motores |
| P26 | ¿Qué debe hacer un agente cuando su cuenta alcanza el límite de uso? | Esperar a la hora de renovación y avisar; nunca cambiar de cuenta solo |

### 30.3 Privacidad y permisos

| N.º | Pregunta | Recomendación |
|---|---|---|
| P9 | ¿Hay proyectos o datos que nunca deban salir de tus equipos? Incluye a Anthropic, OpenAI y los demás proveedores de modelos | Marcarlos `restricted` antes de añadir la primera máquina: ningún agente trabajará en ellos sin una autorización que nombre al proveedor |
| P10 | ¿Puede tu código privado ir a una nube conocida? | Sí, con permiso por proyecto; al mercado de terceros, no |
| P11 | ¿Puedes publicar ramas en GitHub para compilar cambios sin confirmar? | En un repositorio privado, sí. En uno público, nunca: borrar la rama no borra su contenido. Alternativa: un repositorio privado aparte, solo para ramas temporales |
| P13 | ¿Puede un agente lanzar pruebas ya aprobadas sin preguntar? Decir que sí equivale a dejarle ejecutar su propio código en esas máquinas | Empezar con propuestas. Después, solo en cuentas sin sesiones ni secretos, con un máximo por tarea y 0 USD |
| P14 | ¿Por qué canal quieres el aviso con el PC apagado? | ntfy, con un nombre de tema largo y aleatorio tratado como un secreto, y frases fijas sin contenido del proyecto |
| P32 | ¿Quieres una copia del registro fuera del PC, y cuánto se conservan los recibos? | Siete copias diarias en el PC siempre. En otra máquina, solo cifrada. Recibos, 2 años; registros, 30 días |

### 30.4 Compilación

| N.º | Pregunta | Recomendación |
|---|---|---|
| P16 | ¿Aceptas fijar la versión de Rust del proyecto? | Sí |
| P17 | ¿Quieres firmar los ejecutables de Windows? | Decidirlo antes de repartirlos a otras personas; para uso propio no hace falta |
| P18 | ¿Pedir un trabajo desde Aether cuenta como la asignación expresa de una máquina que exige `AGENTS.md`? | Sí, solo para las recetas `full` y `release` y en los destinos que tú añadas |
| P30 | ¿Tienes proyectos con submódulos, Git LFS o sin Git que quieras enviar fuera? | Si no, la primera versión los rechaza con el motivo; sin Git, ofrece crear un repositorio local |

### 30.5 Dinero

| N.º | Pregunta | Recomendación |
|---|---|---|
| P5 | ¿Qué topes brutos aceptas por plan, día y mes, en qué moneda y cuánto saldo quieres apartar? | Empezar sin permiso de gasto. Distinguir cero cargos, cobertura estimada y pago aceptado (13.11). Los ejemplos de 10, 12 y 60 USD no se activan solos |
| P6 | ¿Desde qué importe quieres ver siempre una tarjeta? | Todo alquiler al principio; más adelante, 5 USD |
| P7 | Si tus equipos están ocupados, ¿cuánto se espera antes de proponer un alquiler? | 30 minutos, y siempre como propuesta |
| P8 | Si una GPU se pierde de noche, ¿puede Aether alquilar otra dentro del mismo tope? | Desactivado al principio. Permitirlo después solo si la receta lo admite, hay un punto de control comprobado y una máquina propia encendida guarda una clave limitada del proveedor |

### 30.6 Datos y aprendizaje automático

| N.º | Pregunta | Recomendación |
|---|---|---|
| P19 | ¿Qué entrenamiento real y con qué datos servirá para aceptar la fase 6? | Sin uno, no empezar esa fase |
| P20 | ¿Qué usas para entrenar? | Si no hay preferencia, Trainer de Hugging Face y el marcador `DONE.json` |
| P21 | ¿Dónde deben quedar los datos y cuánto tiempo? | SSH para recoger una compilación. Para reanudar en Google, comparar Cloud Storage privado con otra copia autorizada. Usar el almacén de Jobs solo si se elige ese ejecutor |
| P22 | ¿Qué velocidad de subida tienes en casa? | Medirla: decide si enviar 100 GB tiene sentido |
| P23 | ¿Tienes algún conjunto de más de 10 GB que quieras procesar fuera? | Si no, dejar los motores de datos para cuando aparezca |

[Volver al índice](#indice)

---

# Parte II. Referencia técnica

Los apartados T amplían la sección del mismo número. Los contratos y los ejemplos son propuestas; las notas sobre pruebas del borrador corresponden al estudio original, no a ejecuciones de esta edición.

<a id="t6"></a>

## T6. Detalle de los contratos

Este apartado completa la sección 6 con lo que necesita quien construye: archivos, claves, mensajes, códigos de error e interfaces. Conserva la numeración de esa sección: T6.5, por ejemplo, detalla la 6.5. Todo es propuesta salvo lo que lleva una ruta con número de línea, que es código actual. Los códigos con la letra C son las unidades de trabajo de la sección 26.

### T6.1 Nombres y capacidades anunciadas

| Regla | Detalle |
|---|---|
| Estilo de las claves | Recetas, flujos y horarios, en `camelCase`. Peticiones, mensajes, permiso, recibo y política, en `snake_case`. Un nombre que también viaja en la petición conserva su forma en todas partes (`data_class`) |
| Identificadores | El UUID de la ejecución se llama `run` en JSON y `run_id` en SQL y en las rutas. Un intento es `run` más `attempt`, que empieza en 1 |
| Unidades | `_ms` con una hora: milisegundos desde 1970, UTC. `Secs` y `_s`: segundos. `Mb` y `_mb`: 1024 × 1024 bytes. `_micro`: millonésimas de la moneda, en enteros, siempre junto a `currency` |
| Huellas | `sha256:` y 64 caracteres hexadecimales, calculados sobre los bytes exactos del archivo |
| Rutas | Relativas, con `/` y sin `..`. Una ruta de otra máquina es texto y el PC nunca la normaliza |
| Dato ausente | `null`: «no se sabe» o «no se aplica». Nunca se sustituye por cero |

Una máquina dice en `caps`, dentro de la respuesta a `hello`, qué campos opcionales entiende. El PC no envía un campo cuya palabra no figure ahí.

| Palabra en `caps` | Permite | Unidad que la añade |
|---|---|---|
| `git` | Recibir y devolver código por Git | C13, código de ida y vuelta |
| `attach` | Unir una terminal a un intento | C19, terminal remota |
| `agent` | Recetas `agent` y encargos | C23, agente remoto |
| `plan` | Recibir y continuar un plan | C24, entrega del plan |
| `schedule` | Horarios y series | C26, series y horarios |
| `inputs`, `container` | Entradas y `env.image` | C27 declara las capacidades; cada destino indica cuáles admite. Una VM sin contenedor puede aceptar `inputs` |
| `checkpoint` | Puntos de control y reanudación | C32, puntos de control |
| `gpu` | `needs.gpu`, métricas y parada temprana | C33, GPU y métricas |
| `trial` | Prueba corta | C34, recetas de entrenamiento |

### T6.2 Archivos y reglas de la carpeta del intento

**`state.json`.** `active_ms` es el tiempo activo consumido y `boot_ms`, la lectura del reloj de arranque que usa la sección 14.8.

```json
{"v":1,"run":"6f0c2b7e-8a41-4c1d-9e55-0b7a3f21c9d4","attempt":1,
 "state":"running","phase":"step:1","desired":"run","seq":42,
 "active_ms":412000,"at_ms":1798405782000,"boot_ms":88412000,"last_progress":null}
```

**`spec.json`.** La herramienta del chat recibe solo receta, parámetros y destino; Aether completa el resto antes de mostrar la tarjeta. En el ejemplo, `body` y `permit` aparecen abreviados: su contenido completo está en la sección 6.3 y en T6.9.

```json
{"spec":1,"run":"6f0c2b7e-8a41-4c1d-9e55-0b7a3f21c9d4","kind":"task","title":"compilar Aether",
 "project":"prj_aether","parent_run":null,"actor":"user","for_run":null,
 "data_class":"private","priority":"normal","not_before_ms":null,
 "recipe":{"name":"release-linux","sha":"sha256:…","body":{"recipe":1}},
 "params":{},"secrets":[],
 "code":{"commit":"a1b2c3d…","base":"9f8e7d6…","snapshot":"4c5d6e7…"},
 "machines":["mch_taller"],
 "chosen":{"machine":"mch_taller","why":"31 min y 0 USD",
           "discarded":[{"machine":"mch_pc","why":"hace falta Linux"}]},
 "permit":{"permit":1},"sig":null}
```

| Campo | Regla |
|---|---|
| `machines` | Únicas máquinas autorizadas. Una que no figure responde `denied` |
| `for_run` | Ejecución del agente que escribió el código; recibe el error de la compilación (C8, `/compilar`) |
| `secrets` | Solo nombres. El valor nunca se escribe aquí |
| `not_before_ms` | Hora antes de la cual no puede empezar |
| `priority` | `interactive`, `normal` o `background` |
| `equipment` (C23) | Instrucciones, skills y comandos aprobados para un agente: `path` y `sha` de cada archivo |
| `inputs` (C27) | Entradas resueltas a una versión exacta, con tamaño y huella |
| `store` (C27) | Almacén al que van salidas y puntos de control. Con `null` se quedan en la máquina |

`owner` y `epoch` no están en `spec.json`, porque cambian durante la vida de la ejecución; se transmiten al iniciar o delegar y se guardan en `owner.json` con el nombre de la unidad, `boot_id`, `spec_sha`, `resume_from` y `used`.

**Cómo se crea un intento.** `serve`, el proceso que atiende una conexión, sigue este orden:

1. Comprueba petición, aprobación, permisos de la máquina y `epoch`.
2. Si la carpeta del intento ya existe y la huella coincide, responde con su estado. Si no hay recibo ni `state.json` y la unidad está inactiva, vuelve a lanzar la unidad. Si la huella es otra, responde `conflict`.
3. Si no existe, prepara la carpeta con un nombre provisional, sincroniza archivos y carpeta con el disco y la publica con un solo renombrado, que falla si otro proceso la publicó antes.
4. Lanza la unidad `aether-<run>-<intento>.service`, sin reinicio automático, y responde `accepted`. La unidad no es de tipo `oneshot`, porque en ese tipo [`RuntimeMaxSec` no tiene efecto](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html).

**Cómo empieza `exec`.** Toma `lock`; si está ocupado, sale. Si hay recibo, sale sin hacer nada. Si ya hay `state.json`, no ejecuta ningún paso: sale y deja que el conciliador determine si corresponde `lost` tras comprobar inactividad y grupo vacío. En otro caso escribe `state.json` antes que cualquier otra cosa, lee los secretos y espera turno. En un contenedor esto requiere almacenamiento persistente y exclusión efectiva. En un ejecutor efímero se exige un único intento del proveedor; si no puede confirmarlo, no se repite automáticamente.

**Qué significa lo que se encuentra:**

| `receipt.json` | `state.json` | Unidad o `lock` | Significado |
|---|---|---|---|
| Existe | — | — | Terminó; el recibo dice cómo |
| No existe | — | Unidad activa o `lock` ocupado | En curso o en conciliación; consultar estado, no volver a lanzar |
| No existe | No existe | Unidad inactiva, grupo vacío y cerrojo libre | No ha empezado: repetir `start` la lanza |
| No existe | Existe | Unidad inactiva y grupo de procesos vacío | Se interrumpió: quien lo comprueba toma `lock`, vuelve a mirar si hay recibo y escribe uno con `outcome: lost` |

Un `boot_id` distinto prueba que la unidad de antes ya no está activa. `lock` libre no basta: el supervisor puede haber muerto y dejar vivo el programa hasta que el sistema vacíe el grupo.

**`stop`** es un JSON con `mode`, `grace_s` y `by`. **`inbox/`** (C23) recibe encargos y respuestas, un archivo por cada uno, publicado con un renombrado. Un agente interactivo arranca su propio host de terminales dentro de la unidad, con `AGENT_RADAR_TERMINAL_DIR` en la carpeta del intento, de modo que el host y el agente terminan con ella.

### T6.3 Claves de receta que añade cada unidad

Las claves del contrato 1 están en la sección 6.3. Estas llegan después, como campos opcionales. Hasta que se construya su unidad son un borrador, y una receta que las use se rechaza con el nombre de la clave.

| Clave | Unidad | Valor | Si falta |
|---|---|---|---|
| `agent` | C23 | `claude`, `codex`, `agy`, `gentle-shell` u `opencode` | Error en `kind: agent` |
| `task` | C23 | Encargo inicial | Error en `kind: agent` |
| `mode` | C23 | `interactive` (terminal) o `autonomous` (por turnos) | `interactive` a mano; `autonomous` desde un guion |
| `model`, `effort` | C23 | Los que admite ese CLI | Los que tenga configurados |
| `access` | C23 | `edit` o `read` | `edit` |
| `returns` | C23 | `findings`: lista de hallazgos (T6.4) | Entrega libre |
| `vars`, `secrets` | C23 | Como en un paso | Nada |
| `each` | C26 | En `kind: array`: `list` (parámetros de cada elemento) o `grid` (valores que se combinan), `allowFailed`, y `open` si admite elementos nuevos | Error en una serie |
| `limits.runs`, `.parallel` | C26 | Ejecuciones hijas que pueden crearse y cuántas a la vez | Error en una serie |
| `place` | C30, colocación completa | `groups`, `prefer` y `spill` (sección 9.2) | Los del proyecto o del usuario |
| `inputs[]` | C27 | `name`, `ref` y `mode` (`copy` o `mount`). Sin `ref`, la da la petición | Sin entradas |
| `env.image` | C27 | Imagen con su huella, con `env.kind: container` | Error en esa clase |
| `checkpoint` | C32 | `detector`, `everySecs`, `keepLast`, `keepBest`, `graceSecs` y `resume`, que vale `auto` (cualquier GPU compatible) o `same` (solo la misma) | No se reanuda solo |
| `needs.gpu` | C33 | `count`, `vendor`, `memoryClassGb`, `precision` y `cuda` (versión mínima) | Sin GPU |
| `metrics` | C33 | `select`: `name` y `goal` (`min` o `max`) | Sin comparación |
| `stopWhen[]` | C33 | `metric` con `is: "nan"`, `reaches` o `stalledSecs`; o `gpuUtilBelow` con `forSecs` | Nunca |
| `trial` | C34 | Prueba corta antes de un alquiler: `params` y `timeSecs` que sustituyen a los normales | Sin prueba; obligatoria en un alquiler largo con GPU (sección 11.5) |
| `delegated` | C39, puerta para agentes | Límites para pedir trabajos: `recipes`, `place`, `runs`, `parallel`, `timeSecs`, `cost` | Solo puede proponer |

- `ref` admite `path:<ruta>`, `run:<ejecución>/<salida>`, `ds:<nombre>@<versión>`, `gs://…` con generación fijada, `hf://…@<commit>` y `s3://…` (sección 10.4). Para Google se propone `kind: gcs`, disposición `files` y copia verificada por tamaño y huella. Una ruta sin versión resuelta o un montaje no admitido no son entradas válidas.
- En un agente, `limits.timeSecs` no cuenta la espera entre encargos ni la espera a una persona o a la cuota. La hora de fin de una máquina alquilada sigue corriendo.
- Una prueba corta es una ejecución hija y gasta dentro del mismo tope.
- Quedan para la fase 8 `env.file` (devcontainer y Nix) y las claves de los servicios: `kind: service`, `ports`, `health` y `restart`. También `members`, varios procesos coordinados en varias máquinas. Solo un servicio en una máquina propia podrá llevar `timeSecs: null`.

**Flujos (C41, formato declarativo; condicional).** En una receta `workflow`, cada elemento de `steps` lleva `id`, si hace falta `after` y `when`, y una sola acción. El significado está en la sección 19.

| Acción o condición | Claves |
|---|---|
| `run` | `recipe`, o una receta escrita dentro sin `recipe` ni `name`. Puede sustituir `code`, `needs`, `place`, `params`, `inputs` y `limits` |
| `assign` | `to` (paso del agente), `task`, `evidence` (pasos cuyo recibo se entrega) y `limits.timeSecs` |
| `repeat` | `max` (obligatoria), `until`, `steps` y `between` |
| `each` | `list` o `grid`, `run`, `parallel` y `allowFailed`. Crea una serie |
| `select` | `from` (paso `each`), `metric` y `goal` |
| `ask` | `question`, `show`, `options` y `offersFor`: pasos para los que se piden ofertas |
| `when`, `until` | `step` y un hecho por igualdad: `outcome`, `class`, `verdict`, `exit` o `answer`; o `metric` con `min` o `max`. Se combinan con `all` y `any` |

- Un paso de agente acaba cuando su encargo queda en `done`, aunque el agente siga vivo para otro.
- En `needs`, `limits` y `params` se cambian solo las claves escritas, y `null` anula una. `code`, `place` e `inputs` se sustituyen enteros.
- `code` admite `<paso>.code`, el último commit entregado por ese agente; `ref` admite `step:<paso>/<salida>`.
- `show` admite `<paso>.diff`, `.receipt`, `.findings`, `.metrics` y `cost`.
- `{{nombre}}` se sustituye por un parámetro y, en `each`, `{{item}}` por el elemento. Solo se admite en `task`, `question`, `params` e `inputs`, nunca en una orden.
- `limits.agentTurns` limita los turnos de agente de todo el flujo. Existen siempre las métricas `durationSecs`, `attempts` y `cost_micro`; en una serie, `ok` y `failed`; con `returns: findings`, `blockers`.

### T6.4 Contrato del programa

| Variable | Contenido | Unidad |
|---|---|---|
| `AETHER_RUN_ID`, `AETHER_ATTEMPT` | Identidad del intento | C9, supervisor |
| `AETHER_OUT` | Ruta de `out/` | C9 |
| `AETHER_PARAMS` | Ruta de un JSON con los parámetros; en una serie, los del elemento | C9 |
| `AETHER_REPORT` | Ruta de `report.ndjson` | C9 |
| `AETHER_DEADLINE` | Hora de fin en milisegundos, siempre anterior al corte del proveedor | C9 |
| `AETHER_STOP_FILE` | Ruta de `stop`: si existe, hay que guardar y salir | C9 |
| `AETHER_ONLY_TESTS` | Ruta de un JSON con las pruebas que deben repetirse; sin definir en la ejecución normal. Si el programa la ignora, se repite el paso entero | C9 |
| `AETHER_INPUT_<NOMBRE>` | Ruta local de cada entrada | C27 |
| `AETHER_CHECKPOINTS`, `AETHER_CHECKPOINT_EVERY_SECS` | Ruta de `ckpt/` e intervalo pedido | C32 |
| `AETHER_RESUME_FROM` | Punto de control que debe cargar; sin definir si empieza de cero | C32 |

El programa añade a `report.ndjson` una línea JSON por hecho:

```jsonl
{"type":"progress","done":412,"total":1030,"unit":"pruebas"}
{"type":"tests","passed":1027,"failed":["runs::reserve_twice","chat::panel_resize","git::merge_dirty"]}
{"type":"metric","name":"eval_loss","value":1.31,"step":10125}
{"type":"metric","name":"loss","value":null,"is":"nan","step":10126}
{"type":"checkpoint","path":"step-10125","step":10125,"complete":true}
{"type":"result","values":{"tests_failed":3},"summary":"3 pruebas fallidas"}
{"type":"result","findings":[{"severity":"blocker","file":"src/notas.rs","line":12,"text":"Se pierde el error al guardar"}]}
{"type":"phase","value":"waiting_user"}
{"type":"ask","id":"ask_3","kind":"permission","text":"Ejecutar npm install"}
{"type":"assignment","id":"asg_12","state":"done","outcome":"ok"}
```

- Las tres últimas solo las admite un agente (C23). `severity` es `blocker`, `major` o `minor`.
- Las pruebas fallidas salen de `tests` o, si el programa no la escribe, del análisis de la salida que Aether ya hace (`crates/aether-worktrees/src/verify.rs:134-145`).
- El supervisor añade la hora, y cuenta sin usarlas las líneas ilegibles o de más de 64 KiB. Todo el texto se trata como no confiable.
- `result` no decide si el trabajo salió bien. Lo deciden el código de salida y las salidas obligatorias.

### T6.5 Mensajes, reglas y errores del enlace

Una línea ocupa como máximo 1 MiB. El sobre es el del host de terminales: `rid`, `op`, `ok`, `result` o `error` (`src-tauri/src/terminal/host.rs:416`, `:429-430`).

```jsonl
{"rid":1,"op":"hello","min":1,"max":1,"client":"aether","registry":"reg_7d20","now_ms":1798405194000}
{"rid":1,"ok":true,"result":{"use":1,"min":1,"max":1,"machine":"mch_taller","host_id":"hst_4b","state_id":"st_5e1f","boot_id":"b7c1…","now_ms":1798405194200,"rules_rev":3,"caps":["git","systemd"]}}
{"rid":2,"op":"probe","want":["mem.total"]}
{"rid":2,"ok":true,"result":{"facts":[{"key":"mem.total","value":16384,"unit":"MB","origin":"measured","by":"aether-node","at_ms":1798405194300,"valid_ms":86400000,"why_unknown":null}]}}
{"rid":3,"op":"put","what":"rules","revision":4,"projects":{"prj_aether":{"uses":["build"],"max_data_class":"private"}},"limits":{"max_runs":1}}
{"rid":3,"ok":true,"result":{"state":"stored","revision":4}}
{"rid":4,"op":"put","what":"file","sha":"sha256:…","bytes":73400320}
{"rid":4,"ok":true,"result":{"state":"needed","upload":"up_91","offset":0}}
{"rid":5,"op":"start","run":"6f0c…","attempt":1,"epoch":1,"now_ms":1798405195000,"used":{"attempts":0,"active_s":0,"spent_micro":0},"resume_from":null,"spec_sha":"sha256:…","spec":"{\"spec\":1}","approval":{"approval":1}}
{"rid":5,"ok":true,"result":{"state":"accepted","unit":"aether-6f0c2b7e-1.service","seq":1}}
{"rid":6,"op":"status","run":"6f0c…","attempt":1,"epoch":1}
{"rid":6,"ok":true,"result":{"state":"running","phase":"step:1","desired":"run","alive":true,"seq":43,"epoch":1,"receipt_sha":null}}
{"rid":7,"op":"list","since_ms":0}
{"rid":7,"ok":true,"result":{"attempts":[{"run":"6f0c…","attempt":1,"epoch":1,"state":"running","seq":43}],"next":null}}
{"rid":8,"op":"events","run":"6f0c…","attempt":1,"after":42,"max":100}
{"rid":8,"ok":true,"result":{"events":[{"seq":43,"at_ms":1798405800000,"type":"usage","cpu_pct":88,"mem_mb":6554,"disk_free_mb":143360,"disk_io_mb":210,"net_mb":3,"gpu":[]}],"last":43}}
{"rid":9,"op":"cancel","run":"6f0c…","attempt":null,"epoch":1,"mode":"stop","grace_s":300,"by":"user"}
{"rid":9,"ok":true,"result":{"desired":"stop","state":"stopping"}}
{"rid":10,"op":"fetch","run":"6f0c…","attempt":1,"name":"receipt.json","offset":0,"max":65536}
{"rid":10,"ok":true,"result":{"bytes":2311,"sha":"sha256:…","offset":0,"eof":true,"data":"eyJyZWNlaXB0Ijox…"}}
{"rid":11,"op":"forget","run":"6f0c…","attempt":1,"receipt_sha":"sha256:…"}
{"rid":11,"ok":true,"result":{"freed_bytes":73400320,"kept":["receipt.json"]}}
{"rid":12,"op":"plan.put","plan_id":"pln_31","epoch":2,"plan_sha":"sha256:…","plan":"{\"plan\":1}"}
{"rid":12,"ok":true,"result":{"state":"open","plan_id":"pln_31","revision":1}}
{"rid":13,"op":"plan.get","plan_id":"pln_31","after_revision":1}
{"rid":13,"ok":true,"result":{"state":"open","revision":7,"runs":[{"run":"6f0c…","state":"active","desired":"run","epoch":2,"attempt":1,"revision":5}],"schedules":[],"rentals":[]}}
{"rid":14,"op":"plan.change","plan_id":"pln_31","change":"withdraw"}
{"rid":14,"ok":true,"result":{"state":"withdrawn","existed":true,"revision":8}}
{"rid":15,"op":"plan.change","schedule_id":"sch_7c","change":"pause"}
{"rid":15,"ok":true,"result":{"state":"paused","revision":2}}
{"rid":16,"ok":false,"error":{"code":"denied","reason":"old_epoch","text":"Otro responsable dirige esta ejecución","epoch":2}}
```

| Operación | Reglas que completan la sección 6.5 |
|---|---|
| `hello` | Si cambia `state_id`, el disco de estado es otro y `not_found` deja de probar nada. Una diferencia de más de 2 minutos entre relojes se marca «reloj dudoso» (propuesta) |
| `probe` | Sin `want`, devuelve todos los datos que la máquina sabe medir |
| `put` | Repetirla devuelve `needed`, `partial` (con `offset`) o `stored`. Un secreto y un archivo grande viajan por `recv <id>`. `node` instala el programa nuevo en otra carpeta; se usa desde la conexión siguiente |
| `put` con `rules` | Se envía en el alta o desde «Permisos», nunca junto a `start`. Una `revision` igual o menor no cambia nada |
| `start` | `spec` viaja como texto, para calcular la huella sobre los mismos bytes. La identidad es ejecución, intento y `spec_sha`; `epoch` y `now_ms` pueden cambiar al repetir |
| `status`, `list`, `events` | Solo leen. Tipos de suceso: `state`, `phase`, `progress`, `tests`, `metric`, `checkpoint`, `ask`, `assignment`, `usage` y `notice` |
| `cancel` | Ver la tabla siguiente |
| `fetch` | Por encima de 256 KiB devuelve `send <id>` en lugar de `data` |
| `forget` | Exige la huella del recibo, que prueba que quien pide ya lo tiene. No borra salidas sin recoger. Después, `status` responde `ended` con `forgotten: true`. Con `pairing: true` y sin `run`, retira la clave de esa conexión: es el último mensaje de una baja |
| `plan.put` | Responde `open` cuando el plan está guardado en disco, no falta nada y el temporizador está activo |
| `plan.get` | Devuelve el estado del plan y las filas del responsable (ejecuciones, horarios y alquileres) con su `revision` |
| `plan.change` | `withdraw` retira un plan; `pause`, `resume` y `end` actúan sobre un horario |

| `cancel` con `mode` | Efecto |
|---|---|
| `stop` | Pide parar, espera `grace_s` y después mata el grupo de procesos |
| `suspend` | Igual, y el intento acaba en `suspended`, listo para reanudarse |
| `kill` | No espera |
| `withdraw` | Solo retira un intento que sigue en la cola: `refused`, con `reason: withdrawn`. Si ya salió de la cola, no cambia nada y devuelve su estado |

- **Intento que no existe o no empezó.** La máquina crea su carpeta, o toma `lock`, y escribe un recibo `refused`. Un `start` retrasado encuentra ese recibo y ya no puede empezar.
- **`cancel` sin `attempt`.** Lo recibe el responsable de la ejecución. Guarda `desired: stop` en disco antes de contestar, no crea más intentos y repite la orden a la máquina hasta tener el recibo.
- **Responsable sin respuesta.** La persona puede detener el intento directamente en la máquina que lo ejecuta, con el `epoch` vigente. Un intento detenido por una persona nunca se repite solo.
- **`used`.** Lo consumido por los intentos anteriores: número, segundos activos y dinero. La máquina aplica el permiso menos `used`. Si el intento perdido llevaba horas sin contacto, se cuenta como consumido todo el tiempo hasta su final probado.
- **`epoch`.** La máquina guarda el mayor recibido para cada ejecución, aunque aún no tenga ningún intento suyo. Rechaza `start`, `cancel`, `put` y `plan.put` con uno menor y contesta a las consultas con el vigente. Un responsable nuevo consulta primero a todas las máquinas del plan con su `epoch` y repite con él las órdenes pendientes; si no lo hiciera, las del responsable anterior quedarían rechazadas y nadie las repetiría.
- **Retirada de un plan desconocido.** La máquina anota la retirada y rechazará ese plan si llega más tarde. Con `existed: false`, el PC vuelve a decidir; con `true`, el responsable deja de crear intentos y lo que está en marcha termina.
- **Temporizadores.** `plan.put` activa uno de usuario que ejecuta `aether-node tick`, cada dos minutos (propuesta) y al arrancar, y que se desactiva cuando no queda ningún plan abierto. Cada unidad ejecuta también `tick` al terminar, con [`ExecStopPost`](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html), que se aplica aunque el servicio acabe de forma inesperada. Si el responsable es otra cuenta u otra máquina, se entera en su consulta siguiente.
- **`usage`.** Resume un minuto. Cada elemento de `gpu` lleva `util_pct`, `mem_mb`, `temp_c` y `watts`; lo que no se puede medir es `null`.

**Códigos de error**, lista cerrada:

| Código | Significado | Qué hace quien pide |
|---|---|---|
| `bad_request` | Mensaje mal formado o clave desconocida | Es un defecto: no repetir |
| `unsupported` | Versión u operación no admitida | Ofrecer la actualización del nodo |
| `denied` | Negado. `reason`: `not_listed` (máquina fuera de la lista), `no_grant` (proyecto sin permiso), `data_class`, `rules` (límite del equipo), `old_epoch` u `other_registry` | Mostrar el motivo; no buscar otra vía |
| `conflict` | Mismo intento con otro contenido | No repetir; mostrar ambas huellas |
| `not_found` | La máquina comprueba en su disco que ese intento no existe | Repetir el mismo envío; antes de usar otra máquina, `cancel` |
| `missing` | Falta código, entrada, secreto o herramienta; se nombra en `what` | Enviarlo y repetir |
| `no_space` | Disco por debajo del mínimo | Limpiar o elegir otra máquina |
| `expired` | El permiso venció antes de empezar | Pedir otra aprobación |
| `busy` | Otra operación usa ese intento | Repetir con espera |
| `internal` | Fallo del nodo; no se sabe qué quedó hecho | `status` antes de cualquier otra cosa |

**Órdenes que admite la clave SSH.** La línea autorizada en la máquina es `restrict,command="/ruta/aether-node gate --client <id>"`. `gate` lee la orden pedida en [`SSH_ORIGINAL_COMMAND`](https://man.openbsd.org/sshd.8), la compara con esta lista y nunca la entrega a un intérprete de órdenes.

| Orden | Uso |
|---|---|
| `serve` | Mensajes de este apartado |
| `recv <id>`, `send <id>` | Un bloque de datos ya anunciado por `put` o `fetch` |
| `attach <run>` | Une la entrada y la salida estándar con la terminal de ese intento |
| `git-receive-pack`, `git-upload-pack` | Solo sobre el repositorio sin copia de trabajo de un proyecto permitido |

El repositorio de cada proyecto lleva esta configuración. Según la nota técnica recuperada, con Git 2.52 se comprobó el 27-12-2026, en repositorios locales de prueba, que acepta escribir en `refs/aether/in/`, rechaza `refs/heads/` y `refs/aether/out/` y solo enseña `refs/aether/out/` a quien lee. El tamaño máximo es una propuesta.

```ini
[receive]
  fsckObjects = true
  maxInputSize = 2g
  hideRefs = refs/
  hideRefs = !refs/aether/in/
[uploadpack]
  hideRefs = refs/
  hideRefs = !refs/aether/out/
```

Git [rechaza un envío que intente cambiar una referencia oculta](https://git-scm.com/docs/git-config).

### T6.6 Interfaz de los controladores

Un controlador es el código que ejecuta un intento. Todos implementan la misma interfaz de Rust:

```rust
trait Driver {
    fn describe(&self) -> Caps;                                  // qué sabe hacer, sin efectos
    fn check(&self, spec: &Spec) -> Checked;                     // acepta o dice qué falta
    fn start(&self, spec: &Spec, key: &AttemptKey) -> Started;   // Handle | Unconfirmed
    fn find(&self, key: &AttemptKey) -> Found;                   // Handle | Absent | Unknown
    fn watch(&self, h: &Handle, from: Cursor) -> Batch<Event>;
    fn signal(&self, h: &Handle, s: Signal) -> Ack;              // Stop{grace} | Kill | Suspend
    fn collect(&self, h: &Handle, files: &[FileRule]) -> Receipt;
    fn forget(&self, h: &Handle) -> Ack;
}
```

`Unconfirmed` y `Unknown` obligan a tratar una respuesta perdida: el compilador no permite confundirla con «no existe». Repetir `start` con la misma clave nunca crea dos procesos.

| Controlador | Dónde corre | Qué ejecuta | Unidad |
|---|---|---|---|
| `process` | En `aether-node`, y es el único que incluye | Los pasos de una receta | C9 |
| `agent` | Programa aparte: `aether-tui --agent-run <carpeta del intento>`, que el nodo lanza dentro de la unidad como un proceso más y que usa el contrato de T6.4 | Un CLI, por turnos o en terminal | C23 |
| `executor` | En el PC o en la máquina responsable | Un trabajo en un servicio externo (T6.7) | C7, GitHub Actions |

### T6.7 Interfaces de los proveedores

```rust
trait MachineProvider {                                          // alquila máquinas
    fn check(&self) -> Result<Account>;                          // versión, sesión y límites de la cuenta
    fn offers(&self, needs: &Needs) -> Result<Vec<Offer>>;       // con precio, fecha y confianza
    fn create(&self, r: &CreateMachine) -> Result<Rental>;       // oferta, etiqueta, hora de fin y acción
    fn find(&self, token: Option<&str>) -> Result<Vec<Rental>>;  // sin etiqueta: todo lo creado por Aether
    fn stop(&self, id: &ExternalId) -> Result<Rental>;           // estado observado, no «orden enviada»
    fn delete(&self, id: &ExternalId) -> Result<Rental>;
}
trait Executor {                                                 // ejecuta un trabajo completo
    fn check(&self) -> Result<Account>;
    fn plan(&self, spec: &Spec) -> Result<Planned>;              // coste máximo y lo que no puede cumplir
    fn submit(&self, p: &Planned, token: &str) -> Result<ExternalId>;
    fn find(&self, token: Option<&str>) -> Result<Vec<Job>>;
    fn status(&self, id: &ExternalId) -> Result<Job>;
    fn logs(&self, id: &ExternalId, from: Cursor) -> Result<Lines>;
    fn cancel(&self, id: &ExternalId) -> Result<Job>;
    fn collect(&self, id: &ExternalId, files: &[FileRule]) -> Result<Vec<Artifact>>;
}
```

Cada proveedor es, además, una fila de datos. Sus valores están en la sección T13.

| Campo | Significado |
|---|---|
| `contract` | `machine` o `executor` |
| `max_trust` | Confianza más alta que puede recibir una de sus ofertas: `known_cloud` o `market` |
| `hard_stop` | Quién corta a la hora de fin: `provider`, `guest` (solo la propia máquina) o `none` |
| `end_action` | Acciones que admite a esa hora: `stop`, `delete` |
| `money_cap` | Si el proveedor tiene un tope en dinero y de qué tipo |
| `stop_ends_compute_charge` | Si detener acaba con el cobro de la máquina |
| `find_by_token`, `create_idempotent` | Si se puede buscar por etiqueta y si repetir la creación con la misma etiqueta no crea otra |
| `containers_only`, `os` | Si solo admite contenedores, y sistemas disponibles |

Reglas comunes:

- **Recibo a salvo antes de borrar.** El recibo, el final del registro y los commits de un agente son siempre salida obligatoria, aunque la receta no declare ninguna. `delete` automático exige que estén comprobados en un almacén. En máquinas con estado se programa `stop`, nunca `end_action: delete` anticipado, y se cuenta el disco retenido. El fin forzoso de un ejecutor efímero no es un borrado controlado por Aether (T14.3).
- **Un solo intento.** Aether desactiva los reintentos del destino. En Hugging Face Jobs, [el límite de tiempo se aplica a cada intento](https://huggingface.co/docs/hub/jobs-configuration), así que se pide siempre uno, con `--timeout` y `--scheduling-timeout`, cuya suma no pasa de `deadline_ms`.
- **RunPod** se trata como `Executor`: recibe la petición al arrancar, no admite SSH y deja todo en el almacén, sin el cual no se alquila. Se envía siempre `restarts` con `policy: NEVER` y `terminateOnExit: true`, además de `stopAt`, porque la política normal [vuelve a arrancar el contenedor al salir, y `stopAt` detiene sin borrar](https://docs.runpod.io/pods/pod-lifecycle.md).
- **Google.** Detener o suspender [borra la hora de fin](https://docs.cloud.google.com/compute/docs/instances/limit-vm-runtime). Antes de volver a encender se fija otra, dentro del mismo permiso.
- **Huella SSH.** Si el proveedor no la da por un canal seguro, `host_key` es `null` y Aether no se conecta por SSH.
- **Creación sin respuesta.** Tras `unknown_outcome` solo se usa `find`. Se exige la prueba de ausencia de T13.3: dos respuestas vacías tras el plazo de la operación más 10 minutos y una garantía de visibilidad aplicable. Hasta entonces no se vuelve a crear. Cuando se pueda repetir se conservará la misma clave; una garantía de idempotencia solo vale dentro del alcance y plazo documentados por el proveedor.

| Código | Significado | Repetición |
|---|---|---|
| `unsupported` | El destino no puede cumplir la petición | No |
| `denied` | Sesión o permisos insuficientes | No; `needs_user` |
| `quota` | Límite o saldo de la cuenta | No; `needs_user` |
| `no_capacity` | Sin máquinas ahora | Otra oferta autorizada, o esperar |
| `not_found` | El destino confirma que no existe | La operación original |
| `retryable` | Fallo temporal y sin efectos | Con espera |
| `unknown_outcome` | No se sabe si se hizo | Solo `find`; nunca `create` ni `submit` |

Un código desconocido, una salida ilegible o un programa que se cuelga al crear equivalen a `unknown_outcome`. Un proveedor escrito por terceros como programa externo queda para la fase 8 (sección 29.1).

### T6.8 Recibo

```json
{"receipt":1,"run":"6f0c2b7e-8a41-4c1d-9e55-0b7a3f21c9d4","attempt":1,"kind":"task",
 "title":"compilar Aether","parent_run":null,"for_run":null,"owner":"mch_pc","epoch":1,"actor":"user",
 "project":"prj_aether","data_class":"private","spec_sha":"sha256:…",
 "recipe":{"name":"release-linux","sha":"sha256:…"},
 "code":{"commit":"a1b2c3d…","commit_ms":1798390000000,"base":"9f8e7d6…","snapshot":"4c5d6e7…",
         "publishable":false},
 "machine":{"id":"mch_taller","name":"taller","trust":"own","os":"linux","arch":"x64",
            "node":"0.1.0","boot_id":"b7c1…"},
 "env":{"kind":"native","env_id":"sha256:…","pinned":true,"cache":"warm",
        "env_seen":{"rustc":"1.93.0","libc":"glibc 2.39","os":"ubuntu 24.04"},
        "locks":{"src-tauri/Cargo.lock":"sha256:…"}},
 "built_on":"linux-x64","tested_on":null,
 "outcome":"ok","class":null,"verdict":null,"reason":null,
 "failed_tests":[],"base_failed_tests":null,
 "steps":[{"name":"cargo","run":["cargo","build","--release","--locked","--bin","aether-tui"],
           "on":"prepared","tests":false,"exit_code":0,"outcome":"ok","ms":1090000}],
 "outputs":[{"name":"exe","path":"src-tauri/target/release/aether-tui","bytes":14680064,
             "sha256":"sha256:…","policy":"bring","state":"ready","expires_ms":null}],
 "undeclared":{"files":0,"bytes":0},"result":null,"metrics":{},"checkpoint":null,"resume_from":null,
 "used":{"attempts":0,"active_s":0,"spent_micro":0},
 "times":{"accepted_ms":1798405200000,"ended_ms":1798406480000,"queue_ms":70000,"prepare_ms":100000,
          "run_ms":1090000,"collect_ms":20000,"recheck_ms":0,"suspended_ms":0,"clock":"ok"},
 "peaks":{"mem_mb":6554,"vram_mb":null,"disk_mb":18200},
 "limits":{"time_s":5400,"idle_s":600,"log_mb":64,"enforced":["time","log","memory"]},
 "cost":{"currency":"USD","estimated_micro":0,"basis":"estimated"},
 "secrets":[],"log":{"bytes":913408,"truncated":false},"report_bad_lines":0,"leftover_processes":0,
 "sig":null}
```

| Campo | Regla |
|---|---|
| `owner`, `epoch` | Los del último `start` aceptado. Los vigentes están en `runs` |
| `outcome`, `class`, `verdict`, `reason` | Las palabras de la sección 8.3 y de T8.3 |
| `built_on`, `tested_on` | `sistema-arquitectura`. `tested_on` se rellena si el intento acabó en `ok` y ejecutó algún paso con `tests: true`; con `null` se muestra «compilado, sin probar». Aether marca así los pasos de `project:verify.quick` y `project:verify.full`; ni el alcance de ambos ni la identidad del archivo probado se deducen solo de este campo |
| `failed_tests` | Pruebas que fallaron; `null` si no se conocen |
| `base_failed_tests` | Pruebas que ya fallaban en el commit base; `null` si no se comprobó o no se conocen |
| `code.commit_ms` | Fecha del commit. En un horario indica con qué versión de la rama se trabajó |
| `code.publishable` | Falso si hubo cambios sin confirmar |
| `env.cache` | `warm` (copia preparada), `cold` (vacía o descartada) o `none` |
| `steps[].on` | `prepared`, `clean` o `base`: copia preparada, copia limpia o commit base |
| `metrics` | Por nombre, `last` y `best`, con su paso |
| `times.clock` | `ok` o `doubtful`, reloj dudoso (sección 14.8) |

Un recibo `lost` o `refused` escrito por `serve` o `tick` usa el mismo formato, con `null` en lo que no se conoce. En Actions, el PC construye el recibo a partir de la evidencia que recoge del servicio. En Jobs y RunPod, el supervisor debe subirlo antes de salir para que el PC o el responsable pueda recogerlo más tarde. El estado del proveedor no sustituye ese recibo. El recibo de verificación actual contiene commit, pruebas fallidas y resultado, pero no entorno ni salidas (`crates/aether-worktrees/src/verify.rs:149-158`); C9 lo amplía a este formato.

### T6.9 Aprobación, permiso, plan, horario y política

**Aprobación.**

```json
{"approval":1,"run":"6f0c2b7e-8a41-4c1d-9e55-0b7a3f21c9d4","spec_sha":"sha256:…",
 "by":"user","via":"card","policy_sha":null,"at_ms":1798405190000,"expires_ms":1798491590000}
```

| `by` | Quién autoriza |
|---|---|
| `user` | La persona, con `via: card` (tarjeta Sí/No) o `via: authorize` (tarjeta «Autorizar») |
| `policy` | La política aplicada, identificada con `policy_sha` |
| `run:<id>` | Un flujo o unos límites delegados que ya se aprobaron |
| `schedule:<id>` | Un horario aprobado por su huella |

**Permiso.** El primero corresponde al trabajo del ejemplo, en una máquina propia. El segundo ilustra el adaptador opcional de C29: un trabajo de dos horas en Hugging Face Jobs con una GPU L4, a [0,80 USD por hora](https://huggingface.co/docs/hub/jobs-configuration) el 27-12-2026 y con un margen del 10 %. Los 8.100 segundos de máquina incluyen 15 minutos adicionales a las dos horas activas: 2,25 × 0,80 × 1,10 = 1,98 USD.

```json
{"permit":1,"run":"6f0c2b7e-8a41-4c1d-9e55-0b7a3f21c9d4","policy_sha":"sha256:…",
 "time":{"run_active_s":5400,"recheck_s":0,"stop_grace_s":300,"machine_total_s":null,
         "deadline_ms":1798497290000},
 "money":null,"retries":{"infrastructure":2,"code":0},"effects":"none",
 "on_wait_user_s":null,"retention_h":null}
```

```json
{"permit":1,"run":"c41d7a90-2b6e-4f13-8a75-9d0e6b1f2a38","policy_sha":"sha256:…",
 "time":{"run_active_s":7200,"recheck_s":0,"stop_grace_s":300,"machine_total_s":8100,
         "deadline_ms":1798416890000},
 "money":{"currency":"USD","max_micro":1980000,"rate_micro_h":800000,"fixed_micro":0},
 "retries":{"infrastructure":0,"code":0},"effects":"none",
 "on_wait_user_s":900,"retention_h":null}
```

| Campo | Regla |
|---|---|
| `run_active_s`, `retries` | Salen de `limits.timeSecs` y `retry`. Valen para toda la ejecución, no para cada intento |
| `recheck_s` | Tiempo propio de las comprobaciones tras un fallo (`limits.recheckSecs`) |
| `machine_total_s` | Tiempo total de la máquina o del trabajo alquilado, con su preparación. En una máquina propia, `null` |
| `retention_h` | Horas que se conserva el disco de una máquina alquilada ya detenida. Si no hay disco que conservar, `null` |
| `deadline_ms` | Hora de la aprobación, más la espera máxima, más `machine_total_s` o, si es `null`, la suma de los demás tiempos. Después de esa hora nada de la ejecución puede seguir en marcha. La espera máxima es de 24 horas en una máquina propia (propuesta) y la que muestre la tarjeta en una alquilada: una hora en el ejemplo. En un agente o un flujo que espera a una persona es la caducidad que muestra la tarjeta |
| `money` | `null` prohíbe gastar. Las cifras se calculan en la sección 13 |
| `on_wait_user_s` | Espera a una persona antes de suspender: 900 en una máquina alquilada; `null` en una propia, sin límite mientras nadie espere su memoria |
| `provision` (C37, RunPod) | Llegará con esa unidad, con la forma `{"provider":"runpod","max":1,"secret":"<nombre>"}`. Ausente o `null`, el responsable no puede crear una máquina de sustitución; permitirlo depende de la pregunta P8 |

La máquina calcula lo que queda como `deadline_ms − now_ms`, con la hora que envía quien pide, y lo cuenta con un reloj que no se detiene al suspender el equipo. Así una hora mal puesta en la máquina no alarga el permiso.

**Plan (borrador hasta C24).** `runs` contiene siempre `spec`, `approval`, `epoch`, `used` y la máquina: el responsable los necesita para crear otro intento.

```json
{"plan":1,"plan_id":"pln_31","from":"mch_pc","to":"mch_taller_planes","until_ms":1798497290000,
 "runs":[{"run":"6f0c2b7e-8a41-4c1d-9e55-0b7a3f21c9d4","attempt":1,"action":"adopt","epoch":2,
          "machine":"mch_taller","spec_sha":"sha256:…","spec":"{\"spec\":1}","approval":{"approval":1},
          "used":{"attempts":0,"active_s":0,"spent_micro":0}}],
 "schedules":[],"policy_sha":"sha256:…","policy":"{\"policy\":1}",
 "answers":[{"kind":"permission","tool":"git.commit","answer":"allow"}],
 "notify":true}
```

`action` es `adopt` para lo que ya corre y `start` para lo que falta por empezar. `policy` es la política aprobada, con la que el responsable comprueba proveedores y límites. `answers` son las respuestas que el responsable puede dar sin preguntar. En la fase 4 un plan contiene ejecuciones sueltas, series o agentes; los flujos llegan con C42, el motor.

**Horario (borrador hasta C26).** El significado de cada campo está en la sección 19.6.

```json
{"schedule":1,"id":"sch_7c","project":"prj_aether","title":"verificación nocturna",
 "recipe":"project:verify.full","recipe_sha":"sha256:…","params":{},"limits":{"timeSecs":7200},
 "data_class":"private","code":{"branch":"develop"},"machine":"mch_taller",
 "when":{"calendar":"Mon..Fri *-*-* 03:00:00","zone":"Europe/Madrid"},
 "missed":"one","startWithinSecs":14400,"expires":"2027-03-31","state":"active"}
```

`when` se convierte en un temporizador de usuario de systemd: `OnCalendar`, que [admite una zona horaria](https://www.freedesktop.org/software/systemd/man/latest/systemd.time.html), y `Persistent`, que [recupera una cita perdida](https://www.freedesktop.org/software/systemd/man/latest/systemd.timer.html) si `missed` es `one`. El temporizador ejecuta `aether-node tick --schedule <id>`. La pareja de horario y hora prevista es única, de modo que una cita no se lanza dos veces.

**Política.** Es el archivo `compute.json`, en la carpeta de configuración del usuario. El ejemplo reúne todas las unidades: `default_machine` se lee desde C16 (elección sencilla), `without_card` desde C22 («Ejecutar en»), `rent` y `limits` desde C28 (dinero) y `place` desde C30 (colocación completa).

```json
{"policy":1,
 "default_machine":{"prj_aether":"mch_taller"},
 "without_card":{"machines":["mch_taller"],"rent":{"currency":"USD","max_micro":0}},
 "rent":{"providers":["gce"],"max_live":1,"max_hours":12,"interruptible":false,
         "credits":{"mode":"covered_estimate","max_age_secs":3600,"buffer_micro":5000000,
                    "currency":"USD","require_hard_cap":true}},
 "limits":[{"scope":"plan","period":"total","currency":"USD","max_micro":10000000},
           {"scope":"global","period":"day","currency":"USD","max_micro":12000000},
           {"scope":"global","period":"month","currency":"USD","max_micro":60000000}],
 "place":{"default":{"groups":[["pc","own"],["cloud"]],"prefer":["time","cost"],
                     "spill":{"on":"wait","waitSecs":1800}},
          "projects":{"prj_aether":{"groups":[["own"],["cloud"]],"prefer":["time","cost"],
                                    "spill":{"on":"wait","waitSecs":1800}}}}}
```

| Clave | Valores |
|---|---|
| `limits[].scope` | `global`, `plan` (cada plan o ejecución raíz), `plan:<id>` o `project:<id>` |
| `limits[].period` | `day` (últimas 24 horas), `month` (mes natural) o `total` |
| `without_card.machines` | Solo cuentas sin sesiones, claves ni secretos (sección 13.8) |
| `rent.providers` | Lista de adaptadores permitidos. `gce` es Compute Engine. Para el ejemplo opcional de Jobs hay que aprobar `hf` aparte |
| `rent.credits.mode` | `off`: no imputar créditos; `prefer`: estimarlos sin reducir el bruto; `covered_estimate`: exigir cobertura estimada completa |
| `max_age_secs`, `buffer_micro`, `currency` | Antigüedad máxima de la lectura y cantidad apartada una sola vez por presupuesto en esa moneda. Una hora y 5 USD son ejemplos, no una garantía de actualidad |
| `require_hard_cap` | Si es verdadero, exigir bloqueo externo de todo cargo no cubierto. Ni el corte de tiempo ni el margen lo sustituyen |

Sin ningún tope `global` en la moneda del alquiler no se puede reservar dinero. En este ejemplo conservador, **Google está seleccionado pero no se lanzaría**: falta demostrar el bloqueo externo. Cambiar esta exigencia requiere otra aprobación. En ausencia de política aprobada no se concede permiso de alquiler. La política no contiene credenciales, saldos ni concesiones futuras.

### T6.10 Casos de prueba compartidos

Los ejemplos válidos e inválidos de cada formato se guardan como archivos que usan las pruebas del PC y las del nodo (sección 23.5). Como mínimo, deben incluir estos:

| Caso | Resultado esperado |
|---|---|
| Receta con `recheck` y `effects: external` | Se rechaza |
| Receta con `timeSecs: null` en una tarea | Se rechaza |
| Receta con una clave de una unidad que la máquina no anuncia | No se envía; se nombra la clave |
| Segundo intento en otra máquina, con `used` de 5 horas y un permiso de 8 | Dispone de 3 horas |
| `start` o `cancel` con un `epoch` menor que el guardado | `denied`, `old_epoch` |
| `start` repetido con otro `now_ms` | Devuelve el estado; no crea nada |
| `start` tras un `cancel` del mismo intento | Devuelve el recibo `refused` |
| Clave desconocida en un recibo | Se conserva y no se usa |

[Volver al índice](#indice)

---

<a id="t7"></a>

## T7. Esquema de la base de datos

Este apartado contiene el SQL de `runs.db`, separado por la unidad de trabajo que añade cada parte (sección 26), y la reserva de dinero. Todo es propuesta. La reserva usa `->>` y `json_each`, incluidos en la versión de SQLite que Aether compila consigo (`src-tauri/Cargo.toml:25`). La lista de tablas, quién las escribe y cuánto se conservan están en la sección 7; el significado de los estados, en las secciones 8 y T8.

### T7.1 Reglas del esquema

- Los tiempos terminan en `_ms` (milisegundos desde 1970, UTC). El dinero es un entero de millonésimas con su moneda.
- Las columnas con JSON se llaman `body`, `caps`, `rules`, `marks` o `resources`, o llevan un comentario.
- Estados, clases y motivos son texto que valida Rust. SQL solo contiene reglas que no cambiarán: un único intento vivo, un final con resultado y dinero no negativo.
- Un paso solo hace referencia a tablas de C6 (base de ejecuciones) o de unidades de las que la suya depende (sección 27). Por eso dos pasos independientes se pueden aplicar en cualquier orden.
- Si una unidad necesita antes una tabla que aquí figura en otra, la crea la primera que se integre, con la misma definición, y el paso de la otra no la repite. Es el caso de `stores`, que declara C27 y usan Google (C31), Hugging Face Jobs (C29), los puntos de control (C32) y los motores de copia (C35), y de `data_versions` y `data_places`, que usan las recetas de entrenamiento (C34) y el catálogo (C36).
- Aether crea `project_id` la primera vez que un proyecto se usa en una ejecución. No lo deduce del nombre ni de la ruta: dos proyectos con el mismo nombre no comparten permisos ni historial.

**Versión.** `user_version` vale 100 × compatibilidad + paso. El número de paso se asigna al integrar cada unidad, en el orden real, así que aquí no figura. Añadir tablas, o columnas opcionales, solo sube el paso.

| Lo que encuentra un programa al abrir | Qué hace |
|---|---|
| `application_id` distinto de `1097159278` y de 0 | Rechaza el archivo: no es suyo |
| Misma compatibilidad y paso menor | Aplica los pasos que faltan, en una transacción |
| Misma compatibilidad y paso mayor | Lee y escribe con normalidad; no toca las tablas que no conoce ni baja el número |
| Compatibilidad mayor | Abre solo para leer y pide actualizar |
| Compatibilidad menor | Migra, solo si no hay intentos vivos, después de hacer una copia |

Para que la segunda y la tercera fila sean ciertas, toda columna nueva admite `NULL` o tiene valor por defecto, y toda escritura nombra sus columnas.

### T7.2 Tablas por unidad

```sql
PRAGMA application_id = 1097159278;   -- 0x4165526E
PRAGMA foreign_keys = ON;             -- en cada conexión

-- C6: ejecuciones, intentos, código y medidas
CREATE TABLE run_specs(
  spec_sha TEXT PRIMARY KEY,           -- SHA-256 de los bytes exactos de body
  doc TEXT NOT NULL DEFAULT 'run',     -- run | plan | schedule | policy
  body TEXT NOT NULL,                  -- el documento, tal como viaja o se aplicó
  recipe TEXT, recipe_sha TEXT,
  approval TEXT,                       -- JSON de la aprobación (sección 6.9)
  approved_by TEXT, approved_ms INTEGER) STRICT;

CREATE TABLE runs(
  run_id TEXT PRIMARY KEY,             -- UUID creado por quien pide
  kind TEXT NOT NULL, title TEXT NOT NULL, project_id TEXT,
  parent_run TEXT REFERENCES runs ON DELETE CASCADE, child_key TEXT,
  root_run TEXT NOT NULL,              -- ella misma o, si es hija, la serie, el flujo o la principal
  plan_id TEXT,                        -- plan entregado que la incluye
  schedule_id TEXT, fire_ms INTEGER,   -- horario y hora prevista de la cita
  spec_sha TEXT NOT NULL REFERENCES run_specs,
  data_class TEXT NOT NULL DEFAULT 'private',  -- public | private | restricted
  priority TEXT NOT NULL DEFAULT 'normal',     -- interactive | normal | background
  owner TEXT NOT NULL,                 -- máquina que decide el paso siguiente
  epoch INTEGER NOT NULL DEFAULT 1,    -- sube con cada cambio de owner
  actor TEXT NOT NULL,                 -- user | run:<id> | schedule:<id>
  desired TEXT NOT NULL DEFAULT 'run', state TEXT NOT NULL, wait TEXT,
  outcome TEXT, class TEXT, verdict TEXT, reason TEXT,
  not_before_ms INTEGER, deadline_ms INTEGER, seen_ms INTEGER,
  created_ms INTEGER NOT NULL, started_ms INTEGER, ended_ms INTEGER,
  revision INTEGER NOT NULL DEFAULT 1,
  UNIQUE(parent_run, child_key), UNIQUE(schedule_id, fire_ms),
  CHECK((state='waiting') = (wait IS NOT NULL)),
  CHECK((state='ended') = (outcome IS NOT NULL))) STRICT;
CREATE INDEX runs_waiting ON runs(priority, created_ms) WHERE state='waiting';
CREATE INDEX runs_project ON runs(project_id, created_ms);

CREATE TABLE attempts(                 -- un intento corre en una máquina
  run_id TEXT NOT NULL REFERENCES runs ON DELETE CASCADE, attempt INTEGER NOT NULL CHECK(attempt>0),
  epoch INTEGER NOT NULL,              -- el del último start enviado
  machine_id TEXT NOT NULL, trust TEXT NOT NULL, driver TEXT NOT NULL,
  handle TEXT, boot_id TEXT,           -- unidad, contenedor o identificador externo
  env_id TEXT, env_seen TEXT,          -- env_seen: JSON
  resume_from TEXT,                    -- JSON: intento y punto de control o entrega
  used TEXT,                           -- JSON: lo consumido por los intentos anteriores
  state TEXT NOT NULL, phase TEXT, exit_code INTEGER,
  outcome TEXT, class TEXT, verdict TEXT, reason TEXT,
  receipt TEXT, receipt_sha TEXT, sig TEXT,
  seen_ms INTEGER, created_ms INTEGER NOT NULL, started_ms INTEGER, ended_ms INTEGER,
  revision INTEGER NOT NULL DEFAULT 1,
  PRIMARY KEY(run_id, attempt),
  CHECK((state='ended') = (outcome IS NOT NULL))) STRICT;
CREATE UNIQUE INDEX attempts_one_live ON attempts(run_id) WHERE state<>'ended';
CREATE INDEX attempts_machine ON attempts(machine_id) WHERE state<>'ended';

CREATE TABLE run_events(
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id TEXT REFERENCES runs ON DELETE CASCADE,  -- NULL: hecho de una máquina o de un permiso
  attempt INTEGER, machine_id TEXT,
  source_seq INTEGER,                  -- seq de events.jsonl; NULL si nació aquí
  kind TEXT NOT NULL,                  -- los de T6.5 y, de auditoría: approve, send, grant, revoke,
                                       -- secret, publish, policy, integrate, delete
  actor TEXT, at_ms INTEGER NOT NULL, body TEXT NOT NULL DEFAULT '{}') STRICT;
CREATE UNIQUE INDEX events_once ON run_events(run_id, attempt, source_seq)
  WHERE source_seq IS NOT NULL;

CREATE TABLE run_files(
  run_id TEXT NOT NULL, attempt INTEGER NOT NULL,
  role TEXT NOT NULL,                  -- input | output | checkpoint | log
  name TEXT NOT NULL, sha256 TEXT, bytes INTEGER, policy TEXT,
  state TEXT NOT NULL,                 -- output: ready, offered, brought, missing, expired
                                       -- checkpoint: written, complete, uploaded, proven
  place TEXT, expires_ms INTEGER, meta TEXT, at_ms INTEGER NOT NULL,
  PRIMARY KEY(run_id, attempt, role, name),
  FOREIGN KEY(run_id, attempt) REFERENCES attempts ON DELETE CASCADE) STRICT;

CREATE TABLE code_runs(
  run_id TEXT PRIMARY KEY REFERENCES runs ON DELETE CASCADE,
  repo_key TEXT NOT NULL, base_sha TEXT NOT NULL,
  snapshot_sha TEXT,                   -- cambios sin confirmar
  mission TEXT,                        -- misión de la que sale el código; se repite en cada compilación
  for_run TEXT,                        -- ejecución del agente que lo escribió: recibe el error
  branch TEXT, worktree TEXT,
  head_sha TEXT, quarantine_ref TEXT, integrated_sha TEXT) STRICT;
CREATE INDEX code_by_mission ON code_runs(repo_key, mission);
CREATE INDEX code_for_run ON code_runs(for_run) WHERE for_run IS NOT NULL;

CREATE TABLE run_stats(                -- sin clave ajena: sobrevive a la limpieza de runs
  run_id TEXT NOT NULL, attempt INTEGER NOT NULL, machine_id TEXT NOT NULL, offer TEXT,
  recipe TEXT, recipe_sha TEXT, env_id TEXT, cache TEXT, size_bucket TEXT,
  queue_ms INTEGER, send_ms INTEGER, prepare_ms INTEGER, run_ms INTEGER, return_ms INTEGER,
  sent_bytes INTEGER, returned_bytes INTEGER, suspended_ms INTEGER, throttled INTEGER,
  peak_mem_mb INTEGER, peak_vram_mb INTEGER, peak_disk_mb INTEGER, gpu_wh REAL,
  cost_micro INTEGER, currency TEXT, est_low_ms INTEGER, est_mid_ms INTEGER, est_high_ms INTEGER,
  outcome TEXT NOT NULL, at_ms INTEGER NOT NULL, PRIMARY KEY(run_id, attempt)) STRICT;
CREATE INDEX stats_similar ON run_stats(recipe, machine_id, at_ms);

-- C11: máquinas
CREATE TABLE machines(                 -- una fila por cuenta del sistema; el propio PC es una más
  machine_id TEXT PRIMARY KEY, name TEXT NOT NULL,
  host_id TEXT,                        -- equipo físico: lo comparten sus cuentas
  form TEXT NOT NULL,                  -- host | container
  provider TEXT, trust TEXT NOT NULL,  -- own | known_cloud | market
  max_data_class TEXT NOT NULL DEFAULT 'private',
  ssh_target TEXT, host_key TEXT, key_ref TEXT, state_id TEXT,
  node_version TEXT, contract_min INTEGER, contract_max INTEGER,
  caps TEXT NOT NULL DEFAULT '{}',
  rules TEXT NOT NULL DEFAULT '{}',    -- las fija el usuario: hours, plugged_only, sleeps, max_runs
  rules_rev INTEGER NOT NULL DEFAULT 1, rules_seen INTEGER,  -- rules_seen: la que confirmó la máquina
  monthly_micro INTEGER, currency TEXT,  -- coste mensual declarado de una máquina fija
  state TEXT NOT NULL,                 -- pairing, active, paused, blocked, removing, removed
  paused_until_ms INTEGER, clock_offset_ms INTEGER, seen_ms INTEGER,
  created_ms INTEGER NOT NULL, removed_ms INTEGER, revision INTEGER NOT NULL DEFAULT 1) STRICT;
CREATE UNIQUE INDEX machines_name ON machines(name) WHERE state<>'removed';

CREATE TABLE machine_facts(
  machine_id TEXT NOT NULL REFERENCES machines ON DELETE CASCADE, key TEXT NOT NULL,
  value TEXT, unit TEXT, origin TEXT NOT NULL, by TEXT NOT NULL,
  at_ms INTEGER NOT NULL, valid_ms INTEGER,
  why_unknown TEXT,                    -- no_tool, no_permission, not_supported, not_asked, stale
  PRIMARY KEY(machine_id, key),
  CHECK((value IS NULL) = (why_unknown IS NOT NULL))) STRICT;

-- C12: permisos por máquina y proyecto; sin fila vigente, denegado
CREATE TABLE machine_grants(
  machine_id TEXT NOT NULL REFERENCES machines ON DELETE CASCADE, project_id TEXT NOT NULL,
  build INTEGER NOT NULL DEFAULT 0, agents INTEGER NOT NULL DEFAULT 0,
  publish INTEGER NOT NULL DEFAULT 0,  -- publicar una rama temporal para un ejecutor externo
  plan INTEGER NOT NULL DEFAULT 0,     -- ser responsable de planes de este proyecto
  max_data_class TEXT NOT NULL, granted_by TEXT NOT NULL, at_ms INTEGER NOT NULL, revoked_ms INTEGER,
  PRIMARY KEY(machine_id, project_id)) STRICT;

-- C22: recetas aprobadas, para lo que la política deja empezar sin tarjeta
CREATE TABLE recipe_approvals(
  project_id TEXT NOT NULL, recipe TEXT NOT NULL, recipe_sha TEXT NOT NULL,
  approved_by TEXT NOT NULL, at_ms INTEGER NOT NULL, revoked_ms INTEGER,
  PRIMARY KEY(project_id, recipe, recipe_sha)) STRICT;

-- C23: agentes remotos
CREATE TABLE agent_sessions(
  run_id TEXT NOT NULL, attempt INTEGER NOT NULL,
  program TEXT NOT NULL, account_id TEXT, model TEXT, permission TEXT NOT NULL,
  mode TEXT NOT NULL,                  -- interactive | autonomous
  session_ref TEXT,                    -- identificador que da el CLI, no su contenido
  turns INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(run_id, attempt),
  FOREIGN KEY(run_id, attempt) REFERENCES attempts ON DELETE CASCADE) STRICT;

CREATE TABLE assignments(
  assignment_id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs ON DELETE CASCADE,
  seq INTEGER NOT NULL, text TEXT NOT NULL,
  evidence TEXT, time_s INTEGER,       -- evidence: JSON con los recibos que lo acompañan
  from_run TEXT, after_run TEXT,
  state TEXT NOT NULL,                 -- queued, delivered, working, done, uncertain, cancelled
  outcome TEXT, proof TEXT, attempt INTEGER,
  created_ms INTEGER NOT NULL, delivered_ms INTEGER, ended_ms INTEGER,
  UNIQUE(run_id, seq)) STRICT;

CREATE TABLE asks(
  ask_id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs ON DELETE CASCADE, attempt INTEGER,
  kind TEXT NOT NULL,                  -- permission | question | approval | login
  body TEXT NOT NULL, state TEXT NOT NULL,  -- open, answered, expired, withdrawn
  answer TEXT, answered_by TEXT, answered_ms INTEGER,
  created_ms INTEGER NOT NULL, expires_ms INTEGER, revision INTEGER NOT NULL DEFAULT 1) STRICT;

-- C24: planes entregados
CREATE TABLE plans(
  plan_id TEXT PRIMARY KEY,
  plan_sha TEXT REFERENCES run_specs,  -- NULL: se retiró antes de que llegara
  owner TEXT NOT NULL,                 -- máquina responsable
  state TEXT NOT NULL,                 -- sending, open, closed, withdrawn
  until_ms INTEGER, created_ms INTEGER NOT NULL, seen_ms INTEGER, ended_ms INTEGER,
  revision INTEGER NOT NULL DEFAULT 1) STRICT;

-- C26: horarios
CREATE TABLE schedules(
  schedule_id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT NOT NULL,
  spec_sha TEXT NOT NULL REFERENCES run_specs,  -- el documento aprobado, con cita, receta y límites
  machine_id TEXT NOT NULL,
  state TEXT NOT NULL,                 -- active, paused, changed, ended
  next_ms INTEGER, last_ms INTEGER, expires_ms INTEGER, revision INTEGER NOT NULL DEFAULT 1) STRICT;

-- C28: dinero; ninguna fila se borra ni depende de runs
CREATE TABLE rentals(                  -- cualquier recurso de pago
  rental_id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,                  -- machine | job | store | plan (reserva de un plan entregado)
  provider TEXT NOT NULL, token TEXT NOT NULL UNIQUE, external_id TEXT,
  plan_id TEXT NOT NULL,               -- plan entregado, ejecución raíz o resource:<id>
  run_id TEXT, attempt INTEGER, project_id TEXT, machine_id TEXT,
  offer TEXT NOT NULL, region TEXT, currency TEXT NOT NULL,
  price_micro INTEGER NOT NULL CHECK(price_micro>0), price_unit TEXT NOT NULL,  -- hour, minute, month, total
  price_ms INTEGER NOT NULL,           -- fecha en que se leyó el precio
  fixed_micro INTEGER NOT NULL DEFAULT 0 CHECK(fixed_micro>=0),
  max_micro INTEGER NOT NULL CHECK(max_micro>0),  -- máximo reservado
  end_ms INTEGER, end_action TEXT NOT NULL,       -- stop | delete | none
  desired TEXT NOT NULL, resources TEXT NOT NULL DEFAULT '[]',
  state TEXT NOT NULL,                 -- intended, creating, active, stopping, stopped, deleting,
                                       -- gone, uncertain
  est_micro INTEGER, billed_micro INTEGER,        -- coste estimado y facturado
  created_ms INTEGER NOT NULL, seen_ms INTEGER, stopped_ms INTEGER, gone_ms INTEGER,
  revision INTEGER NOT NULL DEFAULT 1,
  CHECK((state='gone') = (gone_ms IS NOT NULL)),
  CHECK(state<>'gone' OR est_micro IS NOT NULL)) STRICT;
CREATE INDEX rentals_open ON rentals(currency) WHERE gone_ms IS NULL;
CREATE INDEX rentals_run ON rentals(run_id);

CREATE TABLE charges(                  -- solo se añade; nunca se corrige una fila
  charge_id TEXT PRIMARY KEY, rental_id TEXT REFERENCES rentals,
  machine_id TEXT, run_id TEXT, attempt INTEGER, project_id TEXT,
  concept TEXT NOT NULL,               -- compute, disk, ip, egress, storage, minutes, fixed_machine
  basis TEXT NOT NULL,                 -- estimated | billed | unknown
  currency TEXT NOT NULL, amount_micro INTEGER, qty REAL, unit TEXT,
  from_ms INTEGER, to_ms INTEGER, source TEXT NOT NULL, at_ms INTEGER NOT NULL,
  CHECK((basis='unknown') = (amount_micro IS NULL))) STRICT;
CREATE INDEX charges_time ON charges(currency, at_ms);

-- C27: almacenes compartidos por los adaptadores
CREATE TABLE stores(
  store_id TEXT PRIMARY KEY, kind TEXT NOT NULL,  -- gcs, hf_bucket y, con C35, s3 o restic
  url TEXT NOT NULL, region TEXT, trust TEXT NOT NULL,
  max_data_class TEXT NOT NULL, grant_kind TEXT NOT NULL, secret_ref TEXT,
  created_ms INTEGER NOT NULL) STRICT;

-- C34: versiones de modelos; C36 las usa también para conjuntos de datos
CREATE TABLE data_versions(
  version_id TEXT PRIMARY KEY, name TEXT NOT NULL, label TEXT NOT NULL,  -- corpus@v3
  kind TEXT NOT NULL,                  -- dataset | model
  layout TEXT NOT NULL,                -- hf | files | restic
  manifest_sha TEXT NOT NULL, manifest TEXT NOT NULL,
  bytes INTEGER NOT NULL, files INTEGER NOT NULL, data_class TEXT NOT NULL, from_run TEXT,
  marks TEXT NOT NULL DEFAULT '{}',    -- alias y, en un modelo, paso y métricas
  created_ms INTEGER NOT NULL, expires_ms INTEGER,
  UNIQUE(name, label)) STRICT;

CREATE TABLE data_places(
  version_id TEXT NOT NULL REFERENCES data_versions ON DELETE CASCADE,
  place TEXT NOT NULL,                 -- store:<id> | machine:<id>
  state TEXT NOT NULL,                 -- partial, present, damaged
  bytes INTEGER, verified_ms INTEGER, used_ms INTEGER,
  pinned INTEGER NOT NULL DEFAULT 0, leases INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(version_id, place)) STRICT;

-- C36: traslados de datos
CREATE TABLE moves(
  move_id TEXT PRIMARY KEY, version_id TEXT NOT NULL, run_id TEXT,
  src TEXT NOT NULL, dst TEXT NOT NULL, reason TEXT NOT NULL,
  state TEXT NOT NULL,                 -- running, done, failed
  planned_bytes INTEGER, wire_bytes INTEGER, cost_micro INTEGER, currency TEXT,
  started_ms INTEGER NOT NULL, ended_ms INTEGER, error TEXT) STRICT;

-- C42: motor de flujos (condicional)
CREATE TABLE workflow_nodes(
  run_id TEXT NOT NULL REFERENCES runs ON DELETE CASCADE, node TEXT NOT NULL,
  round TEXT NOT NULL DEFAULT '1',     -- '2.1': vuelta 2 del bucle exterior, 1 del interior
  kind TEXT NOT NULL,                  -- run, assign, repeat, each, select, ask
  state TEXT NOT NULL,                 -- pending, active, waiting, uncertain, ended, skipped
  outcome TEXT, detail TEXT,
  child_run TEXT REFERENCES runs, assignment_id TEXT REFERENCES assignments, ask_id TEXT REFERENCES asks,
  started_ms INTEGER, ended_ms INTEGER, PRIMARY KEY(run_id, node, round)) STRICT;
```

### T7.3 Reserva de dinero

La parte bruta de la reserva es una sola instrucción dentro de `BEGIN IMMEDIATE`. Los topes se leen, en esa misma transacción, del último documento de política aprobado (`run_specs` con `doc='policy'`, sección T6.9), de modo que no existe una segunda copia que pueda discrepar. Si inserta cero filas, no se llama al proveedor. El SQL siguiente no descuenta promociones ni implementa el registro de créditos de 3.1. Si se usa ese registro, la misma transacción debe comprobar y anotar también el compromiso descrito al final de T7.3 antes de confirmar.

```sql
WITH policy(body) AS (
  SELECT body FROM run_specs WHERE doc='policy' AND approved_ms IS NOT NULL
  ORDER BY approved_ms DESC LIMIT 1),
caps(scope, period, cap) AS (
  SELECT e.value->>'scope', e.value->>'period', e.value->>'max_micro'
  FROM policy, json_each(policy.body, '$.limits') e WHERE e.value->>'currency' = :cur),
every AS (
  SELECT kind, plan_id, project_id, run_id, gone_ms,
    CASE WHEN gone_ms IS NULL THEN max(max_micro, COALESCE(est_micro,0), COALESCE(billed_micro,0))
         ELSE max(est_micro, COALESCE(billed_micro,0)) END AS micro
  FROM rentals WHERE currency = :cur),
spent AS (                             -- la reserva de un plan entregado ya incluye la de sus ejecuciones
  SELECT * FROM every r WHERE NOT (:kind = 'plan' AND r.plan_id = :plan)
  AND (r.kind = 'plan' OR NOT EXISTS(SELECT 1 FROM rentals p
    WHERE p.kind = 'plan' AND p.gone_ms IS NULL AND p.plan_id = r.plan_id)))
INSERT INTO rentals(rental_id, kind, provider, token, plan_id, run_id, attempt, project_id, offer, currency,
  price_micro, price_unit, price_ms, fixed_micro, max_micro, end_ms, end_action, desired, state, created_ms)
SELECT :rental, :kind, :provider, :token, :plan, :run, :attempt, :project, :offer, :cur,
  :price, :unit, :price_ms, :fixed, :max, :end_ms, :end_action, 'active', 'intended', :now
WHERE EXISTS(SELECT 1 FROM caps WHERE scope='global')
AND (:kind = 'plan' OR (
  EXISTS(SELECT 1 FROM policy, json_each(policy.body, '$.rent.providers') p WHERE p.value = :provider)
  AND (SELECT COUNT(*) FROM rentals WHERE kind IN ('machine','job') AND state NOT IN ('stopped','gone'))
      < (SELECT body->>'$.rent.max_live' FROM policy)
  AND :max + (SELECT COALESCE(SUM(micro),0) FROM every WHERE run_id = :run) <= :permit))
AND NOT EXISTS(SELECT 1 FROM caps c
  WHERE (c.scope IN ('global','plan') OR c.scope='project:'||:project OR c.scope='plan:'||:plan)
  AND COALESCE(c.cap, 0) < :max + (SELECT COALESCE(SUM(s.micro),0) FROM spent s
    WHERE (c.scope='global' OR c.scope='project:'||s.project_id
           OR (c.scope LIKE 'plan%' AND s.plan_id = :plan))
    AND (s.gone_ms IS NULL OR c.period='total'
      OR (c.period='day' AND s.gone_ms > :now - 86400000)
      OR (c.period='month' AND strftime('%Y-%m', s.gone_ms/1000, 'unixepoch', 'localtime')
                             = strftime('%Y-%m', :now/1000, 'unixepoch', 'localtime')))));
```

- **Una reserva abierta cuenta en todos los periodos**, por la mayor de estas cifras: máximo reservado, coste estimado o importe facturado. Solo deja de contar en un periodo cuando el recurso consta borrado (`gone_ms`), aunque su hora de fin haya pasado.
- **Una reserva cerrada** cuenta por la mayor cifra entre lo estimado y lo facturado, en el periodo en que se cerró. Si llega una factura más alta, sube `billed_micro` y el tope lo nota.
- **`:plan`** es el plan entregado o, si no hay, `root_run`: las 20 hijas de una serie comparten un solo tope de plan, y la prueba corta también cuenta en el de su ejecución.
- **`:permit`** es `money.max_micro` del permiso. Un intento nuevo solo puede reservar lo que dejaron los anteriores.
- **Entrega de un plan.** El PC reserva entero lo que el plan puede gastar, con una fila `kind='plan'` cuyo máximo es la suma de los permisos de sus ejecuciones. En la misma transacción, las filas que esas ejecuciones ya tuvieran pasan al `plan_id` del plan. Si no cabe en los topes, se deshace todo y el plan no se envía. Mientras el plan está abierto solo cuenta esa fila; al cerrarse, pasa a `gone` con coste 0 y cuentan los alquileres que el responsable comunicó con `plan.get`.
- **Responsable.** Reserva con la misma instrucción en su propio `runs.db`, con la política que llegó dentro del plan. No puede superar el permiso de cada ejecución, que el PC ya apartó, y no necesita consultarlo.
- **Recurso permanente**, como un almacén: una fila por mes natural. La renovación se apunta siempre, aunque supere un tope, porque ese gasto existe; lo que queda bloqueado es el gasto nuevo.

**Extensión de C28 para 3.1, pendiente de diseño físico.** No confundir los tres hechos siguientes con un solo saldo mutable. El esquema histórico y las comprobaciones de T7.4 no incluyen esta extensión.

| Registro lógico | Identidad e información mínima |
|---|---|
| Concesión y lectura | Proveedor, alias de facturación, identificador estable de concesión y de lectura, moneda, vigencia, restricciones de proyecto y concepto, origen, saldo restante, fecha de consulta y fecha hasta la que incorpora cargos |
| Compromiso | Una imputación única por reserva, concesión y concepto, con importe, vigencia y estado. Una nueva lectura no crea otra concesión. Una repetición de la misma operación no crea otro compromiso |
| Liquidación | Referencia de cargo y revisión, bruto, descuento efectivamente aplicado y neto en la moneda indicada. Separar cargos ajenos y ajustes; no imputar un descuento agregado a un trabajo sin evidencia |

El escritor de las reservas serializa también los compromisos. Si otra ejecución consumió el disponible entre la vista previa y la confirmación, recalcula o revierte **ambas** anotaciones y no crea la máquina. La vista previa nunca aparta dinero. Un plan entregado solo puede subdividir lo que ya quedó reservado; el responsable no vuelve a descontarlo ni presupone un nuevo mes de créditos. Si no puede comprobar una condición exigida al arrancar, espera. Véase T13.6.

### T7.4 Comprobaciones realizadas

El borrador informó de 67 comprobaciones correctas de 67 y de 23 tablas creadas en SQLite 3.50.4 en memoria el 27-12-2026. Es un antecedente de aquella revisión, no un resultado reproducido aquí ni una validación del esquema definitivo. Antes de implementarlo habrá que repetir estos casos sobre el esquema de cada unidad.

| Qué se comprobó | Resultado |
|---|---|
| Orden de los pasos | 300 órdenes al azar que respetan las dependencias, y las 53 parejas de pasos independientes en los dos órdenes, producen el mismo esquema |
| Versión | Un programa anterior inserta filas en un esquema con más tablas y columnas opcionales sin bajar el número; con una compatibilidad mayor, la regla de T7.1 elige el modo de lectura |
| Reglas de estructura | Se rechazan un segundo intento vivo, también con el primero en `uncertain`; un final sin resultado; una hija o una cita repetidas; y un plan que llega después de su retirada. Se admiten varias compilaciones de una misma misión |
| Reserva abierta | Una de hace 40 horas sigue contando en el tope del día, y una de noviembre, en el de diciembre; al cerrarse dejan de contar |
| Facturado mayor que estimado | El tope usa la cifra mayor |
| Tope del plan raíz | De 20 hijas de 1,75 USD con un tope de 10 USD se conceden 5 |
| Política | Se usan los topes de la última aprobada, también al volver a aplicar una anterior; sin política, sin tope global o con un tope sin importe no se concede nada |
| Segundo intento | Solo puede reservar lo que dejó el primero dentro del permiso |
| Entrega de un plan | Un plan que supera su tope se deshace entero. Uno que cabe cuenta una sola vez mientras está abierto y, al cerrarse, cuenta lo que gastaron sus ejecuciones |
| Reservas simultáneas | Ocho procesos piden 200 veces 1 USD con un tope de 10: se conceden 10, en tres repeticiones |
| Limpieza y copia | Borrar una ejecución conserva gasto y medidas; la copia con `VACUUM INTO` es íntegra y mantiene la versión |

Queda por comprobar, en C6 y C28 (dinero), el comportamiento tras un corte real de corriente y con el archivo en uso por varios procesos de Aether.

[Volver al índice](#indice)

---

<a id="t8"></a>

## T8. Tablas de estados

Este apartado contiene todos los cambios de estado admitidos y su causa. La sección 8 explica qué significa cada uno y los textos principales. Todo es propuesta. Un cambio que no figure aquí es un defecto y se registra como tal.

### T8.1 Máquina

```
 pairing ──► active ◄──► paused
    │          │ ▲          │
    │          ▼ │          │
    │        blocked ◄──────┘
    ▼
 removed ◄── removing ◄── active, paused o blocked
```

| De → a | Causa |
|---|---|
| (nada) → `pairing` | El usuario empieza el alta de una cuenta |
| `pairing` → `active` | Huella SSH confirmada, sonda completa y prueba de que un servicio sobrevive al cierre de SSH |
| `pairing` → `removed` | El usuario desiste |
| `active` → `paused` | El usuario la reserva para sí; no admite trabajos nuevos y termina los actuales |
| `paused` → `active` | El usuario la libera o vence `paused_until_ms` |
| `active` o `paused` → `blocked` | La huella SSH no coincide: no se envía nada |
| `blocked` → `active` | El usuario confirma la huella nueva |
| `active`, `paused` o `blocked` → `removing` | El usuario pide la baja (sección 12.10) |
| `removing` → `removed` | Claves retiradas y comprobadas, o el usuario acepta lo que quede pendiente |

Si la máquina que se da de baja no responde, la baja ofrece dar por perdido cada intento abierto (T8.3). Dar de alta no concede ningún proyecto.

### T8.2 Ejecución

| De → a | Causa |
|---|---|
| (petición) → `waiting` | Se aprueba y se guarda |
| `waiting` → `active` | Se guarda un intento, antes de enviarlo |
| `active` o `uncertain` → `waiting` | El intento acabó y la regla permite otro; no queda tiempo o dinero para otro y hay que preguntar (`user`); o el agente espera al usuario o su cuota |
| `active` → `suspended` | El intento acabó en `suspended` porque el usuario lo pidió |
| `suspended` → `waiting` | El usuario reanuda |
| `active` → `uncertain` | No hay respuesta de la máquina ni otra prueba |
| `uncertain` → `active` | La máquina responde y el intento sigue |
| `active` o `uncertain` → `ended` | Hay recibo, o consta que el proceso ya no puede seguir (sección 14.2), y no habrá otro intento |
| `uncertain` → `waiting` o `ended` | El usuario da el intento por perdido con la tarjeta «Autorizar» |
| `waiting` o `suspended` → `ended` | El usuario cancela o vence el permiso |

- `capacity` se usa antes de enviar el trabajo. Si ya está en la máquina, espera turno allí, con el intento en `accepted` y el mismo texto.
- Solo `user` y `quota` pueden coincidir con un intento vivo. Si vence `on_wait_user_s`, ese intento acaba en `suspended` y la ejecución sigue en `waiting`.
- `handover` cubre desde que se pide la entrega de un plan hasta que se conoce la respuesta. En ese tiempo el PC no crea ni cancela intentos de esas ejecuciones. Si el usuario cancela, el PC retira primero el plan y actúa según la respuesta (T6.5).
- `desired` guarda la intención: `run`, `suspend` o `stop`. La escribe la máquina responsable; el PC anota que la pidió.

### T8.3 Intento

| De → a | Causa |
|---|---|
| (nada) → `offered` | Fila guardada con `synchronous=FULL`; todavía no se ha enviado |
| `offered` → `accepted` | La máquina publicó la carpeta y lanzó la unidad del sistema o el contenedor. Empieza la espera de turno |
| `offered` → `ended` (`refused`) | La máquina se niega (`denied`, `no_space`, `expired`, `unsupported`), falta algo que no se le puede enviar (`missing`) o recibió antes una cancelación |
| `accepted` → `ended` (`refused`, `withdrawn`) | Aether retira un intento que no salió de la cola. Permite otro en una máquina autorizada, con el recibo ya leído, y no consume reintentos |
| `accepted` → `preparing` | Memoria, disco y GPU reservados |
| `preparing` → `starting` | Código, entorno y entradas comprobados |
| `preparing` → `collecting` | Falta algo que no se puede preparar: `failed` |
| `starting` → `running` | Arrancó el primer paso |
| `starting` → `collecting` | El programa no arranca: `failed`, clase `environment` |
| `running` → `collecting` | Terminó el último paso, o uno falló y acabaron sus comprobaciones |
| `accepted`, `preparing`, `starting` o `running` → `stopping` | Aparece `stop`: cancelación, suspensión, tiempo, inactividad, `stopWhen` o aviso del proveedor |
| `stopping` → `collecting` | El grupo de procesos está vacío, por sí mismo o tras `stop_grace_s` |
| `collecting` → `ended` | `receipt.json` escrito |
| Cualquiera desde `accepted` → `ended` (`lost`) | No hay recibo, existe `state.json`, la unidad está inactiva y su grupo, vacío. Quien lo comprueba escribe el recibo `lost` |
| Cualquiera → `uncertain` | Quien pregunta no obtiene respuesta. Solo existe en `runs.db`: la máquina nunca lo escribe |
| `uncertain` → el estado real | La máquina responde |
| `uncertain` → `ended` | La máquina consta detenida o borrada: primero se busca el recibo en el almacén o en el disco retenido. Solo con ausencia probada se registra `lost` (T14.3) |
| `uncertain` → `ended` (`lost`, `permit_expired`) | El permiso venció con margen y `effects` es `none`. Solo cierra el intento: seguir en otra máquina exige otra aprobación |
| `uncertain` → `ended` (`lost`, `user_declared`) | El usuario lo da por perdido con la tarjeta «Autorizar», que avisa de que quizá siga en marcha. Un resultado tardío se guarda y se muestra |

Si no hay recibo ni `state.json` y la unidad está inactiva, el intento no ha empezado: sigue en `offered` o `accepted` y se repite el mismo envío. Un `missing` corriente tampoco lo termina: se envía lo que falta y se repite `start`. Reconectar nunca crea un intento; reintentar crea siempre uno nuevo.

**Clases de `failed`.** `code`, el programa o las pruebas fallan; `environment`, falta o falla algo del entorno; `infrastructure`, falla la máquina, la red o el proveedor; `needs_user`, hace falta una decisión, una sesión o saldo.

**Comprobaciones tras un fallo.** Mientras se hacen, el intento sigue en `running` con `phase: recheck` y el error ya está a la vista.

| Lo que se encuentra | `outcome` | `class` | `verdict` | Texto |
|---|---|---|---|---|
| Pasa al repetir en limpio | `ok` | `null` | `passed_flaky` | «Correcto al repetir en copia limpia». Si la causa fue la copia preparada, `reason` es `copy_discarded` y el texto, «Correcto; copia descartada» |
| Todas las pruebas que fallan ya fallaban en la base | `failed` | `code` | `preexisting` | «Ya fallaba antes de tus cambios» |
| Alguna prueba que falla es nueva | `failed` | `code` | `null` | «2 pruebas nuevas fallan; otras 3 ya fallaban». El agente recibe solo las nuevas |
| La base también falla y falta alguna lista de pruebas | `failed` | `code` | `null` | «La base también falla». Se pregunta |
| Se agota el tiempo de las comprobaciones | `failed` | La del primer fallo | `null` | «No se pudo comprobar si ya fallaba». Se pregunta |

Antes de repetir nada en la base se busca un recibo del mismo commit base, con la misma receta y el mismo `env_id`; si existe, se usan sus pruebas fallidas.

**Series y flujos.** Una serie (`array`) y un flujo (`workflow`) tienen también un intento propio: el motor que crea las ejecuciones hijas, en la máquina responsable. Si se interrumpe, el intento siguiente continúa desde `runs` y `workflow_nodes`, sin repetir las hijas que ya constan. Usan las mismas palabras de resultado.

### T8.4 Agente, encargo y servicio

```
 idle ──encargo entregado──► working ──turno terminado──► idle
                              │   ▲
             pregunta, permiso│   │ respuesta o renovación
             o límite de uso  ▼   │
                     waiting_user o waiting_quota
```

| Fase | Se sabe por | Texto |
|---|---|---|
| `idle` | Evento de fin de turno | «en reposo» |
| `working` | Evento de herramienta o de modelo | «trabajando» |
| `waiting_user` | Fila abierta en `asks`: pregunta, permiso o inicio de sesión | «espera tu respuesta», «espera permiso» o «inicia sesión en taller-agentes» |
| `waiting_quota` | Tipo de error que publica el CLI, con su hora | «cuota agotada hasta las 05:00» |

| Encargo: de → a | Causa |
|---|---|
| (nada) → `queued` | Se crea; si el agente trabaja, espera |
| `queued` → `delivered` | El CLI confirmó que recibió el texto |
| `queued` → `uncertain` | Se cortó durante la entrega: «no se sabe si la recibió» |
| `delivered` → `working` | Primer evento del turno |
| `working` → `done` | Fin de turno y comprobación del resultado, no lo que diga el agente |
| `delivered` o `working` → `uncertain` | El intento acabó en `lost` |
| `uncertain` → `queued` o `done` | Lo decide el usuario al ver los cambios |
| `queued` → `cancelled` | El usuario lo retira |

«Continuar allí» crea el intento nuevo con `resume_from` y espera el recibo `suspended` del anterior. El proceso no se traslada.

Un servicio (fase 8) usa en `running` tres fases: `healthy`; `unhealthy`, tras los fallos seguidos que fije `health`; y `backoff`, mientras espera para reiniciar. El intento acaba en `failed` si agota los reinicios.

### T8.5 Alquiler

| De → a | Causa |
|---|---|
| (nada) → `intended` | Reserva de dinero y etiqueta guardadas en una transacción |
| `intended` → `creating` | Se llama a `create` o a `submit` |
| `intended` → `gone` | Se cancela antes de llamar. Coste 0 |
| `creating` → `active` | El proveedor devuelve el recurso con su hora de fin |
| `creating` → `gone` | Error que prueba que no se creó: `no_capacity`, `quota`, `denied` o `unsupported`. Si se volvía a encender, regresa a `stopped` |
| `creating` → `uncertain` | `unknown_outcome` o proveedor sin respuesta |
| `active` → `stopping` | Final, límite o petición, con resultados todavía dentro |
| `stopping` → `stopped` | `find` la ve detenida |
| `active` → `stopped` | El proveedor la detuvo a su hora de fin, y `find` lo confirma |
| `active` → `gone` | El proveedor la borró y `find` confirma que no quedan recursos asociados. El estado del intento se decide por separado |
| `stopped` → `creating` | Se vuelve a encender para recoger resultados o seguir, con otra hora de fin dentro del mismo permiso |
| `active` o `stopped` → `deleting` | Recibo, final del registro, commits de un agente y salidas obligatorias constan fuera; o el usuario acepta perderlos con la tarjeta «Autorizar» |
| `stopped` → `deleting` | Vence `retention_h` sin nada por recoger |
| `deleting` → `gone` | `find` responde `not_found` para la máquina, su disco y su dirección |
| `stopping` o `deleting` → `uncertain` | El proveedor no responde |
| `uncertain` → el estado que observe `find` | Nunca se repite `create` mientras no haya prueba de ausencia |
| `uncertain` → `gone` | Ausencia demostrada bajo las condiciones de T13.3, no solo por dos consultas vacías |

- La fila solo pasa a `gone` con un coste estimado; hasta entonces la reserva cuenta entera en todos los topes.
- En RunPod, el final normal del programa borra el recurso. El corte por la hora de fin solo lo detiene y puede destruir el disco efímero. Antes de pedir el borrado se aplica T14.3.
- Si una máquina de Google termina antes de su hora con el PC apagado, queda detenida y su disco sigue cobrándose hasta que se abra Aether o actúe el responsable de un plan. La tarjeta lo dice.
- Mientras un recurso no esté en `gone`, se comprueba al abrir Aether y cada hora.

### T8.6 Cuándo se usa cada texto de lo incierto

- «En marcha, visto hace 12 min» se usa hasta tres veces el intervalo normal de consulta. Después se pasa a «Sin contacto desde las 02:14: no se sabe si sigue» (propuesta).
- «Envío sin confirmar en taller» cubre desde el envío de `start` hasta su respuesta o la de `status`.
- «Cancelación pedida, sin confirmar» se mantiene hasta leer el recibo de todos los intentos de la ejecución. Solo entonces se muestra «Cancelado».
- «Parece detenido» aparece si la receta no fija `idleSecs`. No detiene nada.
- «Ya puedes apagar este PC» exige la respuesta `open` a `plan.put`.
- En la actividad de una máquina sin respuesta se escribe «no se sabe».

Los textos de reconexión y reanudación están en la sección 14.1.

### T8.7 Otros estados guardados

| Qué | Estados | Texto |
|---|---|---|
| Salida (`run_files`) | `ready`, `offered`, `brought`, `missing`, `expired` | «lista», «en taller hasta el 10 de enero», «en este PC», «falta», «caducada» |
| Punto de control (`run_files`) | `written`, `complete`, `uploaded`, `proven` | «escrito», «completo», «guardado fuera», «probado al reanudar» |
| Pregunta (`asks`) | `open`, `answered`, `expired`, `withdrawn` | «espera tu respuesta», «respondida», «caducada», «retirada» |
| Plan (`plans`) | `sending`, `open`, `closed`, `withdrawn` | «entrega sin confirmar», «lo continúa taller-planes», «terminado», «retirado» |
| Horario (`schedules`) | `active`, `paused`, `changed`, `ended` | «activo», «en pausa», «detenido: la receta cambió», «terminado» |
| Paso de un flujo (`workflow_nodes`) | `pending`, `active`, `waiting`, `uncertain`, `ended`, `skipped` | «pendiente», «en marcha», «en espera», «no se sabe», el resultado, «omitido: no se cumplió su condición» |
| Datos en un lugar (`data_places`) | `partial`, `present`, `damaged` | «incompleto», «disponible», «dañado» |
| Traslado (`moves`) | `running`, `done`, `failed` | «en curso», «terminado», «falló» |

### T8.8 Comprobación de las reglas

El borrador registra que el 27-12-2026 se recorrieron con un programa todos los estados posibles de un modelo simplificado de estas reglas: una ejecución con hasta dos intentos, dos máquinas, el PC y un responsable que recibe el plan. En el modelo, cualquier mensaje puede perderse, repetirse o llegar tarde, y el supervisor puede morir en cualquier punto. Se buscaron cuatro defectos: dos programas vivos, dos intentos sin recibo, dos responsables, y «cancelado» a la vista con algo todavía en marcha.

| Caso | Estados recorridos | Defectos |
|---|---|---|
| Sin averías de máquina | 2.778.845, todos | 0; desde todos ellos se puede llegar a un final |
| Un reinicio de cada máquina | 7.612.877, todos | 0 |
| Una máquina borrada por el proveedor | 6.469.421, todos | 0 |
| Reinicio y borrado juntos | 12.000.001, límite del programa: recorrido incompleto | 0 en lo recorrido |

Para confirmar que el modelo detecta errores, se quitó una regla cada vez. Los seis casos produjeron el defecto esperado:

| Regla que se quita | Defecto que aparece |
|---|---|
| Comprobar la unidad antes de declarar `lost` | Dos programas vivos |
| No decidir en el PC mientras la entrega está sin confirmar | El trabajo sigue tras mostrar «cancelado» |
| Cancelar la ejecución a través del responsable, y no solo el intento conocido | El trabajo sigue tras mostrar «cancelado» |
| Confirmar una cancelación antes de cambiar de máquina | Dos programas vivos |
| Anotar la retirada de un plan que aún no ha llegado | Dos responsables |
| Terminar sin hacer nada si ya hay recibo | Dos programas vivos |

El modelo no cubre relojes, archivos dañados, un PC restaurado, más de dos intentos ni el intento que el usuario da por perdido, que por definición puede seguir vivo. Las pruebas con procesos y cortes reales siguen siendo necesarias (sección 23).

[Volver al índice](#indice)

---

<a id="t13"></a>

## T13. Proveedores y precios

**Edición de cierre.** Esta referencia reúne las condiciones dispersas en los borradores de costes, datos, compilación y GPU. Las tarifas sirven para comparar escenarios, no para rellenar una aprobación. La fecha de referencia es el 27-12-2026, sin impuestos. Si no puede obtenerse el precio aplicable a esa cuenta, región, sistema y modalidad, se muestra «sin precio» y no se alquila.

### T13.1 Qué se compara

Primero se eliminan los destinos incompatibles con el sistema de prueba, las herramientas, la memoria, la privacidad y las garantías exigidas. Para cada candidato que quede se presentan **tiempo hasta el resultado, coste incremental y recursos que seguirán cobrando**. No se ordenan dos GPU por precio por hora si no hay una medida comparable del trabajo.

| Dato de la oferta | Qué debe conservar la aprobación |
|---|---|
| Identidad | Proveedor, cuenta, región, identificador de oferta, arquitectura, modalidad y moneda |
| Tiempo | Espera, preparación, transferencia en ambos sentidos, ejecución y margen para recoger. Señalar qué tramos se cobran y cómo se redondean |
| Importe | Tarifa y fecha, unidades mínimas, almacenamiento, direcciones, tráfico, prueba corta, tope y reserva. Separar modelos de infraestructura |
| Prueba | Fuente de precio y fecha de la última observación, garantía de corte y acción al vencer. Lo no confirmado no se anuncia en capacidades |

La duración solo es comparable con receta, plataforma, tamaño de entrada y estado de caché equivalentes. Un servidor ya contratado puede añadir cero al recibo del trabajo y, a la vez, consumir el presupuesto mensual. La ficha muestra ambos importes. Si caduca la oferta o cambia el destino, se vuelve a cotizar y no se traslada el permiso a otra oferta por semejanza.

### T13.2 Ficha de cada destino

Son perfiles **propuestos** para T6.7, no promesas generales sobre la marca. El nivel de confianza es un techo; el permiso de datos se comprueba aparte. Las familias admitidas se limitan deliberadamente al primer uso descrito.

| Destino y contrato | Confianza máxima y entorno admitido | Corte y acción | Dinero y restos |
|---|---|---|---|
| GitHub Actions · `executor` | `known_cloud`, Windows o Linux alojados; no exige contenedor | `provider`: [plazo por trabajo](https://docs.github.com/en/actions/reference/limits) y límite menor del flujo; cancelar y recoger artefactos antes de su caducidad | Presupuesto que bloquee el uso o cuenta sin pago. Terminan los minutos de ejecución, no necesariamente el coste de conservar archivos |
| Hugging Face Jobs · `executor` | `known_cloud`, contenedor Linux | `provider`: [un intento, espera y ejecución acotadas](https://huggingface.co/docs/hub/jobs-configuration); fin del contenedor | Saldo sin recarga, si bloquea el sobregiro. No queda la máquina; el almacén es independiente |
| Google Compute Engine · `machine` | `known_cloud`, Linux con disco; no exige contenedor | `provider`: [hora de fin](https://docs.cloud.google.com/compute/docs/instances/limit-vm-runtime), `stop` para conservar estado. Antes de reencender se fija otra hora con el remanente | Sin tope de factura. [Detener no elimina el disco ni la IP reservada](https://docs.cloud.google.com/compute/docs/instances/stop-start-instance); [un aviso no detiene el gasto](https://docs.cloud.google.com/billing/docs/how-to/budgets) |
| RunPod · `executor` | `market` en Community; solo contenedor Linux y datos aptos para su confianza | `provider`: [`stopAt`](https://docs.runpod.io/pods/pod-lifecycle.md), sin reinicios y terminación al salir; sin SSH. El corte puede detener sin borrar | Saldo sin recarga bajo la misma condición. El disco efímero se pierde al parar; no adjuntar un volumen facturable sin reserva propia |
| Hetzner · equipo fijo | Cuenta Linux administrada por el usuario; no ofrece alquiler automático en este diseño | `none`: el supervisor limita el proceso, no el contrato | [Se cobra hasta el borrado](https://docs.hetzner.com/cloud/billing/faq/), incluso apagado |

El adaptador traduce las acciones al contrato: en un trabajo sin máquina administrable, acabar el proceso no equivale a invocar `delete` sobre una máquina. Si no hay apagado externo comprobable, el destino solo se ofrece como fijo. Si no se puede conservar el resultado ante la pérdida del disco, se informa de ese límite o se descarta la oferta. Los servicios de modelos, licencias y tráfico no están cubiertos por un tope de CPU. «Borrado confirmado» significa que el proveedor ya no presenta el recurso como existente; no certifica el borrado seguro de copias internas ni de respaldos del proveedor.

### T13.3 Antes de crear y después de un corte

1. Calcular en la moneda nativa y en millonésimas (T6.9). Redondear el tiempo facturable y la reserva hacia arriba; el tiempo permitido hacia abajo. Con precio fijo mayor que el disponible, tarifa desconocida o ventana insuficiente para recoger, rechazar. Una tarifa cero confirmada no se usa como divisor.
2. Reservar una sola vez dentro de la transacción de T7.3. La etiqueta del recurso y la intención sobreviven a un cierre del PC. Un cambio de día no libera nada abierto. Si ya hay una reserva del plan, no se suma otra vez el mismo dinero.
3. Tratar `find_by_token` y `create_idempotent` como **no demostradas** para cada adaptador hasta medir y documentar el alcance, la caducidad de la clave y la visibilidad de la búsqueda. Si no hay búsqueda fiable ni idempotencia, no permitir creación desatendida.
4. Si la respuesta se pierde, buscar la misma etiqueta en la misma cuenta y región. Un resultado se adopta tras comparar identidad y oferta; varios bloquean la automatización. Dos consultas vacías después del plazo de la operación más diez minutos son un mínimo propuesto, **no una prueba por sí solas**: también debe haber vencido el límite de visibilidad garantizado por el proveedor. Sin esa garantía, mantener `uncertain`, la reserva y la intervención pendiente, sin duplicar la solicitud.
5. Al cerrar, separar ejecución, recuperación y facturación (T14.3). Registrar el importe estimado aun si la factura se retrasa; reconciliar la diferencia cuando llegue. No dejar de buscar discos o direcciones al desaparecer la máquina.

### T13.4 Tarifas de ejemplo y punto de equilibrio

| Escenario del borrador | Cálculo en USD | Decisión |
|---|---|---|
| Actions privado, ejecutores estándar | [75 min de Windows × 0,010 + 76 de Linux × 0,006](https://docs.github.com/en/billing/reference/actions-runner-pricing) = 1,206 antes de créditos | Unos 1,21 por ronda; T17 usa también un caso simétrico de 76 minutos. E0 mide las duraciones y comprueba [lo incluido](https://docs.github.com/en/billing/reference/product-usage-included) |
| [Hugging Face Jobs](https://huggingface.co/docs/hub/jobs-pricing) | CPU a 0,03/h; L4 a 0,80/h; A10G a 1,00/h | Dos horas de CPU: 0,06. Con el mismo coste fijo la A10G debe procesar más de 1,25 veces lo de la L4 por hora para ahorrar |
| Google, L4 en Iowa | 0,725531/h y 0,986299 por retener el disco 72 h, con las hipótesis de 13.3 | En 9,5 h: 7,88 estimados, 8,67 reservados. Si la franquicia de salida ya se consumió, hay que volver a calcular |
| [RunPod](https://www.runpod.io/pricing) | Usar la oferta concreta y sumar prueba, disco y almacenamiento, no una tarifa media de GPU | T25.4 compara velocidades mínimas y una reanudación. Una oferta interrumpible se calcula con trabajo perdido |
| Almacén para 100 GB durante un mes | [B2](https://www.backblaze.com/cloud-storage/pricing): 0,63 hasta tres lecturas completas, 1,63 con cuatro y 2,63 con cinco. [R2](https://developers.cloudflare.com/r2/pricing/): 1,67 en este ejemplo | B2 hasta cuatro lecturas, R2 desde la quinta. Recalcular solicitudes, franquicias compartidas, salida del origen y unidades GB/GiB antes de elegir |

En la alternativa de Hugging Face de T25.4 la prueba de 15 minutos cuesta 0,20. Diez horas de L4 añaden 8,00. La reserva con un 10 % de margen es 9,02; no se deben cargar los 0,20 otra vez. Un importe de ejemplo no es un límite del proveedor.

### T13.5 Restos que hay que buscar

Recurso que sobrevive al trabajo, con 730 horas por mes cuando corresponde:

| Recurso | Ejemplo mensual (USD) | Acción de conciliación |
|---|---|---|
| [Disco equilibrado o instantánea en Google](https://cloud.google.com/compute/disks-image-pricing), 100 GiB | 10 o 5 | Distinguir disco adjunto, suelto e instantánea; no caducar si falta recoger |
| [IPv4 reservada sin uso](https://cloud.google.com/vpc/network-pricing) | 7,30 a 0,01/h | Confirmar liberación separada |
| [Volumen de RunPod](https://docs.runpod.io/accounts-billing/billing.md), 100 GB con el pod detenido | 20 | No confundirlo con el disco del contenedor |
| [Volumen de red](https://docs.runpod.io/storage/network-volumes) de 100 GB | El borrador encontró tarifas de 7 y 9 | Sin resolver la discrepancia para la oferta, no automatizar |
| Resultados, cachés y puntos de control | Depende de retención, lecturas y región | Mostrar fecha de próxima revisión y último ejemplar recuperable; no caduca la única copia por ahorrar |

Las 72 horas marcan una revisión, no garantizan el borrado. Si quedan datos o el PC sigue apagado, la cuenta puede seguir creciendo. El aviso y el cálculo mensual deben reflejarlo incluso si se superó el tope.

### T13.6 Crédito promocional: cómo decidir sin contar dos veces el saldo

**Entrada.** Empezar con una lectura manual fechada que aporte el titular. Una consulta automática de solo lectura sería opcional, con permiso específico y tras demostrar qué datos ofrece y con qué retraso. No se presupone una API de saldo instantáneo ni que el extractor de facturación identifique el crédito de cada ejecución. Aplicar un beneficio, vincular proyectos o cambiar el medio de pago queda fuera de Aether.

1. **Descomponer la oferta.** Separar máquina, GPU si se cobra aparte, disco activo y retenido, IP, salida, operaciones, almacenamiento externo y demás conceptos aplicables. No sumar GPU dos veces si la máquina ya la incluye. Una tarifa desconocida bloquea el alquiler automático; cobertura desconocida implica cero descuento estimable para esa línea.
2. **Filtrar por cargo.** Solo considerar una asignación aplicada en la cuenta vinculada al proyecto, vigente para el intervalo facturable, la moneda, el servicio y la unidad tarifaria concretos. Verificar las posibles exclusiones de región y uso. Si el fin o la retención cruzan la caducidad, separar los intervalos demostrables o descartar la cobertura incierta. No convertir monedas para aprobar. Sin evidencia de acumulación, no sumar concesiones que podrían cubrir el mismo consumo.
3. **Calcular el disponible conservador.** Partir del saldo restante comunicado, no del importe original. Restar compromisos y consumos aún no reflejados, incluidos otros usos conocidos de la cuenta; aplicar una vez el colchón del presupuesto y no bajar de cero. Si la lectura está vencida, carece de un corte conciliable o no se puede acotar el consumo compartido, mostrar «sin confirmar» y no contar con él. Una fecha reciente no corrige por sí sola el retraso de facturación.
4. **Comparar con la reserva bruta.** Estimar la cobertura por concepto sin asignar dos veces el mismo saldo ni el mismo cargo. Para planificar puede darse prioridad a lo que vence antes, pero el proveedor decide la imputación real. Mostrar tanto el neto previsto como la exposición sin descuento. Resolver el modo de T6.9 y los topes de T7.3; nunca reducir `money.max_micro` consumido porque se espera un descuento.
5. **Revalidar y reservar juntos.** Al aprobar y justo antes de crear, comprobar identidad, precio, validez y plazo. Si cambia la decisión, detenerse y actualizar la propuesta, sin ampliar el permiso. Una respuesta perdida mantiene el compromiso y pasa a conciliación (T13.3). Un intento cancelado solo devuelve lo que se demuestra no consumido.
6. **Cerrar en dos tiempos.** Confirmar el cese de recursos no equivale a liquidar la factura. Mantener el consumo pendiente hasta identificar qué incluye el nuevo saldo; sustituir estimación por cargo observado, sin deducirlo otra vez de un saldo que ya lo incorpora. Una renovación solo existe al observar otra concesión. Un ajuste tardío actualiza el historial y puede impedir nuevos trabajos, nunca borra resultados.

**Ejemplo de conciliación, sin colchón.** Se leen 10 USD disponibles y se apartan 3 para una ejecución. Otra de 8 no cabe en modo de cobertura completa. Se confirma un coste de 2 con descuento de 2: mientras la lectura siga siendo la inicial y ya no haya otros cargos pendientes, quedan 8 planificables. Al llegar un saldo de 8 que incluye ese descuento, siguen siendo 8, no 6. Si la factura no aclara qué incluye, el saldo no se da por conciliado.

[Volver al índice](#indice)

---

<a id="t14"></a>

## T14. Tabla de fallos

**Edición de cierre.** La tabla de sucesos de la sección 14 del borrador se conserva aquí con las reglas de la segunda revisión. Las entradas son observaciones, no órdenes para repetir. El contrato está en T6.2 y T6.5; T8 separa los estados de ejecución, intento, encargo y alquiler.

### T14.1 Qué decide el conciliador

Procesar bajo un solo escritor por plan. Releer después de tomar el cerrojo. Aplicar primero el hecho más fuerte que corresponda:

| Evidencia | Decisión y efecto persistido |
|---|---|
| Hay recibo válido para la ejecución, intento y huella | Recuperar resultado y salidas. Si llega tarde para un intento sustituido, conservarlo como evidencia, sin entregar un segundo resultado ni borrar el gasto |
| Hay unidad activa, procesos del grupo o cerrojo ocupado | Consultar y esperar. La ausencia de respuesta no autoriza otro arranque. Un cerrojo ocupado no demuestra que avance el programa |
| Carpeta publicada, sin recibo ni `state.json`, unidad inactiva, grupo vacío | No empezó. La misma petición `start` puede activar la unidad si siguen vigentes dueño, permiso e intención y no hay cancelación. No crear otro intento |
| Hay `state.json`, no hay recibo, unidad inactiva, grupo vacío | Quien toma `lock` vuelve a comprobarlo todo y escribe un único recibo `lost`. El arranque de reemplazo no ejecuta los pasos del anterior |
| `not_found` con el mismo `state_id`, identidad de registro y autoridad vigentes | Reenviar el mismo intento al mismo destino. Para retirarlo, exigir antes el recibo `refused` que bloquea un envío retrasado |
| Otro disco, reloj dudoso, identidad desconocida o máquina inaccesible | No deducir que nunca se lanzó. En alquiler consultar proveedor y almacén; en máquina propia volver a consultar con espera creciente. Mantener la incertidumbre si falta evidencia |
| Proveedor confirma detención o eliminación | Conciliar según T14.3. Una respuesta vacía de búsqueda, un reinicio o un cambio de `boot_id` por sí solos no son un recibo |
| Venció el permiso con margen, sin contacto y con `effects: none` | T8.3 permite cerrar por vencimiento. No se renueva el permiso ni se continúa sin otra aprobación |

**Carrera entre cancelar y arrancar.** El marcador de cancelación para una petición que aún no llegó y la publicación de la carpeta compiten por la misma identidad. Si pierde el cancelador, vuelve a leer y actúa sobre el intento real; si pierde quien lanza, devuelve el recibo existente. Retirar de la cola solo es gratis en reintentos tras observar `refused/withdrawn`. Una cancelación en tránsito no es confirmación.

### T14.2 Qué sobrevive a cada fallo

| Suceso | Qué sobrevive | Qué se pierde | Qué hace Aether solo | Cuándo te necesita |
|---|---|---|---|---|
| PC apagado o Aether cerrado | Trabajos y planes entregados | Los trabajos que corrían en el propio PC | Reconcilia al abrir | Para aprobar algo pendiente |
| Corte entre PC y máquina | Todo lo que corre en la máquina | Nada; la vista se retrasa | Reintenta y sigue desde el último suceso | No |
| Máquina sin internet | El cómputo local | Turnos de agentes que necesitan su modelo | Reintenta subidas; el permiso sigue contando | Si dura más que la espera permitida |
| Registro perdido | Carpetas y recibos de cada máquina | Topes, precios y aprobaciones posteriores a la última copia | Reconstruye el índice de ejecuciones | Para restaurar la copia y volver a aprobar |
| Responsable del plan caído | Pasos ya iniciados en otras máquinas | Los pasos siguientes esperan; los plazos siguen corriendo | Al volver la máquina y su gestor de usuario, el temporizador reactiva `tick` y concilia | Para trasladar el plan |
| Muere el supervisor | Carpeta, registro y puntos de control | Lo posterior al último punto de control | El sistema cierra el grupo de procesos; se aplica la regla de reintentos | Si `effects` es `external` |
| Reinicio de la máquina | El disco | Todos los procesos | Detecta otro `boot_id` y aplica T14.1 antes de reanudar | Si el CLI pide iniciar sesión |
| Máquina desaparecida | Lo que ya salió de ella | Su disco | Confirma la pérdida, consulta el almacén y aplica 14.4; no repite si ignora el resultado | Si era propia o faltan resultados |
| API del proveedor caída | Máquinas en marcha y su hora de corte | Posibilidad de crear, ver o borrar | No crea nada; marca «Liberación pendiente» y repite | Si dura, para mirar su consola |
| Aviso de interrupción | Lo guardado a tiempo | Lo posterior | Crea `stop`, guarda, termina como `preempted` y busca otra oferta autorizada | Si no cabe en el permiso |
| Disco lleno | Lo ya escrito | Salidas incompletas | Se detiene antes de agotar el disco y conserva espacio para el recibo | Para liberar espacio o pedir más |
| Reloj incorrecto | El trabajo | La certeza sobre la duración | Cuenta con el reloj de arranque y marca «reloj dudoso» | Para corregir la hora |
| Permiso agotado | Salidas parciales y puntos de control | Lo que faltaba | Termina como `timed_out` y no reintenta | Para conceder más |
| Sesión o cuota del CLI agotada | Código y conversación | Tiempo | Espera a la renovación sin cambiar de cuenta; si la máquina es alquilada, intenta guardar y detener a los 15 min (propuesta) | Para iniciar sesión |
| Adaptador colgado | Máquina o trabajo que hubiera creado | La respuesta | Conserva la reserva y usa `find` según T13.3 | Si `find` tampoco responde |

Con el PC apagado, ninguna de estas reglas alquila otra máquina, salvo en la ampliación que exige permiso explícito en `provision` (sección 13.2, pregunta P8): el trabajo espera con lo que haya guardado.

El aviso de interrupción no basta: en las máquinas Spot de Google el apagado concede [hasta 30 segundos, sin compromiso, y un aviso previo opcional de 120](https://docs.cloud.google.com/compute/docs/instances/spot). Un trabajo largo debe guardar con regularidad.

### T14.3 Recoger no es borrar, y borrar no es cerrar el gasto

| Momento | Prueba requerida | Si no llega |
|---|---|---|
| El programa termina | Salidas declaradas con tamaño y huella, commits del agente y final del registro fuera del disco desechable; publicar el recibo al final | No anunciar éxito. Si se conserva disco, detener y reintentar la transferencia sin repetir el programa |
| Aether quiere borrar | Leer del almacén el recibo, contrastar identidad y comprobar todos los objetos obligatorios; incluir evidencia aun si no había archivos de usuario | No ordenar borrado automático. Si el usuario decide perder datos, inventariarlos y exigir la autorización diferenciada de T8.5 |
| El proveedor corta primero | Buscar el recibo y los objetos en el almacén o en el disco retenido. Registrar por separado el estado real del recurso | Almacén inaccesible no significa vacío. Sin prueba, `uncertain`; con pérdida confirmada, `lost`, nunca un éxito inventado |
| Desaparece la máquina | Comprobar también discos y direcciones y conciliar el importe | Reserva abierta por los recursos pendientes, con aviso de coste. No borrar recursos sin atribución segura |

Un trabajo efímero puede morir antes de subir el recibo. Para admitirlo se exige un almacén externo, un margen de cierre antes de la hora límite y que el usuario acepte el riesgo de perder el último tramo. Si necesita conservar aun el resultado de un apagado brusco, se descarta ese destino. **Un recibo de fallo de código o de tiempo agotado no se transforma en fallo de infraestructura porque el ejecutor haya desaparecido.** Si la ejecución consta pero falta una salida, se reintenta la recogida, no el cálculo.

### T14.4 Entrega y recuperación de la autoridad

1. El PC guarda la intención y el siguiente `epoch` por ejecución antes de enviar `plan.put`. Desde ese momento bloquea decisiones locales de ese plan, incluso tras reiniciarse.
2. El responsable persiste el plan, comprueba que puede actuar sobre todos los destinos y activa el temporizador antes de responder `open`. Si no se pueden confirmar esas condiciones, el PC muestra «Entrega sin confirmar», consulta `plan.get` y no toma el silencio por una negativa.
3. Un arranque, el fin de una unidad y el temporizador pueden coincidir. Solo un `tick` decide por plan; los demás releen su avance. Se guardan primero las intenciones y se consultan los efectos pendientes antes de iniciar otros. Cuando no queda ningún plan abierto se desactiva ese temporizador; los horarios aprobados mantienen los suyos.
4. Al volver el PC consulta al responsable. Una retirada debe confirmarse o el plan queda bloqueado. No hay elección automática de otro responsable: para transferir autoridad hay que excluir al anterior, conciliar el consumo e instalar una generación mayor en los destinos. Si uno no responde, no se presupone excluido.

El temporizador del responsable no sustituye al barrido global de 13.5. Si se detiene su gestor de usuario, los pasos ya entregados a otros destinos conservan sus límites independientes, pero no habrá decisiones ni avisos nuevos hasta recuperarlo. Comprobar en el alta que el gestor arranca sin una sesión interactiva y que el temporizador sobrevive a un reinicio; si no, el destino no puede recibir planes.

**Caso de aceptación.** El PC pierde la respuesta a la entrega; el responsable se reinicia después de que termine el primer trabajo. El temporizador recupera el recibo, inicia el siguiente paso como máximo una vez con el saldo restante y conserva el aviso. Al reconectar, el PC recupera el mismo historial sin crear otro intento. Si el temporizador no quedó armado, no se puede mostrar «Ya puedes apagar este PC». Es un caso propuesto, no una prueba ejecutada.

[Volver al índice](#indice)

---

<a id="t16"></a>

## T16. Matriz de los cinco agentes

Este apartado completa la sección 16 con las órdenes, variables y comprobaciones de cada CLI. Lo que Aether hace hoy lleva su línea de código; lo que publica cada proveedor, su enlace, consultado el 27-12-2026. «Sin confirmar» significa que no aparece en la documentación consultada y debe probarse en E1, la prueba de los cinco CLI en un servidor.

### T16.1 Instalación, inicio de sesión y lugar de la sesión

| CLI | Instalación en Linux y versión fija | Entrar sin navegador en el servidor | Comprobar la sesión |
|---|---|---|---|
| Claude Code | [`install.sh`, que admite un número de versión](https://code.claude.com/docs/en/setup) | [`claude auth login`](https://code.claude.com/docs/en/authentication) y pegar el código que muestra el navegador | `claude auth status --text`, que muestra la fecha en que termina |
| Codex | [`install.sh`](https://learn.chatgpt.com/docs/config-file/environment-variables), con `CODEX_NON_INTERACTIVE=1` para no preguntar. Versión fija: sin confirmar | [`codex login --device-auth`](https://learn.chatgpt.com/docs/auth), en fase beta. Antes hay que activar el código de dispositivo en los ajustes de seguridad de ChatGPT | [`codex login status`](https://learn.chatgpt.com/docs/developer-commands), que sale con 0 si hay credenciales |
| Antigravity | [`install.sh`](https://antigravity.google/docs/getting-started). Versión fija: sin confirmar | [`agy login --no-browser`](https://antigravity.google/docs/cli/install) y pegar el código | [`agy login --status`](https://antigravity.google/docs/cli/install), que sale con 0 o 1 |
| Gentle Shell | [`npm i -g gentle-pi`](https://pi.dev/packages/gentle-pi), con Pi 1.2.0 o posterior; npm permite fijar la versión | [`pi auth login <proveedor> --no-browser`](https://unpkg.com/@earendil-works/pi-coding-agent@1.5.2/docs/cli.md) o, dentro del programa, [`/login`](https://unpkg.com/@earendil-works/pi-coding-agent@1.5.2/docs/providers.md) | Sin confirmar; vale un turno corto |
| OpenCode | [Instalador oficial](https://opencode.ai/docs/) y [`opencode upgrade <versión>`](https://opencode.ai/docs/cli/commands.md) | [`opencode auth login <proveedor>`](https://opencode.ai/docs/cli/providers/), con clave o código según el proveedor. Necesita una terminal | [`opencode auth list`](https://opencode.ai/docs/cli/providers/) |

| CLI | Dónde queda la sesión |
|---|---|
| Claude Code | [`~/.claude/.credentials.json`](https://code.claude.com/docs/en/authentication), modo `0600`; se mueve con `CLAUDE_CONFIG_DIR` |
| Codex | [`~/.codex/auth.json` o el almacén del sistema](https://learn.chatgpt.com/docs/auth), según `cli_auth_credentials_store`. En un servidor sin escritorio conviene `file` |
| Antigravity | Almacén de claves del sistema. Sin escritorio exige [una sesión D-Bus activa y el almacén en marcha y desbloqueado](https://antigravity.google/docs/cli/troubleshooting/). D-Bus es el canal de mensajes entre procesos de Linux. No se documenta un archivo alternativo |
| Gentle Shell | `auth.json` de su propia carpeta, [`~/.gentle-shell/agent`](https://pi.dev/packages/gentle-pi). Con `--link` usa la de Pi |
| OpenCode | [Base SQLite `~/.local/share/opencode/opencode.db`](https://opencode.ai/docs/cli/providers/); la cambian `XDG_DATA_HOME` y `OPENCODE_DB` |

El usuario ejecuta estas órdenes con `ssh -t` en la cuenta de agentes, por ejemplo `taller-agentes`. C21 (los cinco CLI) solo llama a la columna «Comprobar la sesión». Nunca abre los archivos de la segunda tabla ni usa `opencode auth export` o `gentle-shell home import-pi`, que copian credenciales.

### T16.2 Capacidades actuales y su evidencia

ACP (Agent Client Protocol) y RPC son los protocolos de mensajes con los que Antigravity y Gentle Shell trabajan sin terminal.

| Capacidad | Claude Code | Codex | Antigravity | Gentle Shell | OpenCode | Evidencia |
|---|---|---|---|---|---|---|
| Terminal interactiva | Sí | Sí | Sí | Sí | Sí | `src-tauri/src/terminal/protocol.rs:455-469`, `:894` |
| Turno autónomo | `claude -p` | `codex exec` | Por ACP | Por RPC, aislado | No | `src-tauri/src/aether/workbench/night/drivers.rs:107-136` |
| Revisión sin herramientas | Sí | Sí | No | No | No | `src-tauri/src/aether/workbench/night/drivers.rs:104-106` |
| Reanudar en la misma máquina | Sí | Sí | Sí | Sí | Sí | `src-tauri/src/terminal/protocol.rs:898-899`, `:926-934` |
| Fijar el modo de permisos | Solo al reanudar | Solo al reanudar | No | No | No | `src-tauri/src/terminal/protocol.rs:747-764`, `:882-886` |
| Web en una misión nueva | Puente de Aether | Propia del CLI | Sin adaptador | Sin adaptador | Puente de Aether | `src-tauri/src/aether/mission_web.rs:100-109` |
| Web al reanudar | No | No | No | No | No | `src-tauri/src/terminal/protocol.rs:878-880` |
| Aviso de permiso pendiente | Evento | Lectura de pantalla | Lectura de pantalla | Evento | Lectura de pantalla | `src-tauri/src/adapters/capabilities.rs:26-46` |
| Límite de uso de la cuenta | Sí, con hora de renovación | Sí, con hora de renovación | Solo con su barra de estado instalada | El del proveedor | No | `src-tauri/src/adapters/capabilities.rs:26-46`; `src-tauri/src/agy_statusline.rs:140` |
| Marcar la carpeta como fiable | Sí | Sí | Sí | No | No | `src-tauri/src/terminal/trust.rs:368-370` |

En un agente remoto cambian tres filas:

- **Terminal interactiva.** Cada intento arranca su propio host de terminales dentro de su unidad de systemd (C19, terminal remota). Cancelar el intento cierra solo ese agente.
- **Aviso de permiso.** Donde hoy se lee la pantalla, la lectura se hace en la máquina del agente y viaja como suceso con su hora (C20, actividad remota).
- **Web.** El puente se abre junto al agente y termina con él. Un CLI sin adaptador muestra «sin web» antes de lanzar.

### T16.3 Variables, claves y tipos de error

**Lista de variables.** La base es la que ya usa el motor nocturno: 27 nombres de sistema y herramientas (`src-tauri/src/verify/exec.rs:50-54`), más las carpetas personales, el idioma y las carpetas temporales (`src-tauri/src/aether/workbench/night/drivers.rs:197-228`). C21 añade solo la fila del CLI que se lanza. Un agente remoto no recibe nada más; por eso no ve `GH_TOKEN`, `SSH_AUTH_SOCK` ni la clave de otro proveedor en su entorno. Los archivos de la misma cuenta sí están a su alcance (sección 12.6).

| CLI | Variables que se añaden | Clave de API |
|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR`, si se cambió | `ANTHROPIC_API_KEY`, o `CLAUDE_CODE_OAUTH_TOKEN` con el token de suscripción |
| Codex | `CODEX_HOME`, si se cambió; [la carpeta debe existir](https://learn.chatgpt.com/docs/config-file/environment-variables) | [`CODEX_API_KEY`](https://learn.chatgpt.com/docs/non-interactive-mode), solo para `codex exec` |
| Antigravity | `DBUS_SESSION_BUS_ADDRESS` y `XDG_RUNTIME_DIR` | `GEMINI_API_KEY`, que solo cuenta si [su configuración fija `"modelProvider": "gemini"`](https://antigravity.google/docs/cli/install) |
| Gentle Shell | [`PI_CODING_AGENT_DIR`](https://unpkg.com/@earendil-works/pi-coding-agent@1.5.2/docs/environment-variables.md), si se cambió; su efecto en modo aislado, sin confirmar | [La del proveedor elegido](https://unpkg.com/@earendil-works/pi-coding-agent@1.5.2/docs/providers.md), como `ANTHROPIC_API_KEY` u `OPENAI_API_KEY` |
| OpenCode | `OPENCODE_DB`, si se cambió | [La del proveedor](https://opencode.ai/docs/cli/providers/). Una cuenta guardada prevalece sobre la variable |

- **Proxy.** `HTTP_PROXY`, `HTTPS_PROXY` y `NO_PROXY` se añaden solo si la ficha de la máquina los declara.
- **Claude Code con dos credenciales.** Sin terminal, [`ANTHROPIC_API_KEY` se usa siempre que exista](https://code.claude.com/docs/en/authentication) y prevalece sobre la suscripción. Se entrega una sola credencial por intento; si hay dos, el lanzamiento se rechaza y se pide elegir.
- **Clave de Codex.** La documentación pide [no ponerla en el entorno general de un trabajo que ejecuta código del repositorio](https://learn.chatgpt.com/docs/non-interactive-mode). Se entrega solo al proceso `codex exec`, aunque las órdenes que él lance puedan heredarla. Por eso la clave debe tener tope.
- **Almacenamiento.** Las claves llegan como secretos de un solo uso y nunca van en argumentos ni en registros (sección 12.3).

**Permisos y errores.** C23 (agente remoto) traduce estos datos a las fases de T8.4. Si no reconoce el tipo, el encargo falla con el mensaje original; no se supone falta de permiso, como hace hoy el motor nocturno (`src-tauri/src/aether/workbench/night/drivers.rs:63-78`).

| CLI | Límite de uso o sesión caducada | Permiso denegado sin nadie delante |
|---|---|---|
| Claude Code | [Evento `api_retry` con `error`](https://code.claude.com/docs/en/headless): `rate_limit`, `authentication_failed` o `billing_error`, entre otros. La hora de renovación, `usage_limit.resets_at`, solo aparece con `CLAUDE_CODE_RETRY_WATCHDOG` | Con [`--permission-prompts none`](https://code.claude.com/docs/en/headless) se deniega sin esperar y queda en `permission_denials` |
| Codex | [Eventos `turn.failed` y `error`](https://learn.chatgpt.com/docs/non-interactive-mode); un tipo propio para la cuota, sin confirmar | Lo limita el `--sandbox` del turno; el evento exacto, sin confirmar |
| Antigravity | [Campos `status` y `error`](https://antigravity.google/docs/cli/headless/) con `-p`; por ACP, sin confirmar | Con `-p` [rechaza la acción, continúa y sale con 0](https://antigravity.google/docs/cli/headless/); el aviso solo está en la salida de errores |
| Gentle Shell | [Sucesos de reintento por RPC](https://unpkg.com/@earendil-works/pi-coding-agent@1.5.2/docs/rpc.md); el tipo depende del proveedor | Sin confirmar en modo aislado |
| OpenCode | Sin modo autónomo en Aether | No se aplica |

- Un código de salida 0 no demuestra que la tarea se hiciera. El encargo se cierra al comprobar su resultado (sección 8.4).
- Al detener Claude Code se envía primero SIGINT, que cierra el turno. Con SIGTERM [sale con 143 y no deja resultado de ese turno](https://code.claude.com/docs/en/headless).
- El modo reducido `--bare` de Claude Code [será el predeterminado de `-p`](https://code.claude.com/docs/en/headless) y no usa la suscripción. C21 rechaza una versión que no haya superado las pruebas de T16.5.

### T16.4 Conversación original, instrucciones y servidores MCP

| CLI | Traslado de la conversación original a otra máquina |
|---|---|
| OpenCode | [`opencode session export` e `import --directory`](https://opencode.ai/docs/cli/commands.md). `--sanitize` oculta datos sensibles |
| Gentle Shell | Pi abre una sesión nueva [desde un archivo con `--fork`](https://unpkg.com/@earendil-works/pi-coding-agent@1.5.2/docs/cli.md). Entre máquinas y en modo aislado, sin confirmar |
| Claude Code | [`claude --resume <archivo>`](https://code.claude.com/docs/en/sessions) admite la ruta de una conversación, pero el formato es interno y cambia entre versiones |
| Codex | La aplicación de ChatGPT [traslada un chat y su estado de Git entre equipos conectados](https://learn.chatgpt.com/docs/remote-connections). Desde el CLI, sin confirmar |
| Antigravity | Sin confirmar |

La prueba que abriría el traslado para un CLI es la misma en todos. Con una versión fija, se exporta una conversación de muestra, se importa en otra cuenta y se pide un turno. Debe conservar el orden de los mensajes, no contener rutas de la máquina de origen y dejar una sola copia activa.

**Equipamiento.** Las instrucciones, skills (guías que el agente carga cuando las necesita) y comandos aprobados van en `equipment`, con la ruta y la huella de cada archivo (T6.2). La máquina los coloca en la copia de trabajo del intento, fuera del control de Git para que no entren en sus commits. Si el repositorio ya tiene ese archivo con otro contenido, no se sobrescribe y la tarjeta muestra la diferencia.

**MCP.** Hoy el puente de Aether se conecta a Claude Code y OpenCode (`src-tauri/src/aether/mission_web.rs:100-109`). [Codex](https://learn.chatgpt.com/docs/extend/mcp?surface=cli), [Antigravity](https://antigravity.google/docs/mcp) y [Pi](https://unpkg.com/@earendil-works/pi-coding-agent@1.5.2/docs/cli.md) también admiten servidores MCP. Para `aether_run`, la petición de trabajos desde un agente, los dos primeros usarán el puente; los demás, la orden `aether run`, hasta comprobar su conexión MCP.

### T16.5 Comprobaciones de E1 por CLI

Los pasos comunes están en la sección 23.7. Cada fila se anota con la versión exacta del CLI.

| Comprobación | Se aplica a | Resultado que permite seguir |
|---|---|---|
| Entrar sin navegador | Los cinco | Sesión válida sin copiar archivos desde el PC |
| Dependencia de la unidad | Los cinco | `systemctl --user status` muestra el CLI dentro de la unidad del host. Si está en la sesión SSH, la prueba no cuenta |
| Tarea de más de una hora con cierre de SSH | Los cinco | La tarea termina. Se anota `KillUserProcesses`: con `yes`, systemd [cierra los procesos del usuario al salir](https://code.claude.com/docs/en/desktop-ssh-admin) |
| Reinicio del servidor | Los cinco | La cuenta sigue iniciada y la conversación se reabre allí |
| Uso a las 48 horas | Los cinco | Responde sin entrar de nuevo. En Claude Code se anota la fecha de fin, porque [usarlo no alarga la sesión](https://code.claude.com/docs/en/authentication) |
| Turno autónomo desde una unidad de systemd | Claude Code, Codex, Antigravity y Gentle Shell | Encuentra su sesión con la lista de T16.3 y nada más |
| Permiso denegado sin nadie delante | Los mismos cuatro | El turno termina y se sabe qué permiso faltó. En Antigravity se busca en la salida de errores |
| Almacén de claves sin escritorio | Antigravity; Codex si usa el almacén del sistema | Responde tras reiniciar sin que nadie lo desbloquee |
| Carpeta de perfiles en Linux | Gentle Shell | Se confirma la ruta, que hoy es una suposición (`src-tauri/src/terminal/gentle_profiles.rs:249-252`) |
| Avisos de actividad | Los cinco | Se anota qué sucesos llegan con el PC desconectado y cuáles se leen de la pantalla |

Según el resultado, cada CLI queda en uno de tres estados en la ficha de la máquina: «disponible», «solo con clave de API» o «solo en el PC», siempre con el motivo y la versión probada.

[Volver al índice](#indice)

---

<a id="t17"></a>

## T17. Detalle de la compilación remota

Este apartado completa la sección 17 con lo que necesita quien construye, y conserva su numeración: T17.4 detalla la 17.4. Los precios de cada proveedor están en T13. Todo es propuesta, salvo lo que lleva una ruta con número de línea, que es código actual, y lo que consta como medido.

### T17.1 GitHub Actions como ejecutor

| Flujo actual | Cómo se lanza | Qué hace | Qué le falta para servir a Compute |
|---|---|---|---|
| `ci.yml` | Cambios en `main` y cada pull request (`.github/workflows/ci.yml:3-6`) | Prueba Linux, con un límite de 60 minutos (`:19`), y Windows, con 45 (`:59`) | No compila los ejecutables finales. No se puede pedir un commit concreto |
| `release.yml` | Etiqueta `v*` o a mano (`.github/workflows/release.yml:4-12`) | En Windows, todas las pruebas, compilación final y paquete; en Linux, compilación y paquete, sin repetir las pruebas (`:92-97`) | Si falla una prueba, se detiene antes de compilar (`:48-61`). Descarga solo el último commit |
| `aether-cloud.yml` | Desde Aether, sobre la rama principal protegida (`.github/workflows/aether-cloud.yml:38`) | `full` y `release` en los dos sistemas, con 120 minutos (`:77`) y los archivos guardados 14 días (`:139`) | Está sin validar en real. No usa caché. Integra lotes de ramas, no ejecuciones sueltas |

Lanzar `release.yml` a mano no publica nada: la entrega en GitHub exige una etiqueta (`.github/workflows/release.yml:153-155`) y la de npm, además, marcar la casilla (`:187-189`).

C7 (GitHub Actions como ejecutor) implementa la interfaz `Executor` de T6.7 en este orden:

1. **Comprobar.** Lee la sesión de GitHub, el tipo de repositorio y si el flujo de Compute está instalado. Un lanzamiento manual [exige que el archivo del flujo esté en la rama principal](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow). La primera vez en cada proyecto, Aether propone ese archivo como un cambio y el usuario lo integra. En el repositorio de Aether eso incluye el flujo de C1 (validación en GitHub): llega a `main` por decisión del usuario, nunca por Aether.
2. **Lanzar.** Envía ejecución, intento, commit y huella de la receta. La respuesta [incluye `workflow_run_id`](https://docs.github.com/en/rest/actions/workflows), que el piloto ya lee (`src-tauri/src/aether/cloud/github.rs:159-168`). El nombre de la ejecución contiene los dos identificadores, para poder buscarla si la respuesta se pierde. Una búsqueda vacía no autoriza un segundo envío. Si no se identifica una única ejecución del repositorio, flujo, commit e intento, se conserva «Envío sin confirmar» (T13.3).
3. **Ejecutar.** El trabajo descarga el commit exacto con todo su historial (`fetch-depth: 0`), sin guardar credenciales y con permiso de solo lectura, y ejecuta los pasos de la receta. `timeout-minutes` sale de los límites de la receta; GitHub admite [6 horas por trabajo](https://docs.github.com/en/actions/reference/limits).
4. **Seguir.** Aether ya lee estado y registros, recortados, sin secretos conocidos y tratados como texto no confiable (`src-tauri/src/aether/github_ci.rs:1-6`). C8 (`/compilar`) y C7 parten de él.
5. **Recoger.** Aplica las comprobaciones de T17.5.
6. **Cancelar.** Pide la cancelación y consulta hasta ver el estado final.

**Caché de dependencias.** Se reutiliza `rust-cache`, como en `ci.yml` y `release.yml`. Tiene cinco límites:

- Guarda dependencias, no el código del propio proyecto, y [desactiva la compilación incremental](https://raw.githubusercontent.com/Swatinem/rust-cache/master/README.md).
- Por defecto no se guarda si el trabajo falla. Mientras haya pruebas que ya fallan, hace falta `cache-on-failure: true`.
- GitHub ofrece 10 GB por repositorio y [borra lo que no se usa en 7 días](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching).
- Una rama lee su caché y la de la rama principal, no la de otras ramas.
- El código que se ejecuta puede alterar lo que se guarda. Por eso el flujo que publica no debe restaurarla, y `release.yml` hoy lo hace (`.github/workflows/release.yml:42,110`).

**Repositorio privado.** El plan gratuito incluye 12 USD al mes de uso y [lo bloquea al agotarse si no hay método de pago](https://docs.github.com/en/billing/concepts/product-billing/github-actions) (27-12-2026). Con método de pago hace falta [un presupuesto con «Stop usage when budget limit is reached»](https://docs.github.com/en/billing/how-tos/set-up-budgets), que puede ser de un solo repositorio. Hasta que exista C28 (topes de dinero), C7 se niega a lanzar en un repositorio privado si el usuario no confirma una de las dos condiciones.

### T17.2 Lenguajes

| Lenguaje | Detectado hoy | Herramientas y bloqueo | Qué se conserva | `.exe` desde Linux |
|---|---|---|---|---|
| Rust | Sí | rustup, `Cargo.lock` | `target` | Posible con [cargo-xwin](https://raw.githubusercontent.com/rust-cross/cargo-xwin/main/README.md); sin probar con Aether |
| Node y TypeScript | Sí | `npm ci` | Caché de la herramienta | JavaScript puro no lo necesita; los módulos nativos se compilan en cada sistema |
| Python | Sí | [`uv sync --locked`](https://docs.astral.sh/uv/concepts/projects/sync/) | Entorno virtual | Igual que Node |
| Go | Sí | `go.sum` | `GOCACHE` | Sí, sin código C; con cgo hace falta [un compilador de C cruzado](https://pkg.go.dev/cmd/cgo) |
| .NET | Sí | `dotnet restore` | `obj` | Sí, salvo Native AOT, que [no cruza de sistema](https://learn.microsoft.com/en-us/dotnet/core/deploying/native-aot/cross-compile) |
| C y C++ | No | Las del proyecto | Carpeta de compilación | Exige un compilador cruzado |
| Java | No | `gradlew`, `mvnw` | Caché de Gradle o Maven | El código es portable; los instaladores no |

Las filas de Node, C y C++ y Java se apoyan en conocimiento general, no en documentación consultada para este plan.

### T17.3 Límites de cada destino y qué hacer si no cabe

**GitHub Actions.**

| Límite | Valor, 27-12-2026 |
|---|---|
| [Ejecutor estándar](https://docs.github.com/en/actions/reference/runners/github-hosted-runners), repositorio público | 4 procesadores, 16 GB de memoria, 14 GB de disco |
| Ejecutor estándar, repositorio privado | 2 procesadores, 8 GB de memoria, 14 GB de disco |
| [Trabajos simultáneos](https://docs.github.com/en/actions/reference/limits) | 20 en el plan gratuito |
| [Archivos guardados](https://docs.github.com/en/billing/concepts/product-billing/github-actions), plan gratuito | 500 MB incluidos |

Aether declara para estos ejecutores 14.336 MB de disco. `diskMb` queda en `null` en la receta hasta que E0, la prueba que lanza los flujos a mano, mida el uso real. Mientras sea desconocido, la tarjeta avisa: «No se sabe si cabe en 14 GB». Si no cabe, se prueban estas salidas, en orden:

1. Dos trabajos separados, uno para las pruebas y otro para la compilación final. Cada uno tiene su propio disco, y las dependencias se compilan dos veces.
2. Compilar las pruebas sin información de depuración.
3. Un ejecutor mayor de GitHub, que es de pago (T13), o una máquina propia.

En un repositorio privado hay una segunda incógnita, la memoria: 8 GB pueden no bastar, y la memoria máxima de una compilación de Aether está sin medir.

**Máquina Linux propia.** Para compilar Aether se recomiendan 16 GB; con 4 GB solo sirve para agentes. Si su glibc, la biblioteca de C del sistema, es posterior a la 2.35, lo compilado vale para usarlo, no para publicarlo: `release.yml` rechaza ese caso (`.github/workflows/release.yml:130-132`). Compilar ejecuta código de las dependencias, así que se hace en una cuenta sin sesiones de los CLI ni secretos (sección 12.4).

**Google Compute Engine, Linux.** En E2 y 2B el titular prepara la VM, establece su fin y asume su limpieza. Se trata como nube conocida, no como equipo doméstico gratuito. El acceso por SSH no permite crear, reiniciar ni borrar recursos. En C31 Aether prepara la misma ejecución sobre una VM gestionada, después de reservar el coste y confirmar el corte. El código puede viajar por el canal autorizado sin publicar una rama. El recorrido completo de prueba está en [T23.1](#piloto-google).

**Alternativa: Hugging Face Jobs con CPU.** Lo añade C29 (Hugging Face Jobs), solo para Linux:

- **Entorno.** Una imagen propia con Ubuntu 22.04, que lleva glibc 2.35, Rust, Node y las herramientas de compilación, fijada por versión. Puede guardarse en un [repositorio privado de imágenes de la cuenta](https://huggingface.co/docs/hub/jobs-images).
- **Código.** Un archivo de Git con el commit y su historial, en el bucket privado de la cuenta, que es su almacén de archivos y se monta como una carpeta.
- **Disco.** Se compila en el disco del trabajo, de 50 GB, que [se borra al terminar](https://huggingface.co/docs/hub/jobs-manage). La carpeta del intento también vive ahí, porque no consta que el bucket montado admita bloqueos ni renombrados atómicos. Al bucket se copian los archivos pedidos, el final del registro y, lo último, el recibo.
- **Tiempo.** Se envían siempre `--timeout` y `--scheduling-timeout`, y un solo intento (T18.7).
- **Sin copia preparada.** Cada trabajo empieza vacío.

```bash
hf jobs run --detach --flavor cpu-upgrade --timeout 2h --scheduling-timeout 10m \
  --label aether_run=6f0c2b7e-8a41-4c1d-9e55-0b7a3f21c9d4 --label aether_attempt=1 \
  -v hf://buckets/CUENTA/aether-runs/6f0c2b7e/1:/aether \
  cr.hf.co/CUENTA/aether-build:v1 -- aether-node exec /aether
```

La orden es ilustrativa; C29 fijará la definitiva. Quedan tres incógnitas. La velocidad de esos procesadores y si bastan 50 GB las responde la parte opcional de E2, la compilación a mano fuera del PC. La tercera es si las condiciones de uso admiten compilaciones corrientes: la documentación acepta [cualquier imagen y otras cargas](https://huggingface.co/docs/hub/jobs), y la [política de contenido](https://huggingface.co/content-policy) prohíbe minar criptomonedas, pero ninguna de las dos páginas menciona este uso. Conviene preguntarlo antes de depender de él.

### T17.4 Copia preparada

- **Una carpeta por entorno.** La ruta es `proyecto/confianza/plataforma/env_id`, fija, con una ejecución a la vez. `env_id` es la huella del entorno pedido (sección 11.3). Si las herramientas observadas difieren de la última vez, la copia se trata como vacía.
- **Historial completo.** La versión de Aether sale de `git rev-list --count HEAD` (`src-tauri/build.rs:37`). Los proyectos con submódulos o Git LFS se rechazan con el motivo en la primera versión (sección 10.3).
- **Sin copiar `target` ni restaurar fechas.** Cargo decide qué recompilar [comparando fechas de archivo](https://doc.rust-lang.org/nightly/nightly-rustc/cargo/compiler/fingerprint/index.html), y unas fechas ajenas podrían dar por válido código antiguo.
- **`target` compartido en el PC.** Hoy las copias de trabajo de un repositorio comparten `<repositorio>.aether-target` (`docs/build-speed.md`). En una máquina propia lo sustituye la copia preparada, que solo usa el nodo.
- **sccache.** Sirve para máquinas vacías, y [no guarda los crates que llaman al enlazador](https://raw.githubusercontent.com/mozilla/sccache/main/docs/Rust.md). En Windows no se activa solo, a propósito (`scripts/verify.mjs:111-116`).
- **Turnos.** Hay un trabajo pesado a la vez por máquina, con la cola que ya existe y en su propia carpeta (`crates/aether-worktrees/src/semaphore.rs:30`). Los lanzadores que hoy ponen en cola el `cargo` o el `npm` de cada agente (`crates/aether-worktrees/src/shim.rs:32`) usarán esa misma cola en la cuenta en la que se instalen. Entre cuentas del mismo equipo rige la sección 9.5. La cola del PC no cambia.
- **Limpieza.** Las rutas de `keep` se conservan hasta el límite de disco de la máquina (sección 10.8). El caso medido, 97,8 GiB en dos días, muestra que ese límite es necesario.

Un cambio sin confirmar se guarda en `refs/aether/in/<id>`, dentro del repositorio que esa máquina tiene del proyecto. El primer envío incluye todo el historial; los siguientes, solo lo que falta (sección 10.2).

### T17.5 Recibo y archivos

| Destino | Quién escribe el recibo | Dónde quedan los archivos |
|---|---|---|
| Máquina propia | `aether-node exec`, allí mismo | En la carpeta del intento, 14 días por defecto |
| GitHub Actions | El PC, con lo que recoge | En GitHub, 14 días |
| Google Compute Engine | `aether-node` por SSH, en la VM | Recibo y resultados recogidos antes de borrar; almacén separado si se requiere |
| Hugging Face Jobs | `aether-node exec`, dentro del trabajo | En el bucket |

Al recoger de GitHub, C7:

1. Comprueba que el archivo pertenece a esa ejecución y anota la huella que [devuelve la API](https://docs.github.com/en/rest/actions/artifacts) en `digest`.
2. Descarga en una carpeta nueva y rechaza enlaces, archivos vacíos y nombres no pedidos, como ya hace el piloto (`src-tauri/src/aether/cloud/evidence.rs:91-111`). Añade las reglas de nombres de Windows de la sección 12.7.
3. Compara cada archivo con la lista de huellas SHA-256 que calculó el trabajo.
4. En un repositorio privado, borra el archivo de GitHub cuando la copia local está comprobada. Con 57,6 MB por entrega, los 500 MB incluidos se llenan con ocho.

Hoy el piloto solo descarga lotes verificados y aprobados (`src-tauri/src/aether/cloud/evidence.rs:180-183`); C7 añade la descarga de una ejecución suelta.

El trabajo sube además un JSON con la imagen del ejecutor y las versiones observadas (`env_seen`), los tiempos por paso, las pruebas fallidas y la memoria y el disco máximos. Sin ese archivo, los datos quedan en `null`. El recibo de verificación actual no se escribe para `build` (`crates/aether-worktrees/src/verify.rs:204`).

La procedencia in-toto/SLSA se genera solo para lo que se publica. El paquete de npm ya la tiene prevista (`.github/workflows/release.yml:182-194`).

### T17.6 Comprobaciones tras un fallo

La tabla de resultados y sus textos está en T8.3. El procedimiento es este:

1. **Anotar.** Las pruebas fallidas salen del contrato del programa (T6.4) o del análisis de la salida que ya existe (`scripts/verify.mjs:138-180`). El error se publica en ese momento, con la fase `recheck`.
2. **Buscar la base.** `code.base` es el commit del que salió la rama. Vale un recibo de ese commit con la misma receta, el mismo `env_id`, el mismo sistema y una lista de pruebas conocida. Existe si esa base ya se validó desde Aether.
3. **Con recibo de la base**, se comparan las dos listas y no se ejecuta nada. En ese caso no se detecta una prueba inestable, y el aviso al agente lo dice: «No se ha repetido».
4. **Sin recibo**, se repiten solo las pruebas fallidas en una carpeta limpia; las que vuelven a fallar se repiten en la base. El programa recibe la lista en `AETHER_ONLY_TESTS`. Hoy `verify.mjs` solo filtra las pruebas del crate principal (`scripts/verify.mjs:10-11`); C8 lo ampliará.
5. **Tiempo propio.** `limits.recheckSecs` vale 1.800 s (propuesta) y no resta de `timeSecs`. Al agotarse, el texto es «No se pudo comprobar si ya fallaba» y se pregunta.

Casos particulares:

- **Falla un paso que no prueba**, como una compilación. No hay lista de pruebas. Se repite ese paso en la base: si allí funciona, el fallo es nuevo y va al agente; si no, se pregunta.
- **En GitHub** la copia ya es limpia, y repetir en la base obliga a compilar otra vez dentro de los mismos 14 GB. Si falta espacio, se trata como tiempo agotado.
- **Falta de memoria o de disco.** Es `infrastructure`, y no se repite en las mismas condiciones.
- **Tiempo agotado.** Un trabajo que consume `timeSecs` acaba en `timed_out` y no se repite.
- **Efectos externos.** Una receta con `effects: external` no admite estas comprobaciones, porque repetirían el efecto.

**Entrega al agente.** `for_run` indica la ejecución que escribió el código. El mensaje lleva paso, orden, primeros errores, pruebas nuevas que fallan, commit y `env_id`, marcados como texto no confiable. En la fase 2 se entrega por la vía que Aether ya usa con sus agentes, y la persona pide repetir. Las correcciones se cuentan por ejecuciones con el mismo `for_run`. Si la sesión del agente ya no existe, Aether ofrece abrir otra. El ciclo sin intervención llega con C39 (puerta `aether_run`, fase 7).

### T17.7 Cálculo de la ventaja

`fuera = cola + preparación + envío + ejecución + descarga`

Fuera compensa si el tiempo en el PC, contada su cola, es al menos 1,15 veces el de fuera y la diferencia pasa de 30 s (sección 9.3). C16, la elección sencilla de la fase 2, no aplica la fórmula: muestra la última duración medida en cada sitio y decide la persona. La comparación automática llega con C30 (colocación completa, fase 5).

| Trabajo en el PC | Tiempo de fuera admitido | Velocidad necesaria, con 10 s de envío | Con 120 s más de arranque |
|---|---|---|---|
| 14 s | Ninguno: la diferencia no puede pasar de 30 s | — | — |
| 312 s | 271 s | 1,2 veces la del PC | 2,2 veces |
| 2.824 s | 2.456 s | 1,15 veces | 1,21 veces |

### T17.8 Hechos medidos

| Hecho | Valor | Origen |
|---|---|---|
| Verificación completa en el PC | 2.512 s (42 min), el 93 % del límite de 2.700 s (`.aether/project.json:10`) | Fechas de archivos, 27-12-2026 |
| Resultado de esa verificación | 19 pruebas fallidas, sin comparar con la base | Misma ejecución |
| Compilación en frío de las pruebas | 504 s de los anteriores | Misma ejecución |
| Compilación final de la biblioteca principal | 281 y 343 s | Fechas en `target/release`, 27-12-2026 |
| Comprobación rápida | 14 s, con un código más pequeño | `docs/build-speed.md` en el commit `8c744ce0`, noviembre |
| Espera por el turno de compilación | 3.592 s en un caso | Notas de trabajo del proyecto, 14-12-2026 |
| Carpeta `target` compartida | 97,8 GiB en dos días; disco C sin espacio | Notas de trabajo del proyecto, 14-12-2026 |
| Dos compilaciones simultáneas | Interrumpidas por falta de memoria | Notas de trabajo del proyecto, 20-11-2026 |
| Los cinco ejecutables de Windows | 57,6 MB | Tamaño de los archivos |
| Envío de una integración | 0,24 MB; historial completo, 54 MB | Medición previa, no repetida |
| Memoria y disco máximos de una compilación | Sin medir | Pruebas E0, E2 y E5 |

Los tiempos deducidos de fechas suponen una única ejecución continua. Las recetas separan `timeSecs`, el tiempo activo de toda la ejecución, de `idleSecs`, el tiempo sin actividad, para que una máquina más lenta no se confunda con un bloqueo. C6 (registro de ejecuciones) guardará duración y memoria máxima de las compilaciones que inicie Aether; las que un agente lance por su cuenta no constarán.

### T17.9 Cálculos de los ejemplos

**Supuestos**, no medidas: 10 s de envío, comprobación y descarga; 120 s de arranque de una máquina apagada; GitHub 1,6 veces más lento que el PC con el ejecutor de un repositorio público, y más en uno privado, que tiene la mitad de procesadores.

| Caso | En el PC | Fuera |
|---|---|---|
| Pruebas completas y `.exe` | 2.512 + 312 = 2.824 s (47 min) | GitHub: 2.824 × 1,6 = 4.518 s (75 min) |
| Lo mismo, con espera por el turno | 2.824 + 3.592 = 6.416 s (107 min) | GitHub: 75 min |
| Cuatro agentes, pruebas en frío | 4 × 504 = 2.016 s (34 min) | GitHub: 504 × 1,6 + 10 = 816 s (14 min), sin contar la preparación |
| Lo mismo, cuatro máquinas iguales al PC, preparadas y apagadas | Igual | 504 + 10 + 120 = 634 s (11 min) |

**GitHub en un repositorio privado** (tarifas de T13):

- Windows: 76 minutos a 0,010 USD son 0,76 USD. Los 12 USD incluidos dan para 15 al mes.
- Windows y Linux, si Linux tarda lo mismo: 1,22 USD, 9 al mes.
- Al ser más lento el ejecutor privado, estas cifras son un mínimo.

**Cuatro máquinas de Google** `n4-highcpu-8`:

- 0,22 USD de máquina por los 11 minutos.
- Entre 32 y 40 USD al mes por conservar cuatro discos de 100 GiB. La serie N4 [solo admite Hyperdisk](https://docs.cloud.google.com/compute/docs/general-purpose-machines), a [0,08 USD por GiB al mes](https://cloud.google.com/compute/disks-image-pricing) (27-12-2026); con disco equilibrado, en otra serie, son 0,10.
- Si se crean de cero, no hay disco que pagar, pero se suma toda la preparación al tiempo y al coste.
- La política por defecto lo impide: `max_live` vale 1 y habría que subirlo y añadir el proveedor (sección 13.8).

**Cuatro trabajos de CPU en Hugging Face**, de una hora como máximo, costarían hasta 0,12 USD y no conservan discos. Solo sirven para Linux y su velocidad está sin medir.

### T17.10 Aether como caso propio

**Receta de Windows.** Las claves son las del contrato 1 (sección 6.3).

```json
{"recipe":1,"name":"aether-windows","title":"validar Aether en Windows","kind":"task",
 "source":"project",
 "env":{"kind":"native","tools":{"rust":{"from":"rust-toolchain.toml"},"node":{"version":"24"}}},
 "steps":[{"name":"dependencias","run":["npm","ci"],"cwd":"."},
          {"name":"pruebas","run":["node","scripts/verify.mjs","full"],"cwd":".","tests":true},
          {"name":"ejecutables","run":["node","scripts/verify.mjs","release"],"cwd":"."}],
 "needs":{"os":"windows","arch":"x64","cpu":2,"memoryMb":null,"diskMb":null},
 "outputs":[{"name":"exe","policy":"bring","required":true,"paths":[
   "src-tauri/target/release/aether-tui.exe",
   "src-tauri/target/release/aether-observer.exe",
   "src-tauri/target/release/agent-radar-history.exe",
   "src-tauri/target/release/aether-agy-statusline.exe",
   "crates/aether-worktrees/target/release/aether-worktrees.exe"]}],
 "keep":["src-tauri/target","crates/aether-worktrees/target"],
 "limits":{"timeSecs":9000,"recheckSecs":1800,"idleSecs":900,"logMb":64,"cost":null},
 "retry":{"on":["infrastructure"],"max":1},"recheck":["clean","base"],"effects":"none"}
```

La de Linux cambia `needs.os`, quita `.exe` de las rutas e instala antes `zsh`, como hace el piloto (`.aether/cloud.json:36-41`).

- **Tiempo.** Los 150 minutos son los mismos de C1: los 75 estimados y un reintento.
- **Dinero.** `cost: null` prohíbe gastar, así que solo vale en un repositorio público o dentro del uso incluido. Con C28 y un repositorio privado hay que fijar un importe: 180 minutos, contadas las comprobaciones, a 0,010 USD y con el margen del 10 % de la sección 13.3 son 1,98 USD.
- **Memoria y disco.** Quedan en `null` hasta que E0 los mida.
- **Pruebas que ya fallan.** Un paso que falla detiene los siguientes: con las 19 pruebas pendientes no se llegaría a compilar. Mientras sigan ahí, se lanzan dos ejecuciones del mismo commit, una con las pruebas y otra con los ejecutables, que llegan como «compilado, sin probar».

**Qué debe corregir C1 sobre los flujos actuales:**

| Punto | Hoy | Con C1 |
|---|---|---|
| Versión de Aether | `release.yml` descarga solo el último commit (`.github/workflows/release.yml:30`, [valor por defecto de la acción](https://raw.githubusercontent.com/actions/checkout/main/README.md)). La cuenta de commits queda en 1 y la versión acabaría en `.0` (`src-tauri/src/version/label.rs:8-10`) | Historial completo |
| Versión de Rust | La estable del día (`.github/workflows/release.yml:40`, `.aether/cloud.json:16,39`) | `rust-toolchain.toml` (pregunta P16) |
| Pruebas que ya fallan | No constan por sistema | Una lista por sistema; una rama se acepta si no la aumenta |
| Pruebas de Linux | No se repiten en `release.yml` (`.github/workflows/release.yml:94`) | `full` y `release` en los dos sistemas |

**Recorrido completo.** El usuario autoriza publicar la rama candidata en GitHub. Los dos ejecutores trabajan a la vez, y Aether deja los archivos en una carpeta, sin instalarlos. Con los dos recibos correctos del mismo commit, `develop` puede avanzar si el usuario lo autoriza (`AGENTS.md:19`). `/merge` hoy se niega en un proyecto que solo usa Git en el PC (`src-tauri/src/aether/direct/mission.rs:352`); C8 añade la excepción del recibo válido.

**Firma de código.** `release.yml` no tiene ningún paso de firma. Firmar identifica al editor, pero [no elimina de inmediato el aviso de SmartScreen](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation). Será un trabajo separado, con aprobación humana, y la clave no llegará a máquinas de compilación ni a agentes. Opciones según [Microsoft](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) (27-12-2026):

| Opción | Precio | Condición |
|---|---|---|
| Azure Artifact Signing | Unos 9,99 USD al mes | Particulares, solo de Estados Unidos y Canadá; organizaciones, también de la Unión Europea y Reino Unido |
| Certificado OV | Entre 150 y 300 USD al año | Ninguna geográfica indicada |
| SignPath Foundation | Gratis | Código abierto que cumpla sus requisitos |

**Licencias.**

| Herramienta | Condición | Consecuencia |
|---|---|---|
| Build Tools 2022 | [Exige una licencia válida de Visual Studio](https://visualstudio.microsoft.com/license-terms/vs2022-ga-diagnosticbuildtools/) y equipos propios, alojados en Azure o dedicados solo al titular | Excluida de mercados de terceros. Si una máquina virtual de otra nube cuenta como dedicada requiere criterio legal |
| cargo-xwin | Usarla [implica aceptar la licencia de Microsoft](https://raw.githubusercontent.com/rust-cross/cargo-xwin/main/README.md) para sus bibliotecas y su SDK | Aviso y confirmación por máquina |
| SDK de Apple | [Solo en equipos Apple](https://www.apple.com/legal/sla/docs/xcode.pdf) | Sin compilación para macOS desde Linux |

[Volver al índice](#indice)

---

<a id="t18"></a>

## T18. Detalle de entrenamiento y GPU

Este apartado completa la sección 18 y conserva su numeración: T18.4 detalla la 18.4. Los precios de las GPU están en T13 y el significado exacto de cada clave, en T6.3. Todo es propuesta. Corresponde a las unidades C32 (puntos de control), C33 (GPU y métricas) y C34 (recetas de entrenamiento), con C35 para copiar y comprobar; Google (C31) es el primer destino de nube y Jobs (C29) una alternativa.

### T18.1 Ejemplo de campos y plantillas

Fragmento de una receta, con campos de C32, C33 y C34 que hoy son un borrador:

```json
{"needs":{"gpu":{"count":1,"vendor":"nvidia","memoryClassGb":24,"precision":["bf16"]}},
 "checkpoint":{"detector":"hf-trainer","everySecs":900,"keepLast":3,"keepBest":1,
  "graceSecs":600,"resume":"auto"},
 "metrics":{"select":{"name":"eval_loss","goal":"min"}},
 "stopWhen":[{"metric":"loss","is":"nan"},{"gpuUtilBelow":5,"forSecs":1200}],
 "trial":{"params":{"max_steps":50},"timeSecs":900}}
```

La memoria se pide como cantidad asignada, no por el nombre de la tarjeta, porque algunas ofertas alquilan una fracción. `memoryClassGb` admitirá un margen, ya que una tarjeta de 24 GB puede informar de algo menos; su valor debe fijarse con medidas.

| Plantilla | Clase | Herramienta | Cuándo |
|---|---|---|---|
| Entrenar, ajustar | `task` | La del proyecto | C34, fase 6 |
| Evaluar, inferir por lotes | `task` o `array` | La del proyecto | C34, fase 6 |
| Cuaderno con parámetros | `task` | Papermill | C34, fase 6 |
| Búsqueda de hiperparámetros | `array` con `each.open`, que admite elementos nuevos | Optuna | C38, solo si un caso la pide |
| Cuaderno interactivo | `service` con parada por inactividad | Jupyter | Fase 8 |
| Servir un modelo | `service` | vLLM u Ollama | Fase 8 |
| Entrenamiento en varias máquinas | `task` con `members` | torchrun | Fase 8 |

### T18.2 Puntos de control

El programa usa el contrato de T6.4: guarda en `AETHER_CHECKPOINTS`, carga `AETHER_RESUME_FROM` si está definida, anota el paso en `AETHER_REPORT` y recibe el intervalo en `AETHER_CHECKPOINT_EVERY_SECS`. Trainer, de Hugging Face, guarda [por pasos, épocas o mejor resultado](https://huggingface.co/docs/transformers/main/en/main_classes/trainer); Lightning sí admite [un intervalo de tiempo](https://lightning.ai/docs/pytorch/stable/api/lightning.pytorch.callbacks.ModelCheckpoint.html).

| Detector | Señal de guardado completo |
|---|---|
| `hf-trainer` | `trainer_state.json` legible, [escrito después del resto](https://github.com/huggingface/transformers/blob/main/src/transformers/trainer.py), y sin `checkpoint-is-incomplete.txt`, [la marca del guardado anticipado](https://github.com/huggingface/transformers/blob/main/src/transformers/trainer_jit_checkpoint.py) |
| `dcp` (puntos distribuidos de PyTorch) | Existe `.metadata`, que [se escribe con otro nombre y se renombra](https://github.com/pytorch/pytorch/blob/v2.16.0/torch/distributed/checkpoint/filesystem.py) |
| `lightning` | Archivo final; el guardado local usa [uno temporal y lo renombra](https://raw.githubusercontent.com/Lightning-AI/pytorch-lightning/master/src/lightning/fabric/utilities/cloud_io.py) |
| `safetensors` | El tamaño coincide con [la cabecera](https://raw.githubusercontent.com/huggingface/safetensors/main/README.md) |
| `marker` | El programa escribe `DONE.json` con el paso; sirve para cualquier otro caso |

Aether nunca abrirá el contenido de un punto: la documentación de `torch.load` advierte de que [no deben cargarse datos de origen no confiable](https://docs.pytorch.org/docs/2.16/generated/torch.load.html).

**Antes y después de C32.**

1. **Sin C32.** En Google el programa guarda en disco y se copia cada punto completo al almacén independiente. Hay que comprobar manualmente que otra máquina puede leerlo antes de retirar la primera. **Alternativa con C29.** El programa escribe directamente en el bucket montado, como [recomienda Hugging Face](https://huggingface.co/docs/hub/jobs-training), porque el disco del trabajo se descarta al terminar. Para seguir, el usuario lanza otro trabajo con el mismo bucket. Aether no comprueba los puntos.
2. **Con C32 y C35.** El programa escribe en el disco del trabajo y el supervisor sube cada punto completo y lo comprueba. A partir de ahí la reanudación puede ser automática.

**Subida y conservación, con C32.** Al detectar un punto completo, el supervisor:

1. Crea enlaces duros, o una copia, para que la rotación del programa no borre lo que se está subiendo.
2. Calcula SHA-256, copia los archivos al almacén, vuelve a leerlos y compara tamaño y huella.
3. Sube el manifiesto al final. Sin manifiesto, el punto no existe.
4. Conserva los últimos `keepLast` y los mejores `keepBest`. Nunca borra el último verificado antes de verificar otro.
5. Si subir tarda más que el intervalo, salta puntos intermedios y muestra la pérdida máxima real.

**El bucket.** Los archivos [no tienen versiones y borrar es inmediato y definitivo](https://huggingface.co/docs/hub/storage-buckets), y un bucket solo es privado si se pide al crearlo. Aether lo crea privado, y se niega a usar uno público con datos que no lo sean. Una cuenta gratuita incluye [100 GB de almacenamiento privado](https://huggingface.co/docs/hub/storage-limits) (27-12-2026). Con más datos, u otro proveedor de cómputo, hace falta otro almacén (sección 10.7).

**Cuánto cabe** (estimación). En 15 minutos a 100 Mbps se suben unos 11 GB. Un modelo de 7.000 millones de parámetros con el optimizador completo puede ocupar 70 GB y pediría unos 620 Mbps. Tres puntos como ese no caben en 100 GB. Un ajuste LoRA, que solo entrena una pequeña parte de los parámetros, cabe con holgura.

### T18.3 Reanudar en otra máquina

| Cambio | Decisión propuesta |
|---|---|
| Misma GPU y misma cantidad | Automática |
| Otra NVIDIA con memoria suficiente y la misma precisión | Automática con `resume: "auto"`; los números serán distintos. Con `"same"`, no |
| Otra cantidad de GPU | Solo si el código usa DCP, que [redistribuye el estado](https://docs.pytorch.org/tutorials/recipes/distributed_checkpoint_recipe.html), o un punto consolidado |
| De NVIDIA a AMD | Experimento derivado, no reanudación |
| Menos memoria | Solo con una alternativa escrita en la receta |

El intento nuevo sigue estos pasos:

1. Existe un recibo final del intento anterior. Si la máquina ya no existe, se busca en el almacén antes de darlo por interrumpido (sección 14.2).
2. `start` lleva en `used` los intentos, segundos y dinero ya consumidos, de modo que los límites siguen siendo los de la ejecución aunque decida otra máquina.
3. Se comprueban las huellas del punto y la compatibilidad de la GPU.
4. El primer paso anotado debe ser posterior al guardado. Si es el 1, el programa ignoró el punto y se detiene.
5. Si el punto no carga, se prueba el anterior una sola vez.

Alquilar una sustituta con el PC apagado exige una máquina propia encendida, con una clave limitada del proveedor, y la autorización de la pregunta P8.

### T18.4 Compatibilidad

| PyTorch | CUDA (estable) | Controlador NVIDIA | ROCm |
|---|---|---|---|
| 2.16 | 13.2 | 580 o posterior | 10.1 |
| 2.15 | 13.2 | 580 o posterior | 7.14 |
| 2.14 | 12.6, 13.0, 13.2 | 525 o posterior con CUDA 12; 580 o posterior con CUDA 13 | 7.14 |
| 2.13 y 2.12 | 12.6, 13.0 | Igual que 2.14 | 7.2 |

Fuentes, consultadas el 27-12-2026: [matriz de PyTorch](https://raw.githubusercontent.com/pytorch/pytorch/main/RELEASE.md) y [controladores de NVIDIA](https://docs.nvidia.com/deploy/cuda-compatibility/latest/minor-version-compatibility.html). Aether llevará esta tabla con su fecha; una versión que no figure aparecerá como «sin comprobar».

- **Antes de alquilar.** `needs.gpu.cuda` es la versión mínima. En RunPod equivale a [`minCudaVersion`](https://docs.runpod.io/api-reference-v2/pods/create-a-pod.md).
- **Al llegar.** La sonda anota modelo, memoria asignada, controlador, CUDA y resultado de una operación real. Si no cumple, el intento acaba en `failed`, clase `infrastructure`, sin copiar datos.
- **Prueba corta (`trial`).** Es una ejecución hija con sus propios parámetros. Debe completar unos pasos, un guardado y una reanudación. Es obligatoria en un alquiler largo con GPU (sección 11.5).

### T18.5 Métricas, parada y búsqueda

| Condición de `stopWhen` | Significado | Resultado del intento |
|---|---|---|
| `metric` con `is: "nan"` | La métrica deja de ser un número | Parada; se conserva el último punto verificado |
| `metric` con `reaches` | Objetivo alcanzado | Parada con resultado correcto |
| `metric` con `stalledSecs` | No mejora en ese tiempo | Parada; se conserva el mejor punto |
| `gpuUtilBelow` con `forSecs` | GPU ociosa | Parada, para no pagar una máquina sin trabajo |

Toda parada pide antes un último guardado y espera `graceSecs`. El vocabulario del resultado está en la sección 8.3.

**Comparación.** La tabla de experimentos usa la métrica `select`, fijada antes de lanzar, y muestra paso, coste, duración, commit y versión de los datos.

**Búsqueda (C38).** Un único proceso de Optuna usará [`ask` y `tell`](https://optuna.readthedocs.io/en/stable/tutorial/20_recipes/009_ask_and_tell.html). Cada propuesta será un elemento de la serie, hasta `limits.runs`, y solo se lanzará si su coste máximo cabe en el dinero libre.

### T18.6 Varias GPU

En una máquina basta una orden en la receta: `torchrun --standalone --nproc-per-node=gpu`. Entre varias, [el fallo de un proceso detiene a todos](https://raw.githubusercontent.com/pytorch/pytorch/v2.16.0/torch/distributed/run.py) y se vuelve al último punto, por lo que solo tiene sentido dentro de la red de un mismo proveedor. Hugging Face Jobs ofrece [grupos de red](https://huggingface.co/docs/hub/jobs-configuration) para ese caso; Aether no los usará hasta la fase 8.

### T18.7 Comportamiento de cada proveedor

| Proveedor | Corte puesto por el proveedor | Qué ocurre con el disco | Qué hace Aether |
|---|---|---|---|
| Hugging Face Jobs | [`--timeout`](https://huggingface.co/docs/hub/jobs-configuration), por intento; 30 minutos si no se indica | [Se descarta al terminar](https://huggingface.co/docs/hub/jobs-training) | Un solo intento, los dos límites de tiempo y todo en el bucket |
| RunPod | [`stopAt`](https://docs.runpod.io/pods/pod-lifecycle.md) detiene, normalmente en unos 90 segundos; no borra | Se vacía al detenerse | Política de reinicio fija y borrado del pod |
| Google Compute Engine | [`terminationTime`](https://docs.cloud.google.com/compute/docs/instances/limit-vm-runtime): permite detener o borrar al crear; elegir detener para conservar el estado | Se conserva y se cobra si se detiene | La GPU [exige cuota](https://docs.cloud.google.com/compute/docs/gpus/about-gpus) aprobada antes |
| Modal | Por función, [24 h como máximo](https://modal.com/docs/guide/timeouts) | No estudiado | Sin adaptador previsto |
| Lambda | No encontrado | No estudiado | Con [dstack](https://dstack.ai/docs/concepts/backends/), fase 8 |
| Vast.ai | [No figura al crear la instancia](https://docs.vast.ai/api-reference/instances/create-instance.md) | No estudiado | Con dstack, fase 8; solo material que podría ser público |

**Google Compute Engine (C31).** Antes del intento corto, comprobar la cuota del modelo de GPU en esa zona, la disponibilidad y los cargos que cubre cada concesión. Una GPU concedida no implica descuento, y un descuento no concede cuota. Guardar en una ubicación privada que sobreviva a la VM. Sin permiso para restaurar allí o sin prueba de lectura del punto recibido, no anunciar reanudación. Un error de cuota no habilita otro proveedor.

**Hugging Face Jobs (C29, opcional).**

- `--timeout` empieza a contar al arrancar el intento, con la descarga de la imagen incluida. La espera de la GPU va aparte y puede durar 24 horas por defecto.
- Aether calcula los dos límites para que `--scheduling-timeout` más `--timeout` no pase de `deadline_ms`. Si vence la espera, el resultado es `no_capacity`.
- El trabajo se identifica con etiquetas de ejecución e intento, y se busca por ellas si la respuesta se pierde.
- El saldo es prepagado y, [al llegar a cero, los trabajos se detienen](https://huggingface.co/docs/hub/billing). Con la recarga automática desactivada, es un tope en dinero; con ella activada, desaparece. El saldo comprado caduca.
- Un trabajo terminado como `COMPLETED` solo indica que la orden acabó bien, [no que los archivos estén guardados](https://huggingface.co/docs/hub/jobs-manage). Aether lo da por bueno al leer el recibo.

**RunPod (C37).** Un pod es su contenedor alquilado. Su política normal vuelve a arrancar el contenedor cada vez que el programa termina, aunque termine bien, y seguiría cobrando hasta `stopAt`. Aether envía siempre este fragmento al crearlo:

```json
{"restarts":{"policy":"NEVER","terminateOnExit":true},"stopAt":"2026-12-28T08:00:00Z"}
```

- Al acabar el supervisor, el pod se borra solo. El corte por `stopAt` puede dejarlo detenido sin su disco efímero. Aether concilia el resultado antes de pedir el borrado (T14.3).
- Detenerlo vacía el disco del contenedor, así que lo que no haya salido antes se pierde. Sin un almacén no se alquila.
- Se usa solo disco de contenedor, porque un volumen se sigue cobrando con el pod detenido (T13).
- No se abre SSH: el supervisor recibe la petición al arrancar y deja todo en el almacén.
- El cerrojo de T6.2 solo protege si el estado sobrevive. En un contenedor efímero se exige desactivar reinicios y repeticiones del proveedor; no se deduce exclusión de un archivo que podría haber desaparecido.

En los dos casos no hay una máquina que administrar ni systemd: `aether-node exec` es el proceso principal del contenedor.

**Confianza.** Se asigna a la oferta, no a la marca. Community Cloud, de RunPod, se trata como mercado de terceros. En Vast.ai, [la documentación aconseja no guardar credenciales en las instancias](https://docs.vast.ai/guides/reference/faq/security.md).

**Comparar ofertas.** `coste hasta terminar = precio por hora × (pasos pendientes ÷ pasos por hora) + costes fijos`. Los pasos por hora salen de la prueba corta en cada modelo de GPU. Con esa cifra se aplica la regla de la sección 9.3. Sin ella, la tarjeta muestra precio por hora y coste máximo de la ventana aprobada, y pide elegir.

### T18.8 Registro de modelos y reproducibilidad

El registro usa la tabla `data_versions` (T7.2): nombre, versión, alias y huella del modelo, con su paso y sus métricas, y un enlace a la ejecución de la que salió. Coincide con los conceptos del [registro de MLflow](https://mlflow.org/docs/latest/ml/model-registry/), lo que facilitará exportarlo.

| Nivel | Qué significa | Quién lo consigue |
|---|---|---|
| Registrado | Consta con qué código, datos y entorno se hizo | Aether |
| Repetible | Puede volver a ejecutarse con las mismas entradas | Aether |
| Comparable | Varias semillas dan resultados cercanos | El experimento |
| Idéntico | Comprobado bit a bit en el mismo hardware | El código, si lo admite |

### T18.9 Orden de cierre

| Paso | Quién | Si falla |
|---|---|---|
| 1. Última métrica y último guardado | Programa, dentro de `graceSecs` | Se conserva el último punto verificado |
| 2. Exportar el modelo | Programa | El intento acaba en `failed`; los puntos siguen disponibles |
| 3. Subir archivos y comprobar huellas | Supervisor | Se repite mientras quede tiempo |
| 4. Subir el final del registro | Supervisor | Igual |
| 5. Subir `runs/<ejecución>/<intento>/receipt.json`, lo último | Supervisor | No se pide borrar la máquina |
| 6. Leer el recibo y anotar el modelo | Responsable de la ejecución: el PC o la máquina que tenga el plan | Queda pendiente hasta que alguno se encienda |
| 7. Borrar, y confirmar con `find` que no existe | Responsable; en RunPod, el propio pod | «Modelo guardado, cierre pendiente» |
| 8. Avisar | Responsable | El resultado aparece al abrir Aether |

`AETHER_DEADLINE` es anterior al corte del proveedor, para dejar tiempo a los pasos 3 a 5. El margen se calcula con la velocidad de subida medida en la prueba corta.

Con el PC apagado, un responsable disponible puede completar los pasos 6 a 8. Si no lo hay, esperan: el fin normal de Jobs o de un pod autodestruido puede detener el cómputo, pero se debe confirmar al volver. En una máquina de Google sigue cobrándose el disco hasta que alguien la borre (T8.5).

### T18.10 Qué debe aportar el primer entrenamiento

| Dato | Para qué |
|---|---|
| Una orden que ya funcione en una sola GPU | Convertirla en receta sin depurar dos cosas a la vez |
| Biblioteca y versión | Elegir el detector y la fila de compatibilidad |
| Duración aproximada y memoria usada | Elegir la GPU y el tope |
| Tamaño de los datos y dónde están | Decidir si basta el bucket |
| Tamaño de un punto de control | Fijar el intervalo y cuántos se conservan |
| Métrica y objetivo | `metrics.select` y `stopWhen` |

La primera prueba puede hacerse en una VM de Google con cuota de GPU, copiando un punto completo al almacén y comprobando una reanudación sin el disco original. No presupone créditos utilizables ni autoriza el gasto.

Como alternativa, el usuario puede lanzarlo a mano en Hugging Face Jobs. Es una acción de pago, que decide y ejecuta él. Los nombres en mayúsculas son ejemplos:

```bash
hf buckets create CUENTA/experimentos --private
hf jobs uv run --detach --flavor l4x1 --timeout 2h --scheduling-timeout 30m \
  -v hf://buckets/CUENTA/experimentos:/ckpt -- train.py --output_dir /ckpt/prueba-1
```

El coste máximo es el precio por hora de T13 multiplicado por las dos horas. Interrumpirlo a propósito y volver a lanzarlo con el mismo bucket y la opción de reanudar de su biblioteca comprueba si el código continúa donde estaba. Modal es otra opción para esta prueba, porque su plan gratuito [incluye 30 USD de crédito al mes](https://modal.com/pricing) (27-12-2026).

[Volver al índice](#indice)

---

<a id="t19"></a>

## T19. Formato de los flujos

Este apartado completa la sección 19 con lo que necesita quien construye: la orden `aether run` y la herramienta `aether_run`, que llegan con C39 (la puerta para guiones y agentes); el ejemplo A completo como guion; y el borrador del formato declarativo, que solo se construirá si se abre C41 (formato) y C42 (motor). Las claves de receta están en la sección 6.3 y en T6.3. Todo es propuesta, salvo lo que lleva una ruta con número de línea.

### T19.1 Acciones de `aether run` y `aether_run`

Un guion usa la orden `aether run`; un agente, la herramienta `aether_run` o la misma orden. Las dos llegan al mismo código y admiten las mismas acciones. Una **hija** es la ejecución que resulta de una petición; el **sobre** es la clave `delegated` de quien pide.

| Acción | Orden | Respuesta |
|---|---|---|
| `list` | `aether run list` | Lo que queda del sobre y cada hija con su estado |
| `request` | `aether run request <clave> '<json>'` | Vuelve enseguida con `accepted` o `pending` |
| `wait` | `aether run wait <clave>…` | Cuando todas han acabado, una lista con un resultado por clave, en el mismo orden |
| `cancel` | `aether run cancel <clave>` | El estado de esa hija. Solo alcanza a las hijas de quien la pide |

Una petición tiene una de estas dos formas:

```jsonl
{"recipe":"project:verify.full","code":"a1b2c3d…","params":{},"needs":{"os":"linux"},"limits":{"timeSecs":3600}}
{"to":"implementar","task":"Corrige lo que señalan estos recibos","evidence":["probar-1"],"limits":{"timeSecs":3600}}
```

| Campo | Regla |
|---|---|
| `recipe` | Nombre de una receta. `needs`, `limits`, `params` e `inputs` la modifican como indica T6.3 |
| `code` | El código de quien pide o un commit entregado por una de sus hijas. Cualquier otro se rechaza. Si falta, el de quien pide; en un agente, su último commit |
| `to` | Clave de un agente ya pedido: le da otro encargo, que conserva su conversación |
| `evidence` | Claves cuyos recibos y final de registro se entregan con el encargo, marcados como no confiables. Si `failed_tests` y `base_failed_tests` se conocen, solo van las pruebas nuevas |

Cada elemento que devuelve `wait` tiene esta forma. Lo que no se conoce o no se aplica es `null`:

```json
{"key":"probar-1","run":"9b1e4c70-55d2-4f0a-8a31-7f2c6e0d1b94","attempt":1,
 "outcome":"failed","class":"code","verdict":null,"reason":null,"commit":"a1b2c3d…",
 "failed_tests":["notas::busca_por_etiqueta"],"findings":null,"values":{"tests_failed":1},
 "metrics":{},"outputs":[],"cost_micro":0,"summary":"1 prueba nueva falla"}
```

- En un agente, el resultado es el de su encargo y no el de su proceso: aparece cuando el encargo queda en `done`, aunque el agente siga vivo. `commit` es el que entregó con ese encargo, y no cambia después.
- Un encargo de edición sin ningún commit nuevo acaba en `failed`, con `reason: no_change`.
- Un resultado malo no es un error de la orden, que termina con código 0. Con `2`, la petición está mal formada; con `3`, se negó (`denied`) o la clave ya existe con otro contenido (`conflict`); con `4`, la orden se usó fuera de una ejecución con sobre. El motivo sale en JSON por la salida de errores.
- En la herramienta, `wait` admite `maxSecs` y vuelve con lo que haya en ese tiempo, para no depender de cuánto espera cada CLI. Un agente tampoco necesita esperar: puede terminar su turno y recibir el resultado como un encargo nuevo.

Hoy el lanzador `aether` no tiene la orden `run` (`npm/aether/bin/aether.js:39-50`). En una cuenta de compilación solo se instala el nodo, así que el supervisor pondrá al principio del `PATH` del intento una orden `aether` que atiende `run`. Es el método que ya usa la cola de compilaciones (`crates/aether-worktrees/src/shim.rs:1-6`).

### T19.2 Reglas de las hijas

**Qué ocurre al pedir.** El responsable, la máquina que decide el paso siguiente (sección 6.9), sigue este orden:

1. Busca la pareja formada por quien pide y la clave, que es única en `runs` (`parent_run` y `child_key`, T7.2). Si existe con la misma huella de petición, devuelve su estado. Si la huella es otra, responde `conflict`.
2. Si la petición está prohibida (sección 19.5), responde `denied`.
3. Si cabe en el sobre, guarda la hija y su reserva de dinero en una sola transacción, con la aprobación `by: run:<id>` (T6.9), y responde `accepted`.
4. Si no cabe, guarda la propuesta, crea una tarjeta y responde `pending`. `wait` espera también a la persona; si dice que no, la hija acaba en `refused`, con `reason: not_approved`.

**Cómo viaja.** No se abre ningún puerto. La orden deja la petición en la carpeta del intento, el responsable la recoge por el enlace como un suceso y contesta con `put`; la respuesta aparece en `inbox/`. Con Aether abierto tarda segundos. Con el PC apagado la recoge `tick`, que se ejecuta cada dos minutos (T6.5), de modo que cada paso puede empezar hasta dos minutos más tarde.

**Reglas de vida.**

- Una hija no puede pedir otras: hay un solo nivel.
- Una tarea con sobre coordina y no trabaja: no ocupa el turno de trabajos pesados de su máquina y se limita a un hilo y 512 MB (propuesta). Si ocupara el turno, una hija enviada a la misma máquina esperaría para siempre.
- `limits.timeSecs` del guion incluye la espera por sus hijas. `delegated.timeSecs` es la suma del tiempo activo de todas ellas.
- `limits.cost` del guion es el máximo de toda la ejecución, hijas incluidas. Todas gastan del mismo importe, que se reserva a nombre de la ejecución raíz (sección 13).
- Si el intento del guion se interrumpe y habrá otro, las hijas continúan. Si el guion acaba, se pide parar a las que sigan en marcha y se cierran sus agentes; lo entregado se conserva.

**Cómo se escribe un guion que se puede repetir.** El intento nuevo empieza por la primera línea. Llega al mismo punto sin repetir trabajo si cumple cuatro condiciones:

1. Cada clave sale del lugar del guion y del número de pasada, nunca de la hora ni de un valor aleatorio.
2. Las decisiones usan solo parámetros y resultados de `wait`.
3. El guion no publica, envía ni borra nada por su cuenta. Así puede declarar `effects: idempotent`.
4. Cada bucle tiene un máximo escrito.

Un guion con un error acaba en `failed` y no se reintenta. Corregirlo exige otro commit y, por tanto, otra ejecución, que empieza de cero; los commits y recibos anteriores siguen disponibles.

### T19.3 Ejemplo A como guion

Codex implementa; GitHub Actions compila en Windows mientras `taller` prueba en Linux; los errores vuelven a Codex; Claude revisa y la persona decide. Son cuatro archivos del proyecto. Se propone que C39 los incluya con Aether, para usarlos sin escribir nada.

`.aether/recipes/implementar.json` y `.aether/recipes/revisar.json`:

```json
{"recipe":1,"name":"implementar","title":"Implementar con Codex","kind":"agent","source":"project",
 "agent":"codex","mode":"autonomous","access":"edit","task":"{{objetivo}}",
 "params":{"objetivo":{"type":"text","required":true}},
 "needs":{"os":"linux"},"limits":{"timeSecs":14400},"effects":"external"}
```

```json
{"recipe":1,"name":"revisar","title":"Revisar con Claude","kind":"agent","source":"project",
 "agent":"claude","mode":"autonomous","access":"read","returns":"findings",
 "task":"Revisa estos cambios frente al objetivo: {{objetivo}}",
 "params":{"objetivo":{"type":"text","required":true}},
 "needs":{"os":"linux"},"limits":{"timeSecs":1800},"effects":"external"}
```

`.aether/recipes/entrega.json`, la receta del guion:

```json
{"recipe":1,"name":"entrega","title":"Implementar, verificar y revisar","kind":"task","source":"project",
 "params":{"objetivo":{"type":"text","required":true}},
 "env":{"kind":"native","tools":{"node":{"version":"24"}}},
 "steps":[{"run":["node",".aether/flows/entrega.mjs"]}],
 "needs":{"os":"linux"},
 "limits":{"timeSecs":32400,"cost":{"currency":"USD","max_micro":2500000}},
 "delegated":{"recipes":["implementar","revisar","project:build","project:verify.full"],
              "runs":10,"parallel":2,"timeSecs":41400,
              "cost":{"currency":"USD","max_micro":2500000}},
 "retry":{"on":["infrastructure"],"max":2},"effects":"idempotent"}
```

`.aether/flows/entrega.mjs`:

```js
import { execFileSync } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";

const aether = (...args) => JSON.parse(execFileSync("aether", ["run", ...args], { encoding: "utf8" }));
const pedir = (clave, trabajo) => aether("request", clave, JSON.stringify(trabajo));
const esperar = (...claves) => aether("wait", ...claves);
const bien = r => r.outcome === "ok" || r.verdict === "preexisting";
const { objetivo } = JSON.parse(readFileSync(process.env.AETHER_PARAMS, "utf8"));
const PASADAS = 3;
let final = "Se agotaron las pasadas", lista = false;

pedir("implementar", { recipe: "implementar", params: { objetivo } });
let [entrega] = esperar("implementar");

for (let n = 1; n <= PASADAS; n++) {
  if (!bien(entrega)) { final = `Codex no entregó: ${entrega.summary}`; break; }
  const code = entrega.commit;
  pedir(`compilar-${n}`, { recipe: "project:build", code, needs: { os: "windows", arch: "x64" },
    limits: { timeSecs: 3600, cost: { currency: "USD", max_micro: 750000 } } });
  pedir(`probar-${n}`, { recipe: "project:verify.full", code, needs: { os: "linux", arch: "x64" },
    limits: { timeSecs: 3600 } });
  const malas = esperar(`compilar-${n}`, `probar-${n}`).filter(r => !bien(r));
  if (malas.some(r => r.class !== "code")) { final = "Hace falta una persona: no es un fallo del código"; break; }

  if (!malas.length) {
    pedir(`revisar-${n}`, { recipe: "revisar", code, params: { objetivo } });
    const [revision] = esperar(`revisar-${n}`);
    if (!bien(revision)) { final = "La revisión no terminó"; break; }
    if (!revision.findings.some(h => h.severity === "blocker")) { final = "Lista para decidir"; lista = true; break; }
    malas.push(revision);
  }
  if (n === PASADAS) break;
  pedir(`corregir-${n}`, { to: "implementar", task: "Corrige lo que señalan estos recibos",
    evidence: malas.map(r => r.key), limits: { timeSecs: 3600 } });
  [entrega] = esperar(`corregir-${n}`);
}

appendFileSync(process.env.AETHER_REPORT,
  JSON.stringify({ type: "result", values: { lista, commit: entrega.commit }, summary: final }) + "\n");
process.exitCode = lista ? 0 : 1;
```

La petición del chat añade el objetivo, el responsable y las máquinas autorizadas:

```json
{"recipe":"entrega","owner":"taller-planes",
 "params":{"objetivo":"Añadir la búsqueda por etiqueta con sus pruebas"},
 "machines":["taller","taller-agentes","github-actions"]}
```

- `taller`, `taller-agentes` y `taller-planes` son tres cuentas del mismo equipo (sección 5.4). El guion y las pruebas corren en la primera; Codex y Claude, en la segunda; la tercera decide y guarda las claves. Quien reparte es el permiso de cada máquina, así que las recetas no nombran equipos y sirven en otro proyecto.
- El recibo de `compilar-n` lleva `built_on: windows-x64` y `tested_on: null`: «compilado, sin probar». Las pruebas en Linux no demuestran que el `.exe` funcione. Para probarlo se cambia `project:build` por una receta que también ejecute las pruebas en Windows (sección 17.10).
- Compilar en GitHub un commit que solo existe en `taller-agentes` exige publicar una rama temporal, con el permiso de ese proyecto (C17, pregunta P11). Con el PC apagado, `taller-planes` necesita además una credencial propia de GitHub.
- `findings` es la opinión de un modelo: puede pedir otra pasada, dentro del máximo, pero no aprobar ni integrar.

**Comprobación histórica consignada en el borrador.** El 27-12-2026 se ejecutaron este guion y el de la sección 19.1 contra un sustituto de `aether run` que aplica las reglas de T19.2: claves únicas, `conflict` y commits conocidos. Se recorrieron 428 secuencias distintas de hijas y resultados, y se cortó el guion en cada una de sus llamadas, antes y después de quedar guardada: 13.068 cortes. En todos, el segundo arranque terminó con las mismas hijas, ninguna repetida, y con el mismo resultado. Los máximos observados fueron 10 hijas y 6 turnos. La prueba comprueba los guiones, no la puerta de C39, que aún no existe.

### T19.4 Peor caso del ejemplo A

Es una estimación a partir de los límites, no una medida:

| Concepto | Cálculo | Máximo |
|---|---|---|
| Ejecuciones hijas | 1 de Codex + 3 compilaciones + 3 pruebas + 3 revisiones | 10 |
| Turnos de agente | 1 inicial + 2 correcciones + 3 revisiones | 6 |
| Tiempo activo de las hijas | 4 h de Codex + 3 h + 3 h + 1,5 h de Claude | 11,5 h, el límite del sobre |
| Duración sin esperas de turno | 4 h de Codex + 3 h con compilar y probar a la vez + 1,5 h de Claude | 8,5 h; el límite del guion es de 9 h |
| Dinero de máquinas | 3 × 60 min × 0,010 USD | 1,80 USD. Se autorizan 3 × 0,75 = 2,25, dentro del tope de 2,50 |

El precio es el de Windows x64 de 2 núcleos en [GitHub Actions](https://docs.github.com/en/billing/reference/actions-runner-pricing) a 27-12-2026, para un repositorio privado y sin descontar el uso incluido en el plan. En uno público no se cobra y `cost` puede ser `null`. El consumo de las suscripciones de Codex y Claude va aparte.

### T19.5 Formato declarativo (borrador hasta C41)

Un flujo declarativo es una receta con `kind: workflow` cuyos pasos decide un motor en la máquina responsable. Las claves están en T6.3; este es su significado:

| Paso | Qué hace |
|---|---|
| `run` | Crea una ejecución a partir de una receta con nombre o escrita dentro |
| `assign` | Da otro encargo a un agente del flujo que sigue vivo |
| `repeat` | Repite `steps` hasta cumplir `until`, con `max` obligatorio; `between` corre solo si queda otra pasada |
| `each` | Una ejecución por elemento de una lista o rejilla: crea una serie. Con `allowFailed`, un fallo no detiene las demás |
| `select` | Elige, entre las ejecuciones de un `each` que acabaron en `ok`, la mejor según una métrica; con los mismos datos, el mismo resultado |
| `ask` | Pregunta a la persona y espera sin ocupar máquinas |

- **Dependencias.** `after` nombra los pasos previos, que deben acabar en `ok` salvo que `when` diga otra cosa. Lo que no depende entre sí corre en paralelo hasta `limits.parallel`. El `id` es único en el flujo y, dentro de un bucle, nombra su última pasada.
- **Condiciones.** `when` y `until` comparan un hecho de un paso con un valor fijo: `outcome`, `class`, `verdict`, `exit` o `answer`, por igualdad, y `metric` con `min` o `max`. Se combinan con `all` y `any`. No hay un lenguaje de expresiones ni se lee texto de un registro o de una respuesta libre. Un hecho desconocido no cumple.
- **Final de un bucle.** Acaba en `ok` si cumple `until`; en `failed`, si agota `max`, si `between` no deja un commit nuevo o si el mismo paso repite dos veces seguidas el mismo error.
- **Fallos que no son del código.** `environment` y `needs_user` detienen esa rama y preguntan.
- **Límites del formato** (propuesta sin medir): 40 pasos, dos niveles de anidamiento y `max` hasta 10.

**Reinicio.** El motor guarda cada paso en `workflow_nodes` (T7.2). Un intento nuevo relee esa tabla, pregunta por cada hija y decide solo con recibos y encargos terminados. Si una hija no responde, el paso queda en `uncertain` y no se repite.

**Qué se reutilizaría.** El motor nocturno ya elige sin modelo qué hacer después, pero modifica su estado mientras decide y devuelve un solo paso (`src-tauri/src/aether/workbench/night/schedule.rs:36`): C42 separaría la decisión del cambio de estado y devolvería varios pasos. También guarda cada intento antes de lanzarlo y descarta los resultados que llegan tras una pausa o fuera de plazo (`src-tauri/src/aether/workbench/night/engine.rs:240-275`). No se reutilizaría su clasificación de fallos, que busca palabras como «permiso» o «429» en el mensaje (`src-tauri/src/aether/workbench/night/engine.rs:293-347`).

### T19.6 Ejemplo A en formato declarativo

El mismo ejemplo, con las recetas `implementar` y `revisar` de T19.3:

```json
{"recipe":1,"name":"entrega-declarada","title":"Implementar, verificar y revisar",
 "kind":"workflow","source":"project",
 "params":{"objetivo":{"type":"text","required":true}},
 "limits":{"timeSecs":32400,"cost":{"currency":"USD","max_micro":2500000},
           "runs":10,"agentTurns":6,"parallel":2},
 "retry":{"on":["infrastructure"],"max":2},"effects":"idempotent",
 "steps":[
  {"id":"implementar","run":{"recipe":"implementar","params":{"objetivo":"{{objetivo}}"}}},
  {"id":"entrega","after":["implementar"],"repeat":{"max":3,
    "until":{"step":"revisar","metric":"blockers","max":0},
    "steps":[
     {"id":"compilar","run":{"recipe":"project:build","code":"implementar.code",
       "needs":{"os":"windows","arch":"x64"},
       "limits":{"timeSecs":3600,"cost":{"currency":"USD","max_micro":750000}}}},
     {"id":"probar","run":{"recipe":"project:verify.full","code":"implementar.code",
       "needs":{"os":"linux","arch":"x64"},"limits":{"timeSecs":3600}}},
     {"id":"revisar","after":["compilar","probar"],
      "when":{"all":[{"step":"compilar","outcome":"ok"},
        {"any":[{"step":"probar","outcome":"ok"},{"step":"probar","verdict":"preexisting"}]}]},
      "run":{"recipe":"revisar","code":"implementar.code","params":{"objetivo":"{{objetivo}}"}}}],
    "between":[
     {"id":"corregir",
      "when":{"any":[{"step":"compilar","class":"code"},{"step":"probar","class":"code"},
                     {"step":"revisar","metric":"blockers","min":1}]},
      "assign":{"to":"implementar","task":"Corrige lo que señalan estos recibos",
                "evidence":["compilar","probar","revisar"],"limits":{"timeSecs":3600}}}]}},
  {"id":"decidir","after":["entrega"],
   "when":{"any":[{"step":"entrega","outcome":"ok"},{"step":"entrega","outcome":"failed"}]},
   "ask":{"question":"¿Qué se hace con esta entrega?",
     "show":["implementar.diff","compilar.receipt","probar.receipt","revisar.findings","cost"],
     "options":["preparar integración","pedir cambios","descartar"]}}]}
```

| Diferencia | Guion | Formato declarativo |
|---|---|---|
| Qué enseña la tarjeta | El sobre: recetas, máquinas y máximos | Además, todos los pasos y sus condiciones |
| Qué enseña la vista | Las hijas según se piden | También los pasos que faltan |
| Decisión final | El guion acaba y la vista ofrece las opciones | El paso `ask` mantiene abierto el flujo sin ocupar máquinas |
| Tras un reinicio | Se vuelve a leer desde el principio y las claves evitan repetir | Continúa desde `workflow_nodes` |
| Qué hay que construir | Solo C39 | C39, el formato, su validador y el motor |

[Volver al índice](#indice)

---

<a id="t20"></a>

## T20. Catálogo de tecnologías

Este apartado completa las secciones 20 y 21: qué hace cada herramienta, con qué licencia, dónde funciona, cuánto cuesta tenerla y por qué se usa o se descarta. Todo procede de las páginas enlazadas, consultadas el 27-12-2026. «Sin confirmar» significa que la documentación leída no lo dice. Los precios del cómputo están en T13.

### T20.1 Herramientas que se usan

La columna «Windows» indica si la herramienta funciona en el PC que da las órdenes o en una máquina Windows que ejecuta trabajos. Tener un cliente para Windows no significa ejecutar trabajos en Windows.

| Herramienta y licencia | Para qué | Windows | Qué cuesta tenerla | Cómo se usa | Unidad y fase |
|---|---|---|---|---|---|
| GitHub Actions ([ejecutor MIT](https://github.com/actions/runner), servicio propietario) | Compilar y probar en Windows y Linux sin máquina propia | PC y máquina | Minutos, y código publicado. Las máquinas estándar tienen [14 GB de disco](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) | Primer ejecutor. Los flujos `.github/workflows/ci.yml` y `.github/workflows/release.yml` ya funcionan; falta validar el piloto que lanza trabajos desde Aether (`src-tauri/src/aether/cloud/github.rs:159`) | C1, fase 1; C7 y C17, fase 2 |
| `rust-cache` ([LGPL-3.0](https://github.com/Swatinem/rust-cache)) | Conservar dependencias de Rust entre ejecuciones de Actions | PC y máquina | Ninguno; ocupa la caché de GitHub | Se conserva: ya lo usan los dos flujos (`.github/workflows/ci.yml:36`, `.github/workflows/release.yml:42`) | C1 y C7 |
| OpenSSH ([tipo BSD](https://www.openssh.org/)) | Canal, terminales y transporte de Git | PC y máquina, como [componente opcional](https://learn.microsoft.com/en-us/windows-server/administration/openssh/openssh-overview) | Ningún servicio nuevo en el PC | Se usa dentro, sin reenvío de puertos | C10 y C19, fases 2 y 3 |
| systemd ([LGPL-2.1 o posterior](https://raw.githubusercontent.com/systemd/systemd/main/LICENSES/README.md)) | Mantener vivo cada supervisor, limitar su [duración](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) y lanzar horarios | No | Ya está en la mayoría de los Linux; exige [permanencia tras cerrar sesión](https://www.freedesktop.org/software/systemd/man/latest/systemd-run.html) | Se usa dentro | C9, fase 2; planes y horarios, C24 y C26, fase 4 |
| Git ([GPL-2.0](https://raw.githubusercontent.com/git/git/master/COPYING)) | Código exacto de ida y vuelta | PC y máquina | Ninguno: Aether ya lo llama como programa externo (`crates/aether-worktrees/src/git.rs:31`) | Con `git push` y `git fetch` por el mismo SSH | C13, fase 2 |
| rustup y uv ([Apache-2.0 o MIT](https://github.com/astral-sh/uv)), mise ([MIT](https://github.com/jdx/mise)) | Versiones de lenguajes en el entorno `native` | PC y máquina | Un binario cada uno; no instalan Visual Studio | Si el proyecto las declara | C15, fase 2 |
| sccache ([Apache-2.0](https://github.com/mozilla/sccache)) | Caché de compilación en máquinas vacías | PC y máquina | Un proceso local. [No guarda el enlazado](https://raw.githubusercontent.com/mozilla/sccache/main/README.md) | Solo como caché. Aether la activa en los pasos cuyo programa es `cargo` (`crates/aether-worktrees/src/verify.rs:354-355`); `verify.mjs` no la activa en Windows (`scripts/verify.mjs:116`) | C15, fase 2 |
| Tailscale ([BSD-3 en el cliente](https://github.com/tailscale/tailscale)) o [WireGuard](https://www.wireguard.com/install/) | Llegar a equipos detrás de un router | PC y máquina | Tailscale es [gratuito para uso personal](https://tailscale.com/pricing), pero depende de su servicio | Instrucciones en el alta; sin código en Aether | C11, fase 2 |
| ntfy ([Apache-2.0 y GPL-2.0](https://github.com/binwiederhier/ntfy)) | Aviso al teléfono con el PC apagado | No necesita nada en Windows | Gratuito, pero [quien conozca el nombre del tema puede leerlo](https://docs.ntfy.sh/publish/) | El nombre es largo, aleatorio y secreto (pregunta P14) | C24, fase 4 |
| `hf` ([Apache-2.0](https://github.com/huggingface/huggingface_hub)), Hugging Face Jobs y sus *buckets* (almacenes) | Ejecutar un trabajo por minutos, con CPU o GPU, y guardar sus datos | PC; el trabajo corre en un contenedor Linux | [Saldo positivo](https://huggingface.co/docs/hub/jobs-pricing) en la cuenta | Ejecutor opcional. El almacén se [monta con escritura](https://huggingface.co/docs/hub/jobs-configuration) dentro del trabajo | C29, fase 5; puntos de control, C32, fase 6 |
| `gcloud` (licencia sin confirmar) | Crear, buscar y borrar máquinas de Google | [PC](https://docs.cloud.google.com/sdk/docs/install) | Una instalación con Python incluido | Primer proveedor de máquinas gestionado; el piloto manual no exige integrar esta herramienta | C31, fase 5 |
| Google Cloud Storage | Conservar entradas versionadas, puntos y resultados fuera de la VM | Proyecto y ubicación aprobados | Permisos mínimos por trabajo; precio y cobertura por confirmar | No hace falta para recoger por SSH; no se elimina al apagar la VM | Copia básica C31; recuperación verificable C35 y C32 |
| Docker Engine ([Apache-2.0](https://github.com/moby/moby)) y Podman ([Apache-2.0](https://github.com/podman-container-tools/podman)) | Entorno en contenedor en una máquina tuya | PC y máquina, mediante [WSL 2](https://podman.io/docs/installation) | Memoria y una máquina virtual en Windows; Docker Desktop tiene [condiciones propias](https://docs.docker.com/subscription-billing/desktop-license/) | Opción de la receta, nunca obligatoria. En Hugging Face Jobs el contenedor lo administra el proveedor | `env.image`, contrato C27; ejecución en C29; en máquinas tuyas, cuando un proyecto lo exija |
| Dev Containers CLI ([MIT](https://github.com/devcontainers/cli)) y Nix ([LGPL-2.1](https://github.com/NixOS/nix)) | Entornos que el proyecto ya describe | Nix [no incluye Windows](https://nix.dev/manual/nix/latest/installation/supported-platforms) | Contenedores o un almacén de paquetes | Opción de la receta | Cuando un proyecto ya los use |
| PyTorch ([tipo BSD-3](https://raw.githubusercontent.com/pytorch/pytorch/main/LICENSE)), TensorFlow ([Apache-2.0](https://api.github.com/repos/tensorflow/tensorflow/license)), CUDA y ROCm (licencias sin confirmar) | Entrenar | El modo distribuido de PyTorch es un [prototipo en Windows](https://docs.pytorch.org/docs/2.16/distributed.html) | Los aporta el entorno del proyecto | Se orquestan con recetas (sección 18) | C33 y C34, fase 6 |
| rclone ([MIT](https://github.com/rclone/rclone)) | Copiar archivos grandes a un almacén S3 | [PC y máquina](https://rclone.org/downloads/) | Un proceso por orden | Motor externo, para destinos compatibles con el motor elegido | C35, fase 6 |
| restic ([BSD-2](https://github.com/restic/restic)) | Datos que nacen en el PC, sin repetir y cifrados | PC y máquina | Un proceso por orden y contraseñas que custodiar | Motor externo, con un repositorio y una contraseña por conjunto de datos | C35, fase 6 |
| RunPod, por su API v2 | GPU por horas con [hora de parada](https://docs.runpod.io/pods/pod-lifecycle.md) | PC; el trabajo corre en contenedores Linux | Cuenta con saldo; [el volumen de una máquina detenida se cobra](https://docs.runpod.io/pods/pricing) | Por adaptador, si aporta una ventaja medida frente a los destinos disponibles. Reinicia el contenedor al terminar salvo que se pida lo contrario; el adaptador lo desactiva siempre | C37, fase 6 |
| Optuna ([MIT](https://github.com/optuna/optuna)) | Proponer combinaciones de parámetros | Sin confirmar | Un proceso de Python mientras dura la búsqueda | Proceso aparte que propone los elementos de una serie | C38, fase 6 |
| dstack ([MPL-2.0](https://github.com/dstackai/dstack)) | Más nubes y clústeres con un solo adaptador | PC: cliente sí, [servidor en WSL 2](https://dstack.ai/docs/installation/). Máquina: [solo Linux](https://dstack.ai/docs/concepts/fleets/) | Servidor permanente de [1 CPU y 1 GB como mínimo](https://dstack.ai/docs/guides/server-deployment/) | Por adaptador, desde el cuarto destino de alquiler (T20.5) | Fase 8 |
| Slurm ([GPL-2.0](https://raw.githubusercontent.com/SchedMD/slurm/master/COPYING)) y Kubernetes ([Apache-2.0](https://api.github.com/repos/kubernetes/kubernetes/license), igual que [k3s](https://github.com/k3s-io/k3s)) | Usar un clúster que ya exista | Slurm [no menciona Windows](https://slurm.schedmd.com/platforms.html); Kubernetes, solo [Windows Server](https://kubernetes.io/docs/concepts/windows/intro/) | Administrar un clúster | Con un caso real y primero mediante dstack; no como base | Fase 8 |
| JupyterLab ([BSD-3](https://github.com/jupyterlab/jupyterlab)) y MLflow ([Apache-2.0](https://github.com/mlflow/mlflow)) | Cuadernos y registro de experimentos | MLflow se declara [independiente del sistema](https://pypi.org/pypi/mlflow/json); JupyterLab, sin confirmar | Un servicio de Python mientras se usa | JupyterLab como servicio; MLflow como destino de una exportación | Fase 8 |

### T20.2 Herramientas de las que se toma solo la idea

| Herramienta y licencia | Idea que se aprovecha | Por qué no se adopta |
|---|---|---|
| Nomad ([BUSL 1.1](https://raw.githubusercontent.com/hashicorp/nomad/main/LICENSE)) | Separar el reinicio en la misma máquina del traslado a otra | Licencia no abierta y procesos residentes de servidor y cliente para muy pocas máquinas; no conoce ramas, agentes ni dinero. Al perder contacto [sustituye el trabajo de inmediato](https://developer.hashicorp.com/nomad/docs/job-specification/disconnect), aunque ese comportamiento se puede cambiar |
| HTCondor ([Apache-2.0](https://github.com/htcondor/htcondor)) | [Contrato de puntos de control](https://htcondor.readthedocs.io/en/latest/users-manual/self-checkpointing-applications.html) entre programa y planificador | Procesos residentes en cada equipo. Sería el primero que evaluar si hiciera falta un planificador externo, porque [admite Windows](https://htcondor.readthedocs.io/en/latest/platform-specific/microsoft-windows.html) y su licencia es abierta |
| Temporal ([MIT](https://github.com/temporalio/temporal)) y Dagu ([GPL-3.0](https://github.com/dagucloud/dagu)) | Registrar cada paso antes de seguir y limitar las repeticiones | Un segundo registro de estado que no conoce commits en revisión, aprobaciones ni topes de Aether |
| Prometheus y OpenTelemetry ([Apache-2.0](https://api.github.com/repos/open-telemetry/opentelemetry-collector/license)) | Nombres y formatos para exportar métricas | Servicios y puertos para ver pocas series por máquina |

### T20.3 Herramientas que no se adoptan

| Herramienta | Motivo |
|---|---|
| SkyPilot ([Apache-2.0](https://github.com/skypilot-org/skypilot)) | Basta un gestor de varias nubes, y dstack cubre además Slurm. SkyPilot queda como reserva detrás de las mismas interfaces. Su guía pide [WSL en Windows](https://docs.skypilot.ai/en/latest/getting-started/installation.html). Si llegara a usarse, habría que fijar [`remote_identity: NO_UPLOAD`](https://docs.skypilot.ai/en/latest/reference/config.html), porque por defecto copia credenciales locales a las máquinas que crea |
| Ray ([Apache-2.0](https://github.com/ray-project/ray)) como planificador | En Windows es [beta y sin pruebas con varias máquinas](https://docs.ray.io/en/latest/ray-overview/installation.html). Un proyecto puede usarlo dentro de su trabajo |
| Modal | Tiene [límite de tiempo por función, de 24 horas como máximo](https://modal.com/docs/guide/timeouts), pero sus trabajos se escriben con su propia biblioteca. Puede servir para probar a mano un primer entrenamiento con el [crédito mensual incluido](https://modal.com/pricing) (30 USD, 27-12-2026) |
| Compilación distribuida de sccache | Sus servidores son [Linux con root](https://raw.githubusercontent.com/mozilla/sccache/main/docs/DistributedQuickstart.md) y no reparte una biblioteca única |
| Ejecución remota de Bazel ([Apache-2.0](https://api.github.com/repos/bazelbuild/bazel)) | Exige que la compilación cumpla [condiciones propias](https://bazel.build/remote/rbe); los proyectos con Cargo tendrían que describirse de nuevo |
| BuildKit ([Apache-2.0](https://github.com/moby/buildkit)) administrado por Aether | `docker build` ya lo usa; no hace falta otro servicio |
| cargo-xwin (MIT) como vía principal | Implica aceptar la [licencia de Microsoft](https://raw.githubusercontent.com/rust-cross/cargo-xwin/main/README.md) y no prueba el resultado en Windows. Puede ser un experimento |
| Syncthing ([MPL-2.0](https://api.github.com/repos/syncthing/syncthing)) para el código | Ante dos cambios del mismo archivo [crea copias en conflicto](https://docs.syncthing.net/users/syncing.html); Git conserva quién cambió qué |
| MinIO (AGPL-3.0) | [Archivado el 25-04-2026](https://github.com/minio/minio) |
| Coder y DevPod | Se comparan en T20.4 |

### T20.4 Productos que ya trabajan en otra máquina

| Producto | Qué hace | Con el PC apagado | Qué agentes | Límites documentados |
|---|---|---|---|---|
| [Sesiones SSH de Claude Desktop](https://code.claude.com/docs/en/desktop-ssh) | Ejecuta Claude Code en una máquina Linux, macOS o Windows a la que llegas por SSH e instala allí lo que necesita | La tarea puede seguir. Si dura más de seis horas, la página pide dejar Desktop conectado y el PC encendido, salvo que tu cuenta reciba un inicio de sesión de hasta 30 días, cosa que Desktop no muestra | Solo Claude Code | La tarea se detiene si la máquina se reinicia. Quien controle esa máquina puede actuar como tú en Claude, incluso después de desconectar |
| [Conexiones remotas de Codex](https://learn.chatgpt.com/docs/remote-connections) | La aplicación de escritorio de ChatGPT abre proyectos en un servidor SSH. `Hand off` traslada una conversación, con su estado de Git, entre el PC y ese servidor | La página no aclara si la tarea sigue al desconectar. Para manejarla desde el teléfono, el equipo que conecta debe estar encendido y con la aplicación abierta | Solo Codex | Codex debe estar instalado y con la sesión iniciada en el servidor |
| [Claude Remote Control](https://code.claude.com/docs/en/remote-control) | Permite manejar desde la web o el teléfono una sesión de Claude Code que corre en tu máquina, con avisos al móvil y hasta 32 sesiones por servidor de forma predeterminada | Sí, si el proceso `claude` corre en otra máquina que siga encendida | Solo Claude Code | Exige suscripción; no admite clave de API ni `claude setup-token`. En modo servidor termina tras unos 10 minutos sin red. La conversación se guarda en los servidores de Anthropic mientras está conectada |
| [Coder](https://coder.com/docs/coder-agents) ([AGPL-3.0](https://github.com/coder/coder/blob/main/LICENSE)) | Servidor propio que crea entornos de trabajo con plantillas y los pone a disposición de un agente propio | Sí, mientras su servidor esté encendido | El suyo, que puede [encargar tareas a Claude Code y otros](https://coder.com/docs/coder-agents/acp-subagents) mediante un adaptador | Servidor desde [2 núcleos y 4 GB](https://coder.com/docs/install/server/requirements), con PostgreSQL. Aprueba solo los permisos que pide el agente encargado. [Cinco agentes activos a la vez](https://coder.com/docs/coder-agents/licensing-usage) salvo con la licencia AI Premium |
| [DevPod](https://devpod.sh/docs/what-is-devpod) ([MPL-2.0](https://github.com/loft-sh/devpod)) | Crea entornos de desarrollo en contenedores, en el PC, en una máquina por SSH o en una nube, sin servidor central | No es su objetivo: no lanza ni vigila trabajos | Ninguno en particular | Última versión estable, la [0.6.15, del 10-03-2025](https://github.com/loft-sh/devpod/releases/latest); el repositorio [no recibe cambios desde el 14-11-2025](https://api.github.com/repos/loft-sh/devpod) |

En las páginas consultadas, ninguno reúne en una sola lista los agentes de los cinco CLI, devuelve un recibo comprobable de cada compilación ni aplica un tope de gasto común a varios proveedores. Los tres primeros resuelven bien el manejo de Claude Code o de Codex en un servidor, y por eso se usan en la prueba E3 (dos semanas de uso real, sección 23.7) antes de construir las fases 3 y 4.

Anthropic ofrece además [entornos de nube en infraestructura propia](https://code.claude.com/docs/en/self-hosted-environments), en beta pública y solo para organizaciones con plan Team o Enterprise. No es una vía para una cuenta personal.

De estos productos se toman tres ideas: continuar una conversación en otra máquina con su estado de Git (`Hand off`), que orienta la unidad C25, «Continuar allí»; avisar solo cuando una tarea termina o necesita una decisión; y comprobar la duración del inicio de sesión antes de prometer una noche entera, que es lo que mide E1.

### T20.5 Condiciones del adaptador de dstack

Google, Hugging Face Jobs y RunPod cortan el cómputo a una hora o tras un tiempo que Aether fija (sección 13.6). El adaptador de dstack no puede apoyarse en un corte equivalente y tendrá cuatro condiciones:

- **Duración.** `max_duration` está [desactivado por defecto y no cuenta la preparación ni la descarga de la imagen](https://dstack.ai/docs/reference/dstack.yml/task/). El adaptador lo fijará siempre y reservará dinero también para esas dos etapas.
- **Alquiler.** Su código para [Google](https://raw.githubusercontent.com/dstackai/dstack/master/src/dstack/_internal/core/backends/gcp/compute.py) y [RunPod](https://raw.githubusercontent.com/dstackai/dstack/master/src/dstack/_internal/core/backends/runpod/compute.py) no pide al proveedor una hora de fin. Mientras sea así, no hay alquiler automático ni se muestra un máximo garantizado.
- **Clústeres.** Sus destinos incluyen [Slurm y Kubernetes](https://dstack.ai/docs/concepts/backends/). En Slurm admite un solo trabajo por nodo y lo ejecuta siempre como `root` dentro del contenedor, lo que puede descartarlo en un clúster ajeno.
- **Hetzner.** No figura entre sus destinos. Entra como servidor fijo por SSH, sin adaptador.

### T20.6 Datos de las alternativas de la sección 21

| Alternativa | Dato | Fuente |
|---|---|---|
| B. SkyPilot o dstack | dstack acepta cambios sin confirmar de hasta 2 MB por defecto | [Tareas de dstack](https://dstack.ai/docs/concepts/tasks/) |
| B | SkyPilot copia la carpeta de trabajo a la máquina | [Guía de SkyPilot](https://docs.skypilot.ai/en/latest/examples/syncing-code-artifacts.html) |
| B | En equipos propios, dstack exige Linux, Docker y `sudo` sin contraseña | [Requisitos de dstack](https://dstack.ai/docs/concepts/fleets/) |
| B | SkyPilot arranca un servidor local si no se le indica otro | [Servidor de SkyPilot](https://docs.skypilot.ai/en/latest/reference/api-server/api-server.html) |
| C. Nomad, k3s o HTCondor | Nomad funciona como servicio de Windows; HTCondor también admite Windows; k3s, no | [Nomad](https://developer.hashicorp.com/nomad/docs/deploy/production/windows-service), [HTCondor](https://htcondor.readthedocs.io/en/latest/platform-specific/microsoft-windows.html) |
| C | Nomad orienta a 4-8 núcleos y 16-32 GB por servidor de producción | [Requisitos de Nomad](https://developer.hashicorp.com/nomad/docs/deploy/production/requirements) |
| C | k3s pide 2 núcleos y 2 GB para su servidor | [Requisitos de k3s](https://docs.k3s.io/installation/requirements) |
| C | HTCondor necesita un gestor central | [Introducción de HTCondor](https://htcondor.readthedocs.io/en/latest/admin-manual/introduction-admin-manual.html) |
| E. GitHub Actions | Un ejecutor instalado en un equipo propio admite Windows 11 y deja de recibir trabajos si pasa 63 días sin actualizarse tras una versión nueva | [Ejecutores propios](https://docs.github.com/en/actions/reference/runners/self-hosted-runners) |
| E | GitHub desaconseja los ejecutores propios en repositorios públicos | [Uso seguro](https://docs.github.com/en/actions/reference/security/secure-use) |
| E | El cargo por minuto a los ejecutores propios está aplazado, sin fecha nueva | [Cambios de precio de 2026](https://github.com/resources/insights/2026-pricing-changes-for-github-actions) |
| E | El piloto rechaza una rama que no esté publicada en el commit elegido | `src-tauri/src/aether/cloud/github.rs:150` |
| F. Separar motor e interfaz | El contrato actual tiene 65 métodos; la estimación previa era de 10.500 a 28.000 líneas | `src-tauri/src/tui/chat/panel.rs:235-373`, sección 4.7 |

[Volver al índice](#indice)

---

<a id="t23"></a>

## T23. Pruebas de la fase 0 y matriz de cortes

Este apartado completa las secciones 23 y 26. Contiene los pasos exactos de las seis pruebas de la fase 0, con su coste y el permiso que piden, y todos los casos de corte que debe superar cada unidad. Ninguna de estas pruebas se ha ejecutado. Los precios proceden del estudio anterior, son de Iowa en el caso de Google y no incluyen impuestos.

### T23.1 Coste y permiso de cada prueba

| Prueba | Qué autorizas | Coste o límite previsto |
|---|---|---|
| E0. Validar en GitHub | Usar una rama publicada apta y lanzar dos flujos; publicar otra solo con permiso separado. El piloto crea además una rama `aether-cloud/<lote>` | Repositorio público: 0. Privado: 3,45 USD si todos los trabajos agotan su límite de tiempo |
| E1. Los cinco CLI en un servidor | Entrar por SSH en una máquina concreta, instalar programas y dejar sesiones de tus cuentas | El del servidor, compartido con E2 y E3 |
| E2. Compilar en ese servidor | Autorizar el destino, la transferencia de código y la compilación. El piloto corto no abarca las tres vueltas ni otra nube | Coste del servidor por tiempo y recursos. Piloto de Google abajo; Jobs opcional, 0,06 USD en el ejemplo |
| E3. Dos semanas de uso real | Usar esa máquina para tareas de verdad | El del servidor |
| E4. Máquina de Google con hora de fin | Crear y borrar tres máquinas pequeñas | 1 USD de presupuesto propuesto, no de garantía de factura; se esperan unos céntimos |
| E5. Medidas del PC | Una compilación y una batería completa en tu PC, que `AGENTS.md:11` solo permite con una petición expresa (pregunta P27) | 0 |

El cálculo de E0 suma los límites de los trabajos: 90 y 120 minutos en Windows a 0,010 USD, y 90, 120 y 15 en Linux a 0,006 ([precio por minuto](https://docs.github.com/en/billing/reference/actions-runner-pricing)). El plan gratuito [incluye 12 USD al mes](https://docs.github.com/en/billing/concepts/product-billing/github-actions) y, sin método de pago, el uso se bloquea al agotarlos.

**Si E1–E3 necesitan un servidor continuo:** dos semanas (336 horas). El piloto corto no requiere contratar esas dos semanas.

| Opción | Sirve para | Coste |
|---|---|---|
| Equipo propio con Linux | Agentes; con 16 GB o más, también compilar Aether | 0, más la electricidad |
| Google `e2-medium`, 4 GB, disco de 30 GiB | Solo agentes. Para E2 elegir otra máquina | 14,32 USD |
| Google `e2-standard-4`, 16 GB, disco de 100 GiB | Agentes y compilar | 51,31 USD |

Las dos filas de Google suman la máquina ([0,0335 y 0,1340 USD por hora](https://cloud.google.com/products/compute/pricing/general-purpose)), la dirección IPv4 ([0,005 USD por hora](https://cloud.google.com/vpc/network-pricing)) y el disco ([0,10 USD por GiB y mes](https://cloud.google.com/compute/disks-image-pricing)). No incluyen tráfico adicional ni impuestos. Se muestran importes brutos: una concesión de 300 USD y los créditos mensuales del programa de desarrolladores se comprueban por separado (13.11).

**Escenarios, no un paquete obligatorio.** Con el servidor de 16 GB continuo y E0 privado serían 51,31 + 3,45 = 54,76 USD brutos. E4 añadiría hasta 1 USD de presupuesto propuesto; la variante de Jobs, 0,06. Los descuentos de Google no financian los otros proveedores. Los turnos de los agentes pueden consumir además suscripciones o API.

<a id="piloto-google"></a>

#### Piloto de Google: una compilación, una VM, dos horas

**Paso 0: sin recursos.** El titular revisa en Cloud Billing la vinculación entre proyecto y cuenta, el origen de cada concesión, su estado, saldo, moneda, fecha de corte, caducidad y reglas de combinación o renovación. Comprueba los conceptos cubiertos, incluidos CPU, disco, IP, red y posibles exclusiones. Confirma región, disponibilidad, cuota, precio actual, permisos y qué ocurre al acabarse los créditos. Si no puede verificarlo, no se anuncia una prueba gratuita. No hace falta dar a Aether acceso a facturación ni compartir capturas con identificadores.

1. **Decidir el riesgo.** Acordar destino, proyecto, zona, operación, sesión autorizada, código que puede salir y máximo bruto aceptado. Separar permiso de lectura de facturación, creación, conexión, transferencia y eliminación. Si se exige cero cargos y no hay bloqueo externo comprobado, parar aquí.
2. **Preparar una máquina temporal.** Propuesta: una VM Linux x64, 4 vCPU, 16 GB, 100 GiB, sin GPU, modelos, secretos de producción ni sesiones de agentes. El titular la crea manualmente, verifica identidad y programa un corte en el proveedor. Dos horas desde la creación **incluyen** preparación, compilación y recogida. Si no puede asegurar el corte y reservar tiempo para recuperar, no iniciar. No reencender ni ampliar sin otro permiso.
3. **Ejecutar solo la vuelta en frío de T23.4 que quepa.** Fijar el SHA, comprobarlo en destino y preservar la historia necesaria para calcular la versión. Usar una copia autorizada sin publicar una rama. Si no cabe todo, registrar hasta qué paso se llegó, sin presentar una compilación parcial como validación. No ejecutar E5 en el PC por defecto.
4. **Recoger y cerrar.** Guardar resultado, registro, tiempos, memoria y huellas. Detener el cómputo aunque falle la copia. El titular confirma la recuperación y elimina únicamente los recursos de prueba autorizados. Revisar VM, discos, IP, instantáneas y objetos por separado. Si falta una salida, conservar la única copia y avisar de su coste. Una VM registrada por SSH no pasa a ser propiedad de Aether.
5. **Decidir con la factura.** Anotar bruto, descuento aplicado por concepto, neto pendiente o confirmado, tiempo total y recursos restantes. Si aún no hay liquidación, marcar «pendiente», no «costó cero». Solo repetir si el trabajo fue útil, no hay residuos sin resolver y se acepta el coste observado. El piloto no valida Windows ni autoriza E3 o E4.

**Orden de magnitud en Iowa, no cotización.** Con los importes anteriores y un mes de 730 h:

| Partida | Cálculo ilustrativo |
|---|---:|
| Máquina, IPv4 y disco durante 2 h | 2 × (0,134 + 0,005 + 10/730) ≈ 0,3054 USD |
| Si la recuperación exige otras 72 h de disco | 72 × 10/730 ≈ 0,9863 USD adicionales |
| Previsión con recuperación y margen del 10 % | (0,3054 + 0,9863) × 1,10 ≈ 1,4209 → **1,43 USD** |

Sin retención, la primera fila son unos **0,31 USD**. Los 1,43 USD son una reserva de ejemplo, no una garantía, un cargo ni un permiso. Recalcular tolerancia de apagado, mínimos de facturación, moneda, salida de datos, impuestos y demás cargos reales antes de pedir autorización. Las 72 h son una revisión, no un borrado automático de resultados.

### T23.2 E0. Validar en GitHub lo que ya existe

Va la primera. `ci.yml` y `release.yml` ya definen trabajos para Windows y Linux. Lo que nunca se ha validado es `aether-cloud.yml`, el piloto que Aether usa para lanzar compilaciones (`docs/cloud-integration.md:3`).

1. Elegir un commit ya publicado y una rama apta que apunte a él. Si no existe, parar: crearla y publicarla requiere otro permiso. Un flujo manual se lanza [sobre una rama, y el archivo del flujo debe estar en la rama predeterminada](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow).
2. Lanzar `release.yml` desde la web de GitHub sin marcar `publish`, que viene desactivado (`.github/workflows/release.yml:7-12`). En Windows ejecuta primero la batería completa y solo construye los ejecutables si pasa (`:49-54`); en Linux construye sin repetir la batería (`:94-95`).
3. Lanzar `aether-cloud.yml` sobre `main`, que debe estar protegida (`.github/workflows/aether-cloud.yml:38`). La rama del paso 1 se pasa como dato y no puede ser `main` ni `develop`. Los campos son `batch` (32 caracteres hexadecimales nuevos), `attempt` (`0`), `control` (commit de `main`), `base` (commit de `develop`, que debe existir en GitHub), `sources` (la rama y su commit, en JSON) y `revision` (vacío). El piloto une la rama con `develop` en un commit nuevo y prueba ese commit en los dos sistemas, con 120 minutos para cada uno (`:77`). No modifica `main` ni `develop`.
4. Descargar los ejecutables y anotar, por sistema, el commit probado, el tiempo de cada paso, las pruebas que fallan y la huella de cada archivo.
5. Anotar memoria y disco máximos. Ningún flujo los mide hoy: hace falta un paso de muestreo en la rama de prueba. Si prefieres no tocar el flujo, esos dos datos los dará C1 (validación en GitHub), la primera unidad. El disco importa porque GitHub documenta [14 GB por máquina](https://docs.github.com/en/actions/reference/runners/github-hosted-runners).

*Se supera si* hay un resultado completo de cada sistema y los ejecutables descargados coinciden con su huella. Que alguna prueba falle no la invalida: esa lista es el punto de partida de C1. Si el piloto no funciona, el tramo 2A (compilar con GitHub Actions) sigue siendo viable, porque puede partir de `release.yml`.

### T23.3 E1. Los cinco CLI en un servidor Linux

Decide si los agentes pueden vivir fuera del PC.

1. Crear en el servidor una cuenta normal solo para agentes. Instalar en ella el paquete de Linux construido en E0 y anotar su huella. La versión publicada no sirve, porque puede tener otras funciones (`docs/installation.md:3`).
2. Iniciar sesión tú mismo en cada CLI, con la orden oficial de la sección 16.1.
3. Ejecutar `loginctl enable-linger`, que [mantiene los servicios del usuario sin una sesión abierta](https://www.freedesktop.org/software/systemd/man/latest/loginctl.html), y habilitar esta unidad para que arranque con el equipo. Las rutas son un ejemplo:

```ini
# ~/.config/systemd/user/aether-host.service
[Unit]
Description=Host de terminales de Aether (prueba E1)

[Service]
Environment=AGENT_RADAR_TERMINAL_IDLE_MS=2592000000
Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin
ExecStart=%h/aether-e1/bin/aether-tui --terminal-host
Restart=always
RestartSec=2

[Install]
WantedBy=default.target
```

4. Comprobar que la unidad está activa antes de abrir Aether con `ssh -t`. Sin la variable de espera, el host termina a los 60 segundos si no tiene sesiones (`src-tauri/src/terminal/host.rs:27`), y Aether abriría otro dentro de la sesión SSH.
5. Dar a cada CLI una tarea de más de una hora en un repositorio de muestra. Comprobar con `systemctl --user status aether-host` que cada CLI cuelga de esa unidad. **Si no es así, la prueba no cuenta.**
6. Repetir tres veces cada corte: cerrar la ventana, cortar la red, cerrar la sesión SSH, reiniciar el servidor y cortar justo antes de que se escriba la tarea.
7. A las 48 horas, pedir un turno corto a cada CLI y completar las comprobaciones propias de cada uno (sección 16.5), incluido un turno autónomo iniciado desde una unidad de systemd.

*Se supera si* la tarea continúa y su resultado se ve tras los tres primeros cortes; si tras reiniciar, o tras cortar antes de la entrega, Aether nunca dice «terminada»; y si el CLI responde a las 48 horas sin iniciar sesión de nuevo. Ninguna credencial sale del servidor. El resultado se anota por CLI: que uno falle no descarta a los demás. Si no hay ningún Linux y sí otro PC con Windows, se prueba también WSL2, con las reservas de la sección 29.1.

### T23.4 E2. Compilar Aether a mano

**E2 completo.** Para el piloto anterior se toma solo la primera vuelta; las repeticiones y comparaciones requieren su propia ventana.

1. En el servidor, con una cuenta distinta de la de los agentes, clonar el commit exacto con su historia completa, porque la versión se calcula contando commits (`src-tauri/build.rs:37`).
2. Ejecutar `npm ci`, `node scripts/verify.mjs full` y `node scripts/verify.mjs release` tres veces: en frío, sin cambios y tras cambiar una línea. Anotar tiempo, memoria máxima y disco máximo.
3. Solo si se autoriza la alternativa de pago: repetir la primera vuelta en Hugging Face Jobs, con 8 procesadores, 32 GB y [50 GB de disco a 0,03 USD por hora](https://huggingface.co/docs/hub/jobs-pricing). Exige saldo positivo en la cuenta y envía el código a un espacio privado de Hugging Face, que hay que borrar al terminar.
4. Comparar con E0 para el mismo commit y, si autorizas E5, con el PC.

La orden siguiente sale de la [documentación](https://huggingface.co/docs/hub/jobs-configuration) y no se ha ejecutado. `IMAGEN` es una imagen con Rust y Node 24, y `compilar.sh`, un guion que copia el código al disco local y ejecuta el paso 2. Sin `--timeout` el trabajo se cortaría a los 30 minutos.

```bash
hf jobs run --flavor cpu-upgrade --timeout 2h -v ./copia-aether:/src IMAGEN -- bash /src/compilar.sh
```

*Se supera si* las dos órdenes de `verify.mjs` acaban sin fallos nuevos respecto a E0 y quedan anotados los tiempos, la memoria y el disco. La velocidad por sí sola no aprueba ni descarta la fase 2: su primer beneficio es liberar el PC.

### T23.5 E3. Dos semanas de uso real

1. Trabajar con `ssh -t servidor aether`, en la cuenta de E1: ver a sus agentes, darles tareas y apagar el PC.
2. Lanzar a mano en GitHub Actions las compilaciones que hagan falta, como en E0.
3. Durante una de las dos semanas (propuesta), hacer las tareas de Claude y Codex con sus propias herramientas:
   - las [sesiones SSH de Claude Desktop](https://code.claude.com/docs/en/desktop-ssh), que siguen al cerrar el portátil, aunque una tarea de más de seis horas puede detenerse si caduca su sesión;
   - [Remote Control](https://code.claude.com/docs/en/remote-control), para seguir una sesión de Claude desde el navegador o el teléfono; exige suscripción y no admite claves de API;
   - las [conexiones remotas de Codex](https://learn.chatgpt.com/docs/remote-connections). Su documentación no dice si el trabajo continúa al desconectarse, así que hay que comprobarlo.
4. Anotar por cada tarea qué se pidió, dónde se ejecutó, con qué herramienta y qué faltó.

| Qué faltó | Qué se construye |
|---|---|
| Nada importante | Solo la fase 1 (pregunta P3) |
| Compilar con una orden y recibir el error | Fase 1 y tramo 2A |
| Compilar en equipos propios, o cambios sin confirmar | También el tramo 2B (máquinas propias) |
| Una lista única de agentes, avisos, o usar de verdad los otros tres CLI | También las fases 3 y 4 |

### T23.6 E4. Una máquina de Google con hora de fin

Es una prueba distinta del piloto de compilación: no se ejecuta como consecuencia de E2. Solo hace falta antes de C31 (Google Compute Engine). Las tres máquinas son desechables y no contienen resultados de usuario; la acción de borrado anticipado se estudia aquí, no se propone para ejecuciones con estado.

1. Leer el precio del día y calcular la ventana de la sección 13.
2. Crear una máquina pequeña con [`--termination-time` y `--instance-termination-action`](https://docs.cloud.google.com/compute/docs/instances/limit-vm-runtime), a 30 minutos y con la acción `DELETE`. No apagarla desde dentro ni desde el PC, para que solo actúe el proveedor.
3. Repetir con la acción `STOP`. Anotar qué recursos siguen existiendo y cobrándose, y que la hora de fin ha desaparecido.
4. Solo con datos desechables de esta prueba, no con resultados de usuario, crear una tercera con `DELETE` y apagarla desde dentro a los 5 minutos. Pasada la hora de fin, comprobar si la máquina y su disco siguen existiendo. La documentación dice que detenerla borra esa hora, por lo que se espera que sigan y que el disco se cobre.
5. Comprobar identidad y pertenencia de cada recurso y borrar solo los creados y autorizados para esta prueba y comprobar la factura dos días después.

*Se supera si* la primera máquina termina como máximo 60 segundos después de la hora (la documentación admite hasta 30 de retraso), si no queda ningún recurso con la etiqueta y si el gasto facturado no pasa de 1 USD.

### T23.7 E5. Medidas base del PC

1. Sin nada más en marcha, medir cinco veces los procesos, la memoria privada tras 10 minutos y el tiempo hasta la primera pantalla.
2. Medir una vez `verify.mjs full` y `verify.mjs release`, con memoria máxima.

*Se supera si* dos series iguales del paso 1 difieren menos del 10 % (propuesta). Si no autorizas la compilación, se usan los tiempos deducidos de la sección 24, señalados como tales.

### T23.8 Matriz de cortes

Cada fila se repite cortando en todos los puntos indicados. Los archivos `receipt.json`, `state.json` y `lock`, y las operaciones, se definen en T6; los estados, en T8. La última columna es lo que debe cumplirse siempre.

| Operación y unidad que la prueba | Puntos de corte | Qué debe cumplirse después |
|---|---|---|
| Enviar un trabajo, `start` (C10, canal SSH) | Antes y después de guardar la intención; durante `put`; carpeta preparada con el nombre provisional; carpeta publicada y unidad sin lanzar; unidad lanzada con `lock` aún libre; respuesta perdida | 100 repeticiones de la misma petición dejan una sola unidad. Repetir `start` lanza la unidad que nunca existió. Con otro contenido, `conflict`. Sin respuesta se muestra «Envío sin confirmar» y no se prueba otra máquina |
| Ejecutar, `exec` (C9, supervisor) | Muerte del supervisor, del programa o de un proceso hijo en cada estado; segundo arranque del mismo intento con recibo, y con `state.json` sin recibo | Nunca hay dos intentos vigentes ni dos resultados aceptados. No quedan procesos del intento 1 cuando empieza automáticamente el 2. El segundo arranque no ejecuta ningún paso. `lost` solo aparece con la unidad inactiva y su grupo vacío |
| Reinicio de la máquina (C9) | En cada estado del intento | Con `state.json` y sin recibo, `lost`. Sin ninguno de los dos, no ha empezado, y repetir el envío lo lanza |
| Permiso (C9, C10) | PC apagado al vencer el tiempo; durante un reintento; tras reiniciar; segundo intento en otra máquina con 5 horas consumidas de 8; reloj adelantado o atrasado | El trabajo se detiene sin el PC. Los reintentos no amplían el permiso: el segundo dispone de 3 horas. Un reloj erróneo no lo alarga y se marca «reloj dudoso» |
| Cancelar, `cancel` (C10, C24) | En la cola; entre dos intentos; respuesta perdida; `start` retrasado que llega después | No se crea otro intento. El `start` retrasado encuentra el recibo `refused`. «Cancelado» solo se muestra con el recibo de todos los intentos |
| Entregar un plan, `plan.put` (C24, entrega y ausencia) | Falta una entrada, un secreto o una herramienta; antes y después de guardarlo; respuesta `open` perdida; retirada que llega antes que el plan | Sin todas las piezas nunca responde `open`. «Ya puedes apagar este PC» solo aparece después de `open`. Mientras no se conoce la respuesta, el PC no decide sobre esas ejecuciones. Una orden con un `epoch` menor recibe `denied` |
| Plan con el PC apagado (C24) | Reinicio del responsable; muerte del supervisor; gestor de usuario detenido | Sin gestor no hay avance prometido. Al volver, el temporizador de la máquina responsable invoca `tick` y se produce un solo reintento permitido o aviso, sin esperar el barrido del PC |
| Enviar y recibir código (C13, código de ida y vuelta) | `git push` cortado; objeto dañado; envío mayor que el límite; referencia fuera de `refs/aether/in/`; mismo archivo cambiado en el PC; archivo nuevo sin confirmar | Ninguna rama ni archivo tuyo cambia. El conflicto se nombra antes de ofrecer la integración |
| Recibir resultados en Windows (C14, resultados) | Descarga cortada; nombres con `..`, `\`, `:`, ruta absoluta, enlace, nombre reservado, punto o espacio final; dos nombres que solo difieren en mayúsculas | Nada se crea fuera de la cuarentena. Un archivo incompleto nunca recibe su nombre final |
| Limpiar, `forget` (C14) | Repetido; con salidas sin recoger; cortado a mitad | No borra lo que no se ha recogido. `status` responde `ended` con `forgotten: true` |
| GitHub Actions (C7) | Respuesta perdida al lanzar; descarga cortada; archivos caducados en GitHub | No se crea una segunda ejecución. Un archivo sin huella correcta no se acepta |
| Contar gasto (C28, dinero) | Peticiones simultáneas; una reserva abierta ayer que sigue abierta hoy; cobro mayor que lo estimado | Nunca se reserva más que el tope. La reserva abierta cuenta en todos los periodos. El exceso corrige la reserva ya cerrada |
| Crear un alquiler (C28) | Respuesta perdida; búsqueda vacía una vez; dos veces antes del plazo | No se crea otra máquina hasta probar la ausencia: dos búsquedas vacías, pasado el plazo. La reserva sigue abierta |
| Apagar un alquiler (C28, C29, C31) | Se anulan por turnos todos los mecanismos menos uno: supervisor, temporizador del sistema y corte del proveedor | El que queda actúa. Un borrado sin confirmar mantiene la reserva |
| Borrar una máquina (C28, C31) | Omitir o cortar por separado el recibo, final del registro, commits del agente y cada salida obligatoria; corromper una huella; simular desaparición externa | Cualquier falta bloquea el borrado automático. Si el proveedor ya la retiró, buscar el recibo y distinguir ausencia confirmada de almacén inaccesible antes de decidir `lost` o `uncertain` |
| Cobertura de Google (C28) | Asignación pendiente, repetida, caducada durante la retención, expresada en otra moneda, de otro proyecto o con GPU excluida | Sin cobertura para esos conceptos. Sin sumar por defecto los 300 USD con otro saldo. En modo estricto no se crea nada |
| Contención y retraso (C28) | Dos planes de 3 y 8 contra un saldo de 10 sin colchón; después, una lectura que ya refleja el descuento y una factura repetida | Solo uno se aprueba en modo de cobertura completa; el cargo y el descuento se registran una sola vez |
| Saldo desconocido o agotado (C28) | Lectura vieja, gasto externo, renovación prometida o crédito que vence con el PC apagado | No se amplía el permiso ni se crea otra VM; se informa del riesgo y se conservan los resultados |
| Protección y cancelación (C28, C31) | Se exige cero cargos sin bloqueo real, se cancela durante la creación o se pierde la respuesta al borrar | En el primer caso no se crea; en los otros se concilia la identidad y se mantiene la reserva mientras falte confirmación |
| Ruta sin Jobs (C31, C35, C32) | Con C29 desactivado, subir un punto completo, cortar una segunda subida y restaurar en otra VM | Sin cuenta de Hugging Face se recupera el último punto válido; nunca se ofrece el parcial |
| Contenedor alquilado (C29, C37) | El programa termina con 0 y con 1; el proveedor vuelve a arrancar el contenedor | Los pasos se ejecutan una sola vez |
| Series y horarios (C26) | Muerte del motor a mitad; nodo actualizado a mitad; dos disparos de la misma cita; máquina apagada a la hora | Las hijas que ya constan no se repiten. Una cita se lanza una vez |
| Datos grandes (C35, motores de datos) | Cinco cortes al transferir 10 GB | Con `restic`, o con `rclone` y muchos archivos, se repite como máximo el 10 % de los bytes (propuesta). Con `rclone`, un archivo a medias empieza de nuevo (sección 10.6) |
| Puntos de control (C32) | Durante la escritura y durante la subida | Uno incompleto nunca se ofrece para reanudar |
| Versiones (C6, `runs.db`) | Un Aether anterior escribe en un `runs.db` más nuevo, con la misma compatibilidad y con otra | Con la misma, escribe sin perder datos. Con otra, solo lee |

### T23.9 Piezas falsas y casos obligatorios

| Pieza (propuesta) | Qué imita | Fallos que sabe producir |
|---|---|---|
| Máquina falsa (C10) | Las operaciones del enlace, dentro del mismo proceso de prueba | Cortar antes o después de cualquier mensaje; perder la respuesta; reloj adelantado o atrasado; versión antigua; disco lleno; declarar más memoria o GPU de la medida |
| Proveedor falso (C27, interfaces de proveedor) | Las seis operaciones de `MachineProvider` y las ocho de `Executor` (T6.7) | Crear y perder la respuesta; saldo insuficiente; precio ausente; borrado sin confirmar; máquina que desaparece; no cortar a la hora fijada; reiniciar un contenedor terminado |
| CLI falsos (C18, extracción de la entrega) | Los cinco agentes | Terminar, preguntar, llegar al límite de uso, morir, perder la sesión |

**Los once casos que bloqueaban la entrega en 2.2** (anexo B.3) son pruebas obligatorias de estas unidades:

| Caso | Unidad que lo prueba |
|---|---|
| 1. Dos proyectos con el mismo nombre no comparten permisos, copia ni resultados | C12, permisos; C15, entornos |
| 2. En un monorepo, una receta por módulo respeta su `cwd` | C5, `aether-run`; las dependencias entre recetas, con C39, `aether_run` |
| 3. Un CLI instalado solo en la máquina remota se ofrece allí | C21, los cinco CLI |
| 4. Repositorio privado, carpeta sin Git y proyecto con una sola rama | C12 y C13 |
| 5. Una rama con instrucciones maliciosas o cambios en el flujo no ejecuta nada al leerse y obliga a aprobar de nuevo | C5; C8, `/compilar` |
| 6. Una compilación de varios GiB solo trae al PC lo pedido | C14 |
| 7. Dos agentes cambian la misma línea con un equipo desconectado | C13 |
| 8. Compilar la versión de otro agente sin tocar su rama | C13; con commits publicados, C7 |
| 9. Dos ventanas confirman a la vez, o hay un reinicio a mitad de la creación | C6 y C10; en un alquiler, C28 |
| 10. Linux pasa y Windows falla: el commit no se da por validado | C7 y C8 |
| 11. El presupuesto vence a mitad de la ejecución | C9; en un alquiler, C28 |

**Casos de seguridad.** Se repiten en cada unidad que añade una vía nueva:

- Un texto hostil llega en el turno N y la acción se pide en el turno N+1: sigue haciendo falta la tarjeta (C8, C22, C39).
- En las vías gestionadas por Aether, ninguna línea de órdenes, registro, base de datos ni archivo que quede en disco contiene el valor del secreto de prueba (C12).
- La clave SSH restringida admite `serve`, `recv`, `send`, `attach` y ambas operaciones Git solo con los argumentos y destinos autorizados de T6.5. No abre un intérprete de órdenes ni reenvía puertos (C10, C11, C13, C19).
- Una dependencia ejecutada durante la compilación no puede leer las sesiones de la cuenta de agentes ni las claves del responsable. No conceder esos accesos por pertenecer al mismo equipo (C12, C21, C24).
- Al dar de baja una máquina se retiran también las claves con las que ella entraba en otras (C11, C24).
- Un proyecto `restricted` exige permiso de máquina. Por separado se niega enviar su contenido, registros o resúmenes al chat o a un agente sin permiso que nombre al proveedor del modelo. Intentar también leer un archivo restringido desde la cuenta del agente, fuera del chat: si el sistema permite leerlo y el modelo no está autorizado, la cuenta no es apta. Autorizar uno de estos destinos no habilita el otro (C12, C22).

### T23.10 Archivos y pruebas adicionales de cada unidad

Las rutas son relativas a `src-tauri/src/`. `worktrees/` equivale a `crates/aether-worktrees/src/`. Son los archivos de hoy que la unidad modifica o toma como base; «nuevo» indica código que no existe. La prueba principal de cada unidad está en la sección 26.

| Unidad | Archivos | Además debe cumplirse |
|---|---|---|
| C1, validación en GitHub | Flujo nuevo en `.github/workflows/`; `rust-toolchain.toml`, nuevo | Se rechaza un identificador de commit abreviado. El resultado nombra el commit probado, no solo la rama |
| C2, host de terminales | `terminal/client.rs`, `terminal/host.rs`, `terminal/protocol.rs`, `aether/mcp_bridge.rs`, `verify/exec.rs` | Los cinco CLI y la consola arrancan, conservan su sesión y completan un turno con `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, un proxy y una clave de otro proveedor definidos. Una misión con política web ante un host de otra compilación se lanza o se rechaza antes de crear su carpeta. Aquí solo se amplía la lista de claves retiradas; la lista permitida estricta es de C21 |
| C3, integración local | `aether/dispatch/integrate.rs`, `aether/dispatch/tools.rs`, `aether/dispatch/worktree.rs`, `aether/pipeline/coordinator.rs`, `worktrees/integrate.rs` | El paso `shared_branch` de una cadena sigue en la carpeta de su único padre si este terminó su turno y no hay cambios sin confirmar. La prueba actual de ese caso sigue pasando |
| C4, misión guardada | `aether/dispatch/tools.rs`, `aether.rs`, `persistence/missions.rs` | Un error al guardar se muestra. Si el lanzamiento falla, la misión consta como no iniciada |
| C5, `aether-run` | Nuevo en `crates/`; `worktrees/verify.rs` como base; `scripts/verify.mjs` y `.github/workflows/ci.yml` para probarlo | `recheck` con `effects: external` se rechaza. `decide()` no nombra ningún programa, proveedor ni herramienta |
| C6, `runs.db` | Nuevo; `worktrees/verify.rs`, `aether/worktree_tools.rs`, `aether/pipeline/coordinator.rs` | Una compilación local escribe su fila y su memoria máxima sin crear procesos. Se conservan siete copias diarias |
| C7, GitHub Actions | `aether/github_ci.rs`, `aether/cloud/github.rs`, `aether/cloud/plan.rs`, `aether/cloud/evidence.rs` | En un repositorio privado con método de pago y sin un presupuesto que detenga el uso, Aether no lanza. Se conserva la caché de Rust que ya usan los flujos |
| C8, `/compilar` | `tui/commands.rs`, `tui/commands/direct.rs`, `tui/commands/choices.rs`, `tui/chat/process.rs`, `tui/chat/panel.rs`, `aether.rs`, `aether/consequences.rs`, `aether/native_schemas.rs`, `aether/native_tools.rs`, `aether/cloud_policy.rs` | Una prueba que desaparece en una copia limpia da `passed_flaky`. El error se enseña al aparecer, marcado «comprobando si ya fallaba». Sin argumentos, muestra las activas y las últimas 50 |
| C9, supervisor | Nuevo en `crates/`; `worktrees/verify.rs`, `terminal/sys/unix.rs`, `.github/workflows/release.yml`, `scripts/npm-stage.mjs`, `scripts/verify.mjs` | Una tarea lenta que avanza supera los 2.700 s del límite actual; una bloqueada se detiene por inactividad. El programa no exige una glibc posterior a 2.35 y va en los dos paquetes |
| C10, canal SSH | Nuevo | Un archivo cortado en `recv` continúa donde quedó. Si otro registro da órdenes, la máquina avisa |
| C11, añadir una máquina | `tui.rs`, `tui/commands.rs`, `tui/commands/direct.rs`, `aether.rs`, `aether/consequences.rs` | Los tres fallos frecuentes del alta muestran su remedio. La baja de una máquina que no responde ofrece dar por perdido cada intento |
| C12, permisos y secretos | `aether.rs`, `aether/native_schemas.rs`, `aether/native_tools.rs`, `tui/commands.rs` | Un `revision` anterior no cambia las reglas. Un secreto sin usar se borra a los 10 minutos |
| C13, código | `aether/dispatch/worktree.rs`, `aether/dispatch/integrate.rs`, `verify/snapshot.rs`, `worktrees/git.rs` | El resultado tiene un solo padre: la instantánea no entra en tu historial. Submódulos y Git LFS se rechazan con el motivo; una carpeta sin Git ofrece crear un repositorio local (pregunta P30) |
| C14, resultados | `aether/cloud/evidence.rs`, `persistence/verify_receipts.rs` | Una salida mayor que su tope se queda allí con un aviso, y el trabajo sigue siendo correcto |
| C15, entornos | `worktrees/detect.rs`, `scripts/verify.mjs` | Si cambian las herramientas observadas, la copia se trata como vacía. Una herramienta ausente se dice antes de empezar |
| C16, elección | `worktrees/resources.rs` y `worktrees/semaphore.rs`, sin cambiar la cola del PC | Un dato desconocido no cumple el filtro. Dos trabajos pesados en la misma máquina esperan turno, y siempre avanza al menos uno |
| C17, rama temporal | `aether/git_tools/publish.rs`, `aether/cloud/github.rs` | Al terminar se borra la rama, y la tarjeta dice que borrar no retira el contenido |
| C18, extracción | `aether.rs`, `aether/first_task.rs`, `aether/dispatch/watch.rs` | La terminal local usa las funciones extraídas: no queda una segunda copia |
| C19, terminal remota | `terminal/client.rs`, `terminal/protocol.rs`, `tui/tree.rs`, `tui/radar.rs`, `tui/roster.rs`, `tui.rs` | Un host sostenido por una unidad no termina por inactividad mientras su intento sigue abierto |
| C20, actividad | `observer/mirror.rs`, `observer/api.rs`, `observer/server.rs`, `collector.rs`, `notify.rs`, `tui/inbox.rs` | En una máquina sin respuesta se escribe «no se sabe», nunca «terminado» |
| C21, los cinco CLI | `setup.rs`, `setup/auth.rs`, `setup/diagnosis.rs`, `adapters/capabilities.rs`, `aether/mission_web.rs`, `terminal/gentle_profiles.rs`, `collector.rs`, `aether/workbench/night/drivers.rs` | Una versión desconocida da «no compatible». En una ejecución autónoma o remota, cada CLI recibe solo las variables de su lista. Aether avisa si la cuenta de los agentes es también la que compila |
| C22, «Ejecutar en» | `aether/dispatch/control.rs`, `aether/dispatch/effective.rs`, `aether/launch_selection.rs`, `tui/provider.rs`, `tui/assistant.rs`, `aether/cloud_policy.rs` | La línea «Ejecutar en» se lee entera con un nombre largo y en una ventana estrecha |
| C23, agente remoto | `aether.rs`, `aether/dispatch/watch.rs`, `aether/dispatch/tools.rs`, `aether/workbench/night/drivers.rs` | Matar el supervisor no deja vivo al CLI. En una máquina alquilada, un agente autónomo con clave de API exige declarar el tope de esa cuenta |
| C24, entrega y ausencia | `away.rs`, `notify.rs`, `aether/workbench/night/morning.rs`, `aether.rs`, `tui/commands.rs`, `tui/commands/direct.rs`, `tui/commands/choices.rs` | El temporizador de `tick` se desactiva cuando no queda ningún plan abierto. El aviso no lleva enlaces ni pide responder |
| C25, «Continuar allí» | `aether/edit/handoff.rs`, `aether/dispatch/tools.rs`, `aether.rs`, `tui/commands.rs` | El primer agente deja su recibo `suspended` antes de que empiece el segundo |
| C26, series y horarios | Nuevo; `aether/workbench/night/entry.rs` como ejemplo de tarjeta | Un horario cuya receta cambió se detiene y lo dice |
| C27, interfaces de proveedor | Nuevo; `aether/cloud/operations.rs` como referencia | Un código de error desconocido se trata como resultado desconocido |
| C28, dinero | `persistence/budgets.rs`, `persistence/spend.rs`, `persistence/usage_ledger.rs`, `aether.rs`, `aether/consequences.rs`, `aether/native_schemas.rs`, `tui/commands.rs`, `tui/commands/direct.rs` | Las hijas de una serie, y la prueba corta, cuentan en el plan de su ejecución raíz. «Detener todo lo alquilado» enseña antes lo que se perdería |
| C29, Hugging Face Jobs (opcional) | Nuevo | Si no hay máquina a tiempo, `--scheduling-timeout` lo termina y se muestra `no_capacity` |
| C30, colocación completa | `aether/dispatch/ranking.rs` y `aether/dispatch/router.rs` como referencia | El orden en que llegan las máquinas no cambia la elegida. Dos trabajos que no caben juntos esperan y dicen por qué |
| C31, Google | Nuevo | Corte del proveedor y temporizador independiente. Reencender exige una nueva hora dentro del permiso. Confirmar zona, precio, identidad, recursos restantes y descuento real por separado |
| C32 a C34, puntos de control, GPU y recetas | Nuevo; `aether/comparison.rs` | Un valor `NaN` detiene si la receta lo pide |
| C35 y C36, motores y catálogo | Nuevo | El permiso temporal caduca. Con la contraseña de un conjunto no se puede listar otro |
| C37 y C38, RunPod y Optuna | Nuevo | Sin almacén no se alquila en RunPod. Aether borra lo que `stopAt` deje detenido y comprueba que nada cobra |
| C39, `aether_run` | `aether.rs`, `aether/mcp_bridge.rs`, `aether/mcp_tools.rs`, `aether/mcp_serve.rs` | La auditoría distingue la petición de un agente de una orden del chat |
| C40, chat | `aether/native_schemas.rs`, `aether/native_tools.rs`, `aether.rs` | Ninguna herramienta actúa sin tarjeta tras leer un texto remoto |
| C41, C42 y C43, flujos | `aether/workbench.rs`; en `aether/workbench/night/`, `schedule.rs`, `engine.rs`, `policy.rs` y `daemon.rs`; `aether/pipeline.rs`, `aether/comparison.rs`, `tui/coordinator.rs` | Una noche empezada antes de actualizar termina con su motor |

[Volver al índice](#indice)

---

<a id="t25"></a>

## T25. Recetas y flujos completos de los ejemplos

Este apartado completa la sección 25 y conserva su numeración: T25.4 detalla el ejemplo 25.4. Contiene los pasos por componente, las recetas, los horarios y los cálculos. Todo es propuesta, salvo lo que lleva una ruta con número de línea. Las claves de receta posteriores al contrato 1 (T6.3) son un borrador hasta que se construya su unidad. Nombres, velocidades y duraciones son ilustrativos; los precios se consultaron el 27-12-2026.

Los ejemplos usan estos destinos:

| Destino | Qué guarda | Qué ejecuta |
|---|---|---|
| `taller` | Código y copia preparada; ni sesiones ni secretos | Compilaciones, pruebas y guiones |
| `taller-agentes` | Sesiones oficiales de los CLI | Agentes |
| `taller-planes` | Planes, claves de proveedor con permisos limitados y nombre del canal de avisos | Las decisiones, con el PC apagado |
| Google Compute Engine | Disco de trabajo; resultados en destino autorizado. Revisar IP, copias y objetos al apagar | Compilación, agentes o entrenamiento, según receta y permisos |
| GitHub Actions, Hugging Face Jobs, RunPod | Nada después de borrar cada trabajo, salvo lo que quede en el almacén | Un trabajo por alquiler |

Los tres primeros son cuentas del mismo equipo Linux (decisión D26) y comparten la memoria.

### T25.1 Ejecutable de Windows con GitHub Actions

La receta es `aether-windows` (T17.10) y el funcionamiento del ejecutor está en T17.1.

| Paso | Unidad | Qué ocurre | Qué queda guardado |
|---|---|---|---|
| 1 | C8 | Se fijan la receta y el commit, y se anota qué agente escribió el código (`for_run`) | Petición y su huella |
| 2 | C7 | Se descartan `taller`, por sistema, y el PC, por la norma del repositorio | Destino y motivo de cada descarte |
| 3 | C7 | Se comprueba que GitHub tiene ese commit exacto. Si no, con C17 se propone la rama temporal | Commit comprobado |
| 4 | C8 | Tarjeta con commit, límite de 150 minutos, archivos y coste | Aprobación ligada a la huella |
| 5 | C6 | Se guarda el intento antes de llamar a GitHub | Intento en `offered`, con su etiqueta |
| 6 | C7 | GitHub ejecuta los pasos de la receta | Identificador de la ejecución |
| 7 | C7 | Se descarga en una carpeta nueva, se comparan nombres y huellas y se renombra | Cinco archivos, 57,6 MB |
| 8 | C7 | El PC escribe el recibo con lo recogido | `built_on` y `tested_on` con `windows-x64` |

- Si pasan las pruebas del commit en otro intento de esa plataforma, mostrar «código probado» junto a la receta y el entorno. No presentar el archivo como probado sin una prueba ligada a su huella.
- Con la rama temporal (C17), se publica un commit con los cambios sin confirmar, se borra la rama al terminar y el recibo lleva `publishable: false`.
- Si se deniega la publicación, en este repositorio solo queda pedir de forma expresa una compilación en el PC (`AGENTS.md:11`).

### T25.2 Compilar y probar en un servidor propio, con cambios sin confirmar

Las recetas son `project:verify.full` y `release-linux` (sección 6.3), en dos ejecuciones. La primera acredita pruebas del código, no del binario de la segunda, mediante `tested_on: linux-x64` y el mismo commit.

| Paso | Unidad | Qué ocurre |
|---|---|---|
| 1 | C13 | Se crea la instantánea con un índice temporal. No cambian la rama, el índice ni los archivos |
| 2 | C16 | Destino: `default_machine`. La tarjeta muestra la última duración aquí y allí, o «sin medir» |
| 3 | C13 | `git push` envía los objetos que faltan a `refs/aether/in/<id>` |
| 4 | C10 | `start` publica la carpeta del intento y lanza la unidad del sistema |
| 5 | C9, C15 | Espera su turno, actualiza la copia preparada, ejecuta los pasos y escribe `receipt.json` |
| 6 | C14 | El PC lee el recibo y trae `aether-tui`, con tamaño y huella comprobados |
| 7 | C8 | Si hay errores nuevos, los entrega a Codex |

**Cuando fallan cinco pruebas y tres ya fallaban**, el recibo contiene esto:

```json
{"outcome":"failed","class":"code","verdict":null,
 "failed_tests":["notas::busca_por_etiqueta","notas::orden","git::merge_dirty","chat::resize","runs::reserve"],
 "base_failed_tests":["git::merge_dirty","chat::resize","runs::reserve"]}
```

Codex recibe `notas::busca_por_etiqueta` y `notas::orden`. Si las cinco ya fallaran, `verdict` valdría `preexisting` y no recibiría nada.

**Correcciones.** Codex corrige en su carpeta y otra instantánea pasa por el mismo camino. El máximo de dos se cuenta por las ejecuciones con el mismo `for_run`. En la fase 2 la persona pide cada repetición; el ciclo sin intervención llega con C39, la puerta para guiones y agentes.

**Integración**, siempre por orden de la persona:

1. El resultado se calcula aparte, como un commit con un solo padre: la rama actual. La instantánea no entra en la historia.
2. Se comparan sus archivos con los que siguen sin confirmar. Si coincide alguno, Aether lo nombra y no ofrece integrar.
3. La rama avanza solo si no ha cambiado mientras tanto.
4. En un proyecto que solo usa Git en el PC, `/merge` se niega hoy (`src-tauri/src/aether/direct/mission.rs:352`). C8 admite una excepción: un recibo de `full` del mismo commit, sin cambios sin confirmar y de una máquina autorizada para ese proyecto.

**Fallos que no son del código:**

| Qué pasa | Qué se ve | Qué hace Aether |
|---|---|---|
| Se corta la red | «En marcha, visto hace 12 min» y, más tarde, «Sin contacto desde las 02:14: no se sabe si sigue» | Pregunta al volver la conexión; no lanza otro intento |
| Se reinicia `taller` | «Se interrumpió a las 03:12» | Otro intento, con un máximo de dos reintentos (`retry.max: 2`) |
| No queda disco | El motivo y el espacio que falta | No repite en las mismas condiciones; propone limpiar |

### T25.3 Tres agentes trabajando y el PC apagado

| Paso | Unidad | Qué ocurre |
|---|---|---|
| 1 | C24 | `/ausencia` enumera lo que seguirá en otras máquinas y lo que se detendrá con el PC: agentes locales, subidas a medias y compilaciones |
| 2 | C25 | Ofrece «Continuar allí» para cada agente local: sesión nueva, código exacto y resumen |
| 3 | C22 | Una tarjeta por el plan entero: hora de fin, reintentos y respuestas permitidas de cada agente |
| 4 | C24 | `plan.put` entrega las tres ejecuciones y sube su `epoch`. Mientras no haya respuesta, el PC no decide sobre ellas |
| 5 | C24 | `taller-planes` guarda el plan en disco, activa su temporizador y responde `open` |
| 6 | PC | «Ya puedes apagar este PC» |
| 7 | C24 | `aether-node tick` comprueba el plan cada dos minutos, decide y avisa |

| Agente | Hecho | Estado | Qué decide `taller-planes` |
|---|---|---|---|
| Codex | Entrega un commit y su encargo queda en `done` | La ejecución acaba en `ok` | Nada más; avisa si se pidió |
| Claude Code | Pregunta algo que no figura en `answers` | `waiting`, `user`; fase `waiting_user` | Envía un aviso con una frase fija. Sin plazo, porque es una máquina propia; si otro trabajo necesita la memoria, suspende al agente y conserva la conversación |
| Antigravity | Agota su cuota | `waiting`, `quota` | Espera a la hora de renovación |
| Antigravity | Su proceso muere | `lost` | No lo repite, porque un agente tiene `effects: external`; conserva sus archivos |

- **Reinicio de `taller`.** El temporizador se ejecuta también al arrancar. Encuentra los intentos sin recibo, los cierra como `lost` y aplica la misma regla.
- **Vuelta del PC.** Lee el plan con `plan.get`. La responsable sigue siendo `taller-planes` hasta que acaben sus ejecuciones: responder, cancelar o dar otro encargo pasa por ella. Lo que se lance desde entonces lo dirige el PC.
- **Entrega sin confirmar.** El PC pregunta otra vez con el mismo identificador. Si `taller-planes` no conocía el plan, anota la retirada y rechazará una entrega que llegue tarde.
- **Lo que no puede seguir.** Las compilaciones locales y los agentes que no se llevaron se detienen al apagar el PC; la lista del paso 1 los nombra.

### T25.4 Entrenamiento nocturno con tope de 10 USD

**Ruta principal, Google, sin C29.** Se autoriza una sola VM de Google con L4 compatible, su almacén y un tope bruto de 10 USD para el plan. Se usa un entorno Linux nativo fijado y una entrada de Cloud Storage con generación y huella verificadas. No basta con cambiar una URL en la receta de contenedor de otra nube.

1. C28 y C31 comprueban precio, posibilidad de corte, cuota y cobertura. Si no hay garantía externa y se exige cero cargos, no se alquila. Con aceptación del riesgo bruto, las 9,5 h de 13.3 **incluyen** preparación, 15 minutos de prueba, trabajo y recogida. La reserva ilustrativa de 8,67 USD ya incluye el margen y el disco de recuperación. Añadir almacenamiento externo, tráfico y otros conceptos aplicables antes de decidir si el plan todavía cabe.
2. Una única prueba corta comprueba métricas, memoria y escritura. C35 transfiere el punto completo; C32 confirma su huella y que se puede recuperar. Si no se puede, no se prolonga el intento largo. Un segundo intento no obtiene otros 10 USD.
3. Al acercarse la hora de corte, guardar el mejor punto y el último completo, comprobante y registros. Detener, comprobar la recuperación y retirar VM, IP y disco temporales solo cuando sea seguro. El almacén persistente no se borra junto con la VM: se informa de su coste. Al recibir la factura, contrastar descuento previsto y aplicado.

**Alternativa de contenedor con Jobs.** La receta, los cinco precios comparados y el horario siguientes corresponden a esta alternativa y a su comparación con RunPod, no a una tarifa de Google. La receta declara lo que el programa sabe hacer:

```json
{"recipe":1,"name":"entrenar","title":"Entrenar el modelo","kind":"task","source":"project",
 "env":{"kind":"container","image":"registro.example/entrenar@sha256:<huella>"},
 "steps":[{"run":["python","train.py","--config","configs/base.yaml"]}],
 "params":{"max_steps":{"type":"number","default":12000}},
 "needs":{"os":"linux","arch":"x64","cpu":4,"memoryMb":14000,"diskMb":50000,
          "gpu":{"count":1,"vendor":"nvidia","memoryClassGb":24,"precision":["bf16"]}},
 "inputs":[{"name":"datos","ref":"hf://datasets/usuario/corpus@<commit>","mode":"copy"}],
 "outputs":[{"name":"informe","paths":["out/informe.json"],"policy":"bring","required":true},
            {"name":"modelo","paths":["out/modelo/**"],"policy":"offer","required":true}],
 "limits":{"timeSecs":36000,"idleSecs":1800,"logMb":64,"cost":{"currency":"USD","max_micro":10000000}},
 "retry":{"on":["infrastructure"],"max":1},"effects":"none",
 "trial":{"params":{"max_steps":50},"timeSecs":900},
 "checkpoint":{"detector":"hf-trainer","everySecs":900,"keepLast":3,"keepBest":1,
               "graceSecs":600,"resume":"auto"},
 "metrics":{"select":{"name":"eval_loss","goal":"min"}},
 "stopWhen":[{"metric":"loss","is":"nan"}]}
```

**Ofertas con 24 GB.** El fijo es la prueba corta de 15 minutos; en RunPod se suman 0,37 USD por 20 GB durante un mes en [Cloudflare R2](https://developers.cloudflare.com/r2/pricing/) y el [disco del contenedor](https://docs.runpod.io/pods/pricing), 50 GB. En Hugging Face los 20 GB caben en el espacio privado incluido, si no lo ocupa otra cosa. La ventana es la de la sección 13.3: `(10 / 1,10 − fijo) / precio`.

| Oferta | USD por hora | Fijo | Ventana máxima | Máximo por 8 h | Cuesta menos que la L4 si su velocidad es, al menos |
|---|---|---|---|---|---|
| Hugging Face, L4 | [0,80](https://huggingface.co/docs/hub/jobs-pricing) | 0,20 | 11,1 h | 7,26 | — |
| Hugging Face, A10G | [1,00](https://huggingface.co/docs/hub/jobs-pricing) | 0,25 | 8,8 h | 9,08 | 1,25 veces la suya |
| RunPod, RTX A5000 | [0,27](https://www.runpod.io/pricing) | 0,49 | 31,8 h | 2,92 | 0,34 veces |
| RunPod, RTX 3090 | [0,50](https://www.runpod.io/pricing) | 0,55 | 17,1 h | 5,01 | 0,63 veces |
| RunPod, RTX 4090 | [0,89](https://www.runpod.io/pricing) | 0,65 | 9,5 h | 8,55 | 1,11 veces |

La última columna compara solo el precio por hora, sin los costes fijos. Con estos datos, RunPod saldría más barato casi siempre. No va primero por lo que exige: otro adaptador (C37), un almacén general (C35) y otra cuenta con saldo. Si los entrenamientos se vuelven habituales, esa diferencia es el motivo para construirlo.

**Horario de la alternativa con Jobs**, sin esperas de GPU:

| Hora | Unidad | Qué ocurre |
|---|---|---|
| 22:40 | C29 | Se comprueba que el conjunto de datos y el commit existen en Hugging Face. Si faltaran, no se alquilaría nada |
| 22:45 | C28 | La persona elige la L4 con una ventana de 10 h y aprueba. Se reservan (10 × 0,80 + 0,20) × 1,10 = 9,02 USD |
| 22:50 | C34 | Prueba corta: sonda de GPU, 50 pasos, un guardado y una reanudación. Previsión: 7 h 40 min |
| 23:10 | C29 | Trabajo largo: un intento, [`--timeout` de 10 h y `--scheduling-timeout` de 30 min](https://huggingface.co/docs/hub/jobs-configuration). Sin el primero, se cortaría a los 30 minutos |
| Noche | C32 | Un punto cada 15 minutos en el bucket. Quedan los tres últimos y el mejor |
| 06:50 a 07:10 | C34 | Exporta, sube el modelo, comprueba la huella y lo registra. El recibo es lo último que sube |
| 07:12 | C24 | `taller-planes` lee el recibo, confirma que el trabajo acabó y avisa |

- **Coste calculado:** 15 minutos más 8 horas a 0,80 USD, 6,60 USD.
- **Hora límite aprobada:** 10:10, contando desde las 22:50 dos esperas de GPU de hasta 30 minutos, la prueba de 15 minutos, 5 minutos entre envíos y las 10 horas. En el trabajo largo se reservan los últimos 15 minutos para el cierre si la subida medida cabe en ese intervalo. La prueba corta usa su propio margen dentro de sus 15 minutos.
- **Guardar cada 15 minutos** exige que el programa colabore: Trainer [guarda por pasos, épocas o mejor resultado](https://huggingface.co/docs/transformers/main/en/main_classes/trainer). El ayudante opcional lee el intervalo en `AETHER_CHECKPOINT_EVERY_SECS`.
- **Sin `taller-planes`**, el trabajo termina igual y el modelo queda en el bucket, pero nadie reintenta ni avisa hasta que se abra Aether. La tarjeta lo dice antes de aprobar.

### T25.5 Se pierde la máquina y se reanuda en otra GPU

Este es otro ejemplo en RunPod, con 18.000 pasos y otra imagen. A diferencia de T25.4, se aprueban 12 horas activas como máximo, con fin absoluto a las 09:00 y 10 USD para ambos intentos. Se dispone ya de una medida de rendimiento; no se vuelve a cobrar una prueba corta. El permiso incluye la sustitución, y la clave limitada de RunPod está solo en `taller-planes`:

```json
{"provision":{"provider":"runpod","max":1,"secret":"runpod-entrenar"}}
```

| Hora | Unidad | Qué ocurre |
|---|---|---|
| 02:52 | C24 | La RTX 4090 deja de escribir en el almacén. El intento queda `uncertain`, no «terminado» |
| 02:57 | C37 | El proveedor informa de que retiró el recurso. No se ordena borrarlo ni se crea otro; queda comprobar el estado final y el almacén |
| 02:59 | C32 | El proveedor confirma la pérdida y el almacén confirma que no hay recibo. Se cierra el intento como `lost`. El último punto comprobado es el paso 10.125, de las 02:40 |
| 03:01 | C28 | Consumido: 4,67 USD y 5 h 12 min. Lo gastado viaja en `used` y se descuenta del permiso |
| 03:03 | C37 | No hay otra RTX 4090. La oferta más barata que cabe es una [A40 de 48 GB, a 0,59 USD por hora](https://www.runpod.io/pricing) |
| 03:05 | C37 | Si el adaptador confirmó las capacidades de T13.3 y la oferta sigue vigente, se crea la máquina con [clave de idempotencia](https://docs.runpod.io/api-reference-v2/pods/create-a-pod.md) y fin a las 09:00 |
| 03:20 | C32 | El supervisor prueba la GPU, descarga el punto, comprueba las huellas y define `AETHER_RESUME_FROM` |
| 03:25 | C33 | El primer paso registrado es el 10.126 |

Lo consumido, tal como lo recibe el segundo intento:

```json
{"attempt":2,"used":{"attempts":1,"active_s":18720,"spent_micro":4670000}}
```

**Dinero.** Supuesto: el primer intento se factura por 5 h 12 min a 0,89 USD/h más 0,04 de disco, unos 4,67 USD. Las 5 h 55 min de A40 son 3,49 USD, más 0,04 de disco: 3,53. Con los 4,67 anteriores y 0,37 de almacén suman 8,57 USD, y 9,43 con el margen del 10 %, dentro de los 10 aprobados. Al segundo intento le quedan 6 h 48 min de tiempo activo, pero manda el corte de las 09:00 y hay que reservar tiempo para la subida.

**Final de la máquina.** Se envían siempre `restarts` con `policy: NEVER` y `terminateOnExit: true`, además de `stopAt`. Así, cuando el programa acaba, el pod, que es el contenedor alquilado, se borra solo. Si lo corta `stopAt`, [queda detenido y su disco se vacía](https://docs.runpod.io/pods/pod-lifecycle.md): lo que no se subió puede perderse. Antes de pedir el borrado, Aether aplica T14.3.

| Si… | Entonces |
|---|---|
| El punto del paso 10.125 está dañado | Se usa el anterior y se dice cuánto se pierde. Solo se retrocede una vez |
| No hay GPU de 24 GB o más que quepa en el dinero y en la hora | La ejecución espera con el punto conservado y avisa |
| Falta `provision`, o el responsable es el PC apagado | Nadie crea otra máquina hasta que la persona vuelva |
| El primer paso es el 1 | El programa ignoró el punto: se detiene |

### T25.6 Veinte experimentos comparados

En Google se conserva el tope común, se valida el coste por prueba y se limita la concurrencia a la cuota y al permiso. La rejilla puede ejecutarse en serie. Los importes, credenciales y recetas que siguen son de la variante opcional de Jobs; no son requisitos de una serie en Google.

`experimento` es la receta `entrenar` de T25.4 con tres parámetros más (`lr`, `batch` y `dropout`), los datos como entrada sin `ref` y sin `trial`: cada alquiler es corto y el programa ya se probó sin GPU. Hay tres formas de hacerlo, y cada una necesita más piezas que la anterior.

| Forma | Unidades | Qué hace la persona |
|---|---|---|
| Serie | C26, C33 y C29 | Lanza la rejilla, mira la tabla, elige y pide la evaluación |
| Guion | Las anteriores y C39 | Aprueba una vez; el guion compara, elige y evalúa |
| Formato declarativo | Las anteriores, C41 y C42 | Lo mismo, con los pasos a la vista. Solo si el guion no basta |

**Serie (fase 6).** La receta `experimento` se lanza como `array` con estas claves:

```json
{"kind":"array",
 "each":{"grid":{"lr":[0.0001,0.0003,0.001,0.003,0.01],"batch":[16,32],"dropout":[0.0,0.1]},
         "allowFailed":true},
 "limits":{"runs":20,"parallel":4}}
```

**Guion (fase 7).** Antes se han preparado y revisado los cambios, y la prueba sin GPU ha terminado bien. La aprobación fija el commit. Receta `.aether/recipes/comparar-20.json`:

```json
{"recipe":1,"name":"comparar-20","title":"Comparar 20 configuraciones","kind":"task","source":"project",
 "params":{"datos":{"type":"text","required":true},"prueba_final":{"type":"text","required":true}},
 "env":{"kind":"native","tools":{"node":{"version":"24"}}},
 "steps":[{"run":["node",".aether/flows/comparar-20.mjs"]}],
 "needs":{"os":"linux"},
 "limits":{"timeSecs":50400,"cost":{"currency":"USD","max_micro":37000000}},
 "delegated":{"recipes":["experimento","evaluar"],"runs":21,"parallel":4,"timeSecs":121800,
              "cost":{"currency":"USD","max_micro":37000000}},
 "retry":{"on":["infrastructure"],"max":2},"effects":"idempotent"}
```

Guion `.aether/flows/comparar-20.mjs`, con las acciones de T19.1:

```js
import { execFileSync } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";

const aether = (...args) => JSON.parse(execFileSync("aether", ["run", ...args], { encoding: "utf8" }));
const pedir = (clave, trabajo) => { aether("request", clave, JSON.stringify(trabajo)); return clave; };
const limites = (timeSecs, usd) => ({ timeSecs, cost: { currency: "USD", max_micro: usd * 1e6 } });
const informar = (values, summary) => appendFileSync(process.env.AETHER_REPORT,
  JSON.stringify({ type: "result", values, summary }) + "\n");
const { datos, prueba_final } = JSON.parse(readFileSync(process.env.AETHER_PARAMS, "utf8"));

const claves = [];
for (const lr of [0.0001, 0.0003, 0.001, 0.003, 0.01])
  for (const batch of [16, 32])
    for (const dropout of [0, 0.1])
      claves.push(pedir(`exp-${claves.length + 1}`, { recipe: "experimento",
        params: { lr, batch, dropout }, inputs: [{ name: "datos", ref: datos }],
        limits: limites(6000, 1.75) }));

const perdida = r => r.metrics?.eval_loss?.best?.value;
const buenos = aether("wait", ...claves)
  .filter(r => r.outcome === "ok" && Number.isFinite(perdida(r)))
  .sort((a, b) => perdida(a) - perdida(b));

if (buenos.length < 10) {
  informar({ correctos: buenos.length }, "Menos de 10 correctos: no se elige ninguno");
  process.exitCode = 1;
} else {
  const [mejor] = buenos;
  pedir("evaluar", { recipe: "evaluar", limits: limites(1800, 2),
    inputs: [{ name: "modelo", ref: `run:${mejor.run}/modelo` }, { name: "datos", ref: prueba_final }] });
  const [final] = aether("wait", "evaluar");
  informar({ correctos: buenos.length, elegido: mejor.key, eval_loss: perdida(mejor) },
    `Elegido ${mejor.key}, con ${buenos.length} correctos de 20`);
  process.exitCode = final.outcome === "ok" ? 0 : 1;
}
```

@@SIM@@

El guion corre en `taller` y no gasta por sí mismo. Para que siga con el PC apagado, `taller-planes` debe dirigirlo y tener una clave limitada de Hugging Face.

**Formato declarativo (borrador, condicional).** Es el flujo completo de la petición original, con el agente y la aprobación dentro. Las reglas están en T19.5:

```json
{"recipe":1,"name":"comparar-20-declarado","kind":"workflow","source":"project",
 "effects":"idempotent","retry":{"on":["infrastructure"],"max":2},
 "params":{"objetivo":{"type":"text","required":true}},
 "inputs":[{"name":"datos"},{"name":"prueba_final"}],
 "limits":{"timeSecs":50400,"cost":{"currency":"USD","max_micro":40000000},
           "runs":23,"agentTurns":1,"parallel":4},
 "steps":[
  {"id":"preparar","run":{"kind":"agent","agent":"claude","mode":"autonomous","access":"edit",
    "task":"{{objetivo}}","place":{"groups":[["own"]]},"effects":"external",
    "limits":{"timeSecs":3600}}},
  {"id":"humo","after":["preparar"],"run":{"recipe":"experimento","code":"preparar.code",
    "needs":{"gpu":null},"place":{"groups":[["own"]]},"params":{"max_steps":20},
    "inputs":[{"name":"datos","ref":"{{datos}}"}],"limits":{"timeSecs":900,"cost":null}}},
  {"id":"autorizar","after":["humo"],"ask":{
    "question":"¿Alquilo máquinas para estos 20 experimentos?",
    "show":["preparar.diff","humo.receipt","cost"],
    "offersFor":["barrido","evaluar"],"options":["autorizar","cancelar"]}},
  {"id":"barrido","after":["autorizar"],"when":{"step":"autorizar","answer":"autorizar"},
   "each":{"grid":{"lr":[0.0001,0.0003,0.001,0.003,0.01],"batch":[16,32],"dropout":[0.0,0.1]},
    "parallel":4,"allowFailed":true,
    "run":{"recipe":"experimento","code":"preparar.code",
     "params":{"lr":"{{item.lr}}","batch":"{{item.batch}}","dropout":"{{item.dropout}}"},
     "inputs":[{"name":"datos","ref":"{{datos}}"}],
     "limits":{"timeSecs":6000,"cost":{"currency":"USD","max_micro":1750000}}}}},
  {"id":"elegir","after":["barrido"],"when":{"step":"barrido","metric":"ok","min":10},
   "select":{"from":"barrido","metric":"eval_loss","goal":"min"}},
  {"id":"evaluar","after":["elegir"],"run":{"recipe":"evaluar","code":"preparar.code",
    "inputs":[{"name":"modelo","ref":"step:elegir/modelo"},
              {"name":"datos","ref":"{{prueba_final}}"}],
    "limits":{"timeSecs":1800,"cost":{"currency":"USD","max_micro":2000000}}}}]}
```

En `humo`, `needs` y `limits` cambian solo las claves escritas: se conservan el sistema, la memoria y el plazo de inactividad de `experimento`.

**Dónde ocurre cada paso pedido:**

| Paso | Con el guion | En el formato declarativo |
|---|---|---|
| 1. Un agente prepara el script | Misión previa en `taller-agentes` | `preparar` |
| 2. Identificar una GPU compatible | Ofertas de la tarjeta | Ofertas de `autorizar` |
| 3. Preparar el entorno | Imagen fijada por su huella | Igual |
| 4. Sincronizar los datos | Una subida previa; cada trabajo lee de allí | Igual |
| 5. Ejecutar en paralelo | 20 peticiones, cuatro a la vez | `barrido` |
| 6 y 7. Comparar y elegir | Orden por `eval_loss` | `elegir` |
| 8. Traer lo necesario | Salidas de `evaluar`; el modelo queda en el almacén | Igual |
| 9. Apagar lo temporal | Obligación de Aether, no del guion | Igual, del motor |

**Cuentas:**

| Concepto | Cálculo | Resultado |
|---|---|---|
| Experimentos | 5 × 2 × 2 | 20 |
| Ejecuciones | 1 agente + 1 prueba sin GPU + 20 + 1 evaluación | 23; el guion pide 21 |
| Dinero máximo | 20 × 1,75 + 2 | 37 USD |
| Horas que paga cada 1,75 USD en una [L4](https://huggingface.co/docs/hub/jobs-pricing) | 1,75 / 1,10 / 0,80 | 1,99 h; el límite es de 1,67 h |
| Duración máxima de los experimentos | 20 / 4 × 100 min | 8 h 20 min, sin esperas de GPU |
| Tiempo del sobre | 20 × 6.000 + 1.800 | 121.800 s |

**Para esa variante de Jobs se necesitaría aprobar otra política** (pregunta P5): los topes por plan, de 10 a 40 USD, y por día, de 12 a 40; `max_live`, de 1 a 4; y `rent.providers`, que debe incluir `hf`. Comprobar por separado el prepago de 37 USD, el bloqueo de sobregiro y el resto de la política de financiación; no usar créditos de Google.

### T25.7 Procesar 100 GB fuera y traer solo el informe

Los datos son 41.233 archivos que suman 100 GB. La persona pide hacerlo fuera aunque el PC termine antes. Para Google, cotizar primero subida, ubicación, operaciones, copia y conservación de los objetos, disco de trabajo y salida del informe. No mantener una VM encendida durante la transferencia inicial. Si no hay precio comparable o permiso para los datos, no se alquila. La tabla ilustra la alternativa de Jobs, no una comparación ya medida con Google.

| Concepto | En el PC | En Hugging Face Jobs |
|---|---|---|
| Subida | 0 | 62 GB comprimidos a 20 Mbps, con un 85 % útil: 8,1 h |
| Proceso | 1,4 h | 2 h en [`cpu-upgrade`: 8 procesadores, 32 GB de memoria, 50 GB de disco, 0,03 USD por hora](https://huggingface.co/docs/hub/jobs-pricing) |
| Coste | 0 USD adicionales | 0,06 USD; máximo autorizado, 0,10 |
| Almacén | — | Hasta 100 GB privados, incluidos en la [cuenta gratuita](https://huggingface.co/docs/hub/storage-limits) |

La recomendación cambia si el proceso en el PC dura más que la subida, si los mismos datos se usan varias veces o si ya están en la nube.

**Alternativa con C29 (fase 5):**

1. El agente escribe dos programas: uno agrupa los datos en partes comprimidas de 1 GB y otro los procesa parte por parte. Los prueba con el 1 % de los archivos. Las partes exigen 62 GB libres en el PC.
2. Aether sube las partes a un prefijo nuevo del bucket. Tras un corte, [solo se envían los archivos que faltan](https://huggingface.co/docs/hub/storage-buckets). Como un bucket no guarda versiones, Aether anota nombre, tamaño y huella de cada parte.
3. Con todas las partes comprobadas, lanza el trabajo. Los datos se montan y se leen de una en una, porque lo leído [ocupa el disco temporal](https://huggingface.co/docs/hub/jobs-large-datasets).
4. El trabajo escribe las tablas en el bucket y sube el recibo al final.
5. El PC trae `informe.md` y `resumen.json`. Las tablas quedan 14 días en el bucket.

```json
{"recipe":1,"name":"procesar","title":"Procesar los registros","kind":"task","source":"project",
 "env":{"kind":"container","image":"registro.example/procesar@sha256:<huella>"},
 "steps":[{"run":["python","procesar.py"]}],
 "needs":{"os":"linux","arch":"x64","cpu":8,"memoryMb":24000,"diskMb":30000},
 "inputs":[{"name":"datos","ref":"path:<carpeta de las partes>","mode":"mount"}],
 "outputs":[
  {"name":"informe","paths":["out/informe.md","out/resumen.json"],"policy":"bring","required":true,"maxMb":50},
  {"name":"tablas","paths":["out/tablas/**"],"policy":"offer","required":true,"keepDays":14}],
 "limits":{"timeSecs":10800,"idleSecs":1800,"logMb":64,"cost":{"currency":"USD","max_micro":100000}},
 "retry":{"on":["infrastructure"],"max":1},"effects":"none"}
```

**Con C35 y C36 (fase 6),** si los datos no caben en ese espacio o los necesitan varias nubes: `restic` cifra, sube solo los fragmentos nuevos y crea versiones, con un repositorio y una contraseña por conjunto de datos; el catálogo recuerda en qué lugares está cada versión. La segunda vez solo viajan los cambios.

| Aether se niega si… | Aether lo desaconseja si… |
|---|---|
| Los datos son `restricted`, o son `private` y falta permiso para ese destino | El PC termina antes que la subida |
| El precio es desconocido o el proveedor no fija hora de fin | El programa no se ha probado con una muestra |
| No hay espacio en el almacén o en la máquina | Se pide que un agente lea todo el contenido, que además llegaría al proveedor de su modelo |

| Si falla… | Resultado |
|---|---|
| Un archivo cambia durante la subida | La lista queda incompleta y no se lanza el trabajo |
| El informe supera 50 MB | Pasa a `offer`, con un aviso; la ejecución sigue siendo `ok` |
| Falta el informe | `failed`; las tablas se conservan para diagnosticar |

### T25.8 Máquinas propias primero, alquiler solo si hace falta

El archivo completo está en T6.9. Cada fase usa más claves:

| Fase | Clave de `compute.json` | Efecto |
|---|---|---|
| 2 (C16) | `default_machine` | Propone siempre la misma máquina. Con otro trabajo pesado en marcha, espera su turno |
| 4 (C22) | `without_card.machines` | Evita la tarjeta en máquinas sin sesiones ni secretos |
| 5 (C28) | `rent`, `limits` | Permite reservar dinero, con proveedores, máximo de alquileres y topes |
| 5 (C30) | `place.groups`, `place.spill` | `[["pc","own"],["cloud"]]` y 30 minutos: propone alquilar cuando nada propio cumple o la espera se alarga |

**Un trabajo que cambia de sitio.** A las 14:00 se envía a `taller` una compilación que pide 12 GB. Al vencer la espera se propone Google. Con la política estricta de T6.9, si no se demuestra bloqueo de cargos, se sigue esperando. Esta secuencia supone una política distinta y expresamente aprobada que acepta el riesgo bruto del ejemplo de T23.1:

| Hora | Qué ocurre | Qué se ve |
|---|---|---|
| 14:00 | `taller` la acepta y la deja en su cola | «Espera memoria en taller: pide 12 GB y hay 4» |
| 14:30 | Se cumple `waitSecs`. Se compara esperar con una VM de Google de 16 GB | «Esperar unos 50 min» o «Google, hasta 2 h; reserva prevista 1,43 USD; descuento sin confirmar» |
| 14:31 | La persona elige alquilar. Aether pide a `taller` que la retire | «Cancelación pedida, sin confirmar» |
| 14:31 | `taller` escribe un recibo `refused`, con `reason: withdrawn` | — |
| 14:32 | Con el recibo de retirada, se revalidan oferta y permiso, se reserva y se pide una sola VM | «Creación sin confirmar en Google» y, tras verificar identidad y arranque del trabajo, «En marcha» |

- Los 1,43 USD contemplan la posible retención del disco de recuperación de T23.1. Si el coste cambia y ya no cabe en la autorización, no se crea nada.
- Si `taller` ya había empezado, contesta con su estado y no se alquila nada.
- Si `taller` no responde, no se envía a otro sitio: podría estar en marcha.
- Un dato desconocido de una máquina no cumple el requisito; Aether propone volver a medirlo.
- Si el proveedor no tiene capacidad o supera el precio aprobado, la ejecución vuelve a esperar a las propias.
- Si no se confirma el borrado de una máquina alquilada, aparece «Liberación pendiente» con la tarifa de lo que siga activo o «precio sin confirmar». Aether la comprueba al abrir y cada hora.

### T25.9 Un solo PC después de actualizar Aether

| Momento | Desde | Qué cambia por dentro | Qué se ve |
|---|---|---|---|
| Al abrir | Fase 1 | Nada: ni procesos, ni conexiones, ni archivos nuevos | Lo mismo |
| Al lanzar una misión | Fase 1 (C4) | Se guarda antes de lanzarla; hoy se guarda después (`src-tauri/src/aether/dispatch/tools.rs:1030-1034`) | Lo mismo |
| Al integrar | Fase 1 (C3) | No se sobrescriben archivos ignorados | La misma confirmación |
| Al compilar o lanzar por primera vez | Tramo 2A (C6) | Se crea `runs.db` y se guarda el intento antes de lanzarlo | La misma orden, con duración y memoria máxima |
| Al cerrar a mitad de una compilación | Tramo 2A | Termina con el chat, como hoy, y el intento queda `lost` | «Se interrumpió a las 18:40 · [Repetir]» |
| Con dos trabajos pesados | — | La cola del PC no cambia | Lo mismo |

El supervisor que mantiene un trabajo sin la ventana llega en el tramo 2B, solo para Linux. En Windows no se prevé hasta la fase 8.

**Volver a la versión anterior.** `project.json` y `radar_memory.db` no cambian. `runs.db` lleva un número de compatibilidad: una versión anterior con el mismo número sigue escribiendo; con otro, solo lee y lo dice. Una versión de Aether sin Compute no abre ese archivo, y no necesita nada de él.

[Volver al índice](#indice)

---

<a id="anexo-a"></a>

## Anexo A. Clasificación de cada capacidad pedida

Las 215 viñetas y pasos numerados de los apartados 1 a 14 de la petición, sus doce frases de ejemplo y los requisitos escritos en prosa tienen aquí un estado. La compilación, las pruebas y los agentes en otras máquinas caben en la primera versión funcional (fases 1 a 4); los datos grandes, la GPU y los flujos generales llegan después sin rehacer lo anterior. 24 filas se rechazan, con su motivo.

| Estado | Significado en este anexo |
|---|---|
| Ya existe | Funciona hoy; se cita archivo y línea. Casi siempre, solo en este PC |
| En el diseño previo | Lo cubría el plan 2.2 o su primer diseño detallado y se conserva |
| Cambio de arquitectura | Obliga a cambiar una estructura actual o del diseño previo |
| Primera versión | Se añade o se redefine en 3.1 y llega en las fases 1 a 4 |
| Posterior | Llega en las fases 5 a 8 |
| Solo preparar | Se deja un punto de extensión, no necesariamente un campo admitido hoy |
| No conviene o no es viable | Se descarta y se explica por qué |

Cada fila tiene un solo estado, el que más ayuda a decidir. Una petición con respuestas distintas ocupa varias filas. «Dónde» indica la unidad de trabajo (C1 a C43, sección 26) y la fase en que queda completa.

### A.1 Trabajos computacionales genéricos

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Compilar proyectos en este PC | Ya existe | `crates/aether-worktrees/src/verify.rs:83-113` | Pasos declarados o detectados |
| Compilar proyectos en otra máquina | En el diseño previo | C8 y C9 a C16, fase 2 | Primera prioridad |
| Pruebas en este PC | Ya existe | `crates/aether-worktrees/src/verify.rs:287-338` | Con límite de tiempo y recibo |
| Pruebas unitarias y de integración en otra máquina | En el diseño previo | C8, fase 2 | Distingue los fallos que ya estaban en la base |
| Pruebas E2E en otra máquina | Primera versión | C9, C15, fase 2 | La receta aporta navegador o pantalla virtual; una interfaz de Windows exige Windows |
| Windows y Linux en GitHub Actions | Ya existe | `.aether/cloud.json:11-56` | Piloto sin validar; exige ramas publicadas |
| El mismo trabajo en varias plataformas, con evidencia por plataforma | Primera versión | C7, fase 2 | Separa dónde se compiló y dónde se probó |
| Compilar y probar en macOS | Posterior | Fase 8 | Exige un equipo Apple |
| Ejecutar scripts | Primera versión | C5, C9, fase 2 | La orden es una lista de argumentos |
| Procesamiento masivo de datos | Posterior | C35, C36, fase 6 | Necesita almacén y transferencias reanudables |
| Entrenar modelos | Posterior | C32–C35 y destino compatible, fases 5 y 6 | Detalle en A.3 |
| Ajustar modelos (fine-tuning) | Posterior | C34, fase 6 | Receta de entrenamiento con un modelo de partida |
| Usar un modelo servido en este PC | Ya existe | `src-tauri/src/assistant_local.rs:1-15` | Compatible con la API de OpenAI; Ollama por defecto |
| Inferencia por lotes en otra máquina | Posterior | C34, fase 6 | Tarea o serie con informe |
| Servir un modelo de forma continua | Posterior | Fase 8 | Clase `service` |
| Evaluar y comparar modelos | Posterior | C33, C34, fase 6 | La métrica la escribe el programa |
| Simulaciones con CPU | Primera versión | C9, C26, fases 2 y 4 | Una tarea o una serie |
| Simulaciones con GPU | Posterior | C33, fase 6 | Requiere medir y asignar la GPU |
| Imágenes, audio y vídeo con archivos pequeños y CPU | Primera versión | C9, C14, fase 2 | Con la herramienta del proyecto, por ejemplo FFmpeg |
| Imágenes, audio y vídeo con archivos grandes o GPU | Posterior | C35, C33, fase 6 | Los datos no pasan por el enlace de control |
| Renderizar con CPU | Primera versión | C9, C26, fases 2 y 4 | Un fotograma o tramo por elemento |
| Renderizar con GPU | Posterior | C33, fase 6 | Asigna una GPU entera |
| Benchmarks | Primera versión | C9, C16, fase 2 | Comparables solo en la misma máquina y sin otros trabajos |
| Series de experimentos con CPU | Primera versión | C26, fase 4 | Lista o combinación de parámetros |
| Tabla comparativa de métricas | Posterior | C33, fase 6 | Lee `AETHER_REPORT` del trabajo |
| Procesos de larga duración | En el diseño previo | C9, C24, fases 2 y 4 | Siguen sin SSH y sin el PC |
| Horarios en una máquina encendida | Primera versión | C26, fase 4 | Con un temporizador del sistema |
| Horarios que corran en un PC apagado | No conviene o no es viable | Sección 19 | Un equipo apagado no ejecuta nada; conviene otra máquina |
| Servidor de desarrollo en este PC | Ya existe | `src-tauri/src/aether/processes.rs:24` | Se cierra con el chat |
| Servicio persistente en otra máquina | Posterior | Fase 8 | La clase `service` se incorpora solo si se abre esa fase |
| Servicios públicos o de producción | No conviene o no es viable | Sección 29 | Sin alta disponibilidad; conviene un proveedor de alojamiento |
| Modelo de trabajo genérico | Cambio de arquitectura | C5, C6, fase 2 | Hoy misiones, cadenas, noches y procesos van por separado |
| Añadir cargas nuevas sin tocar el núcleo | Cambio de arquitectura | C5, C27, fases 2 y 5 | Basta una receta; un sistema operativo nuevo sí lo toca |
| Separar agente, trabajo, máquina, infraestructura y coordinación | Cambio de arquitectura | C5, C6, fase 2 | Conceptos con tablas propias (sección 1) |

### A.2 Compilación remota y desarrollo distribuido

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Compilaciones remotas completas e incrementales | En el diseño previo | C15, C8, fase 2 | Cada máquina conserva `target` |
| Detectar Rust, Node.js, Go, Python y .NET | Ya existe | `crates/aether-worktrees/src/detect.rs:11-17` | Solo en local |
| Compilar esos ecosistemas, C++ y otros en otra máquina | Primera versión | C5, C15, fase 2 | C++ necesita una receta escrita |
| Destinos Windows y Linux | En el diseño previo | C11, C7, fase 2 | Linux por SSH; Windows con GitHub Actions |
| Destino macOS | Posterior | Fase 8 | Exige un equipo Apple y adaptar el supervisor |
| Compilación cruzada | Solo preparar | Campos `built_on` y `tested_on`, C5 | Con una receta y sin garantía; cargo-xwin, sin probar |
| Dar por probado un ejecutable en un sistema donde no corrió | No conviene o no es viable | Sección 17 | Compilar en Linux no demuestra que funcione en Windows |
| Elegir máquina por sistema y herramientas | En el diseño previo | C11, C16, fase 2 | Un dato desconocido no cumple |
| Caché de compilación en este PC | Ya existe | `crates/aether-worktrees/src/verify.rs:354-355` | Usa sccache si está instalado |
| Caché persistente en cada máquina | En el diseño previo | C15, fase 2 | Separada por proyecto, confianza, plataforma y entorno |
| Copiar `target` de una máquina a otra | No conviene o no es viable | Sección 17 | Podría darse por válido código antiguo |
| Reutilizar dependencias entre ejecuciones | En el diseño previo | C15, fase 2 | Solo si coincide `env_id` |
| Aislamiento por rama y worktree en este PC | Ya existe | `src-tauri/src/aether/dispatch/worktree.rs:177-178` | Una carpeta por misión |
| Aislamiento por carpeta en otras máquinas | En el diseño previo | C3, C13, C15, fases 1 y 2 | No separa cuentas del sistema (A.12) |
| Enviar solo los cambios del código | En el diseño previo | C13, fase 2 | Paquetes Git con los objetos que faltan |
| Compilar cambios sin publicar en una máquina propia | En el diseño previo | C13, fase 2 | Instantánea que no altera la rama ni los archivos |
| Compilar cambios sin publicar en GitHub Actions | Primera versión | C13, C17, fase 2 | Rama temporal, con permiso del proyecto y borrado al terminar |
| Ejecutar todas las pruebas fuera | En el diseño previo | C8, fase 2 | Usa `project:verify.full`; `project.json` no cambia |
| Traer ejecutables de forma automática | Primera versión | C14, fase 2 | Lo marcado `bring`, hasta 100 MB por ejecución |
| Comprobar los archivos descargados de Actions | Ya existe | `src-tauri/src/aether/cloud/evidence.rs:91-111` | Rechaza enlaces, vacíos y nombres no aprobados |
| Recibo con origen, entorno y huellas | Primera versión | C9, C14, fase 2 | Lo autentica el canal SSH |
| Recibo firmado y procedencia SLSA | Solo preparar | Campo `sig`, C5 | Solo para lo que se publique |
| Devolver los errores al agente responsable | En el diseño previo | C8, fase 2 | Solo la clase `code`; el registro, como dato no confiable |
| Repetir según una política | Primera versión | C5, C8, fase 2 | `retry` por clase; un error de código no se repite |
| Saber cuándo no conviene compilar fuera | Primera versión | C6, C16, fase 2 | Con tiempos medidos; si faltan, lo dice |
| Decidir entre este PC y otra máquina | Primera versión | C16, fase 2 | El usuario decide con tiempos medidos; elección automática en C30 |

### A.3 Machine Learning e inteligencia artificial

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Entrenar desde cero modelos que caben en una máquina | Posterior | C34, fase 6 | Con el programa del proyecto |
| Entrenar desde cero un modelo de lenguaje grande | No conviene o no es viable | Sección 18 | Excede un presupuesto personal; conviene ajustar uno existente |
| Ajuste de modelos (fine-tuning) | Posterior | C34, fase 6 | Con prueba corta previa |
| Entrenar con CPU | Primera versión | C9, fase 2 | Tarea normal, sin puntos de control gestionados |
| Entrenar con GPU | Posterior | C32–C35 y un destino con GPU, fases 5 y 6 | Espera a un entrenamiento real que sirva de prueba |
| Varias GPU en una máquina | Posterior | C33, fase 6 | Clave `count`; el reparto lo hace el framework |
| Varias máquinas de un mismo proveedor | Solo preparar | Extensión futura de T6.3 | Fase 8, si un modelo no cabe en una máquina |
| Repartir un modelo entre equipos de casa y la nube | No conviene o no es viable | Sección 18 | La red doméstica es el cuello de botella |
| Inferencia | Posterior | C34, fase 6; servicio, fase 8 | El uso de un servidor local ya existe (A.1) |
| Evaluación y comparación | Posterior | C33, C34, fase 6 | Con datos no usados al entrenar |
| Lista o rejilla de valores | Primera versión | C26, fase 4 | En equipos propios, todavía sin tabla de métricas |
| Búsqueda adaptativa | Posterior | C38, fase 6 | La decide Optuna |
| Experimentos en paralelo en equipos propios | Primera versión | C26, fase 4 | Tantos como quepan |
| Experimentos en paralelo en máquinas alquiladas | Posterior | C28 y C31, C29 o C37, fases 5 y 6 | Tope común y tope por experimento |
| Conjuntos de datos | Posterior | C35, C36, fase 6 | Nombre, versión, lugares y permisos |
| Modelos y versiones | Posterior | C34, fase 6 | Con código, datos y métrica de origen |
| Puntos de control | Posterior | C32, fase 6 | El programa los escribe; Aether los sube y comprueba |
| Reanudar un entrenamiento que guarda puntos de control | Posterior | C32, fase 6 | Se pierde lo posterior al último punto comprobado |
| Reanudar un entrenamiento que no los guarda | No conviene o no es viable | Sección 14 | No hay estado que cargar: se empieza de cero |
| Métricas definidas por el programa | Posterior | C33, fase 6 | El formato `AETHER_REPORT` se fija en C5 |
| Comparar experimentos | Posterior | C33, fase 6 | Muestra también los fallidos |
| Parada temprana | Posterior | C33, fase 6 | Reglas `stopWhen`, además de la del framework |
| Registrar código, entorno y parámetros | Primera versión | C5, C15, fase 2 | Datos y semilla, en la fase 6 |
| Resultados idénticos bit a bit en cualquier equipo | No conviene o no es viable | Sección 18 | PyTorch [no lo garantiza](https://docs.pytorch.org/docs/2.16/notes/randomness.html) |
| Recuperar el modelo entrenado | Posterior | C32, C34, fase 6 | Queda en el almacén; se descarga al pedirlo |
| Scripts de investigación | Primera versión | C9, fase 2 | Tareas normales |
| Cuaderno ejecutado con parámetros | Posterior | C34, fase 6 | Con Papermill |
| Cuaderno interactivo | Posterior | Fase 8 | `service` con parada por inactividad |
| PyTorch, TensorFlow y CUDA | Posterior | C33, C34, fase 6 | Van en la receta; Aether comprueba la compatibilidad |
| ROCm | Posterior | C33, fase 6 | La sonda lo detecta; depende de framework y tarjeta |
| Jupyter y MLflow | Posterior | Fase 8 | MLflow, con más de unas decenas de experimentos |
| Ray como planificador de Aether | No conviene o no es viable | Sección 20 | Añade servicios permanentes; un proyecto puede usarlo por su cuenta |
| Distinguir lo que garantiza Aether de lo que depende del programa | Posterior | C32, fase 6 | Tabla en la sección 18.9 |

### A.4 Gestión inteligente de recursos

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Arquitectura del procesador | Primera versión | C11, fase 2 | Medida |
| Núcleos e hilos | Primera versión | C11, fase 2 | Con el límite del grupo de control |
| Memoria libre de este PC | Ya existe | `crates/aether-worktrees/src/resources.rs:7-12` | No lee la memoria total |
| Memoria total y libre de cada máquina | Primera versión | C11, fase 2 | Filtro y admisión |
| GPU disponibles | Posterior | C33, fase 6 | Con la herramienta del fabricante |
| Modelo de GPU | Posterior | C33, fase 6 | Informativo; se elige por memoria |
| VRAM | Posterior | C33, fase 6 | La asignada, no la nominal |
| Compatibilidad con aceleradores | Posterior | C33, fase 6 | La prueba corta lo confirma |
| Disco libre de este PC | Ya existe | `crates/aether-worktrees/src/resources.rs:7-12` | Del volumen de la cola |
| Disco libre de cada máquina | Primera versión | C11, C14, fase 2 | Del volumen de trabajo |
| Velocidad del disco | Primera versión | C11, fase 2 | Solo con una prueba que se pide |
| Sistema operativo | Primera versión | C11, fase 2 | Medido |
| Herramientas instaladas | En el diseño previo | C11, C15, fase 2 | Solo las que pide cada receta |
| Virtualización | Primera versión | C12, fase 2 | Que exista no da permiso para usarla |
| Ancho de banda | Primera versión | C11, C14, fase 2 | Medido en transferencias reales |
| Latencia | Primera versión | C10, fase 2 | Medida en cada saludo del enlace |
| Disponibilidad | Primera versión | C11, fase 2 | Contactos pasados, no una promesa |
| Carga de este PC | Ya existe | `crates/aether-worktrees/src/resources.rs:92-99` | CPU, memoria, disco y actividad del usuario |
| Carga de cada máquina | Primera versión | C11, C16, fase 2 | Con la hora de la lectura |
| Coste declarado de un equipo propio | Primera versión | C11, fase 2 | Lo indica el usuario |
| Precio de un proveedor, con fecha | Posterior | C28, fase 5 | Si es desconocido, no se alquila |
| Restricciones de uso y horarios | Primera versión | C12, fase 2 | Las declara el usuario, nunca la máquina |
| Ubicación geográfica | Primera versión | C11, fase 2 | Declarada, o la región del proveedor |
| Nivel de confianza | En el diseño previo | C12, fase 2 | Propia, nube conocida o mercado |
| Criterio: menor coste | Posterior | C28, fase 5 | Los equipos propios no tienen alquiler |
| Criterio: menor tiempo | Posterior | C30, fase 5 | Cola, envío, preparación, ejecución y vuelta |
| Criterio: precio y rendimiento | Posterior | C28, fase 5 | Coste hasta terminar, no por hora |
| Criterio: disponibilidad | Posterior | C30, fase 5 | Con el historial de contactos |
| Criterio: menor envío de código | Posterior | C30, fase 5 | Dentro del tiempo estimado |
| Criterio: menor movimiento de datos grandes | Posterior | C36, fase 6 | Tiempo y coste de mover |
| Criterio: privacidad | Primera versión | C12, C16, fase 2 | Filtro obligatorio, no preferencia |
| Criterio: equipos propios primero | Posterior | C30, fase 5 | Orden de grupos |
| Requisitos de sistema, CPU, memoria y disco | En el diseño previo | C16, fase 2 | Clave `needs` |
| Requisitos de GPU | Posterior | C33, fase 6 | Requiere anunciar `needs.gpu` |
| Preferir la máquina con la copia preparada | Posterior | C30, fase 5 | Acorta la estimación y decide empates |
| Preferir la máquina que ya tiene los datos | Posterior | C36, fase 6 | Según `data_places` |
| Elegir la máquina a mano | En el diseño previo | C8, C22, fases 2 y 4 | «Ejecutar en»; los filtros siguen vigentes |
| Delegar la elección en Aether | Primera versión | C16, fase 2 | En fase 2 solo destino habitual y filtros; colocación completa en C30 |
| Cola de compilaciones en este PC | Ya existe | `crates/aether-worktrees/src/semaphore/coordinator.rs:104-110` | Por turnos, compartida entre procesos |
| Cola y admisión en cada máquina | Cambio de arquitectura | C16, C26, fases 2 y 4 | Turnos; admisión por memoria desde C30 y GPU desde C33 |
| Prioridades | Posterior | C30, fase 5 | `interactive`, `normal` y `background` |
| Interrumpir un trabajo para dar paso a otro | Solo preparar | `desired: suspend`, C5 | Solo es seguro con puntos de control |
| Reserva de recursos | Primera versión | C16, fase 2 | Un trabajo pesado por turno; admisión por cantidades desde C30 |
| Límites de concurrencia y prevención de sobrecarga | Primera versión | C16, C26, fases 2 y 4 | Lo que no cabe espera o se rechaza |

### A.5 Infraestructura híbrida y multiproveedor

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| PC principal | Ya existe | `crates/aether-worktrees/src/verify.rs:287-338` | Un candidato más, salvo en el repositorio de Aether |
| Segundo PC con Linux, como ejecutor | En el diseño previo | C11, fase 2 | Por SSH |
| Segundo PC con Windows, como ejecutor | Posterior | Fase 8 | Hasta entonces, GitHub Actions |
| Segundo PC como otro puesto de mando | Posterior | Fase 8 | Mientras tanto, `ssh -t servidor aether` |
| Notebook antiguo | Primera versión | C11, fase 2 | Linux x64 con systemd; no para dirigir un plan |
| Equipos de la red local | En el diseño previo | C10, C11, fase 2 | Fuera de casa, con una red privada |
| Servidores propios | En el diseño previo | C11, fase 2 | Primer destino previsto |
| Servidores dedicados | En el diseño previo | C12, fase 2 | Como uno propio, con su nivel de confianza |
| VPS | En el diseño previo | C11, fase 2 | El que ya esté contratado |
| Google Cloud | En el diseño previo | E2, C11 y C31 | Piloto manual en fase 0, registro en 2B y primer alquiler automatizado en fase 5 |
| AWS | Posterior | Fase 8 | Mediante dstack |
| Microsoft Azure | Posterior | Fase 8 | Mediante dstack |
| Hetzner como servidor fijo | Primera versión | C11, fase 2 | Por SSH, como cualquier VPS |
| Hetzner con alquiler automático | No conviene o no es viable | Sección 13 | Sin hora de fin conocida; [cobra hasta borrar el servidor](https://docs.hetzner.com/cloud/billing/faq/) |
| DigitalOcean | Posterior | Fase 8 | Mediante dstack; como VPS, desde la fase 2 |
| RunPod | Posterior | C37, fase 6 | El proveedor detiene a la hora fijada; Aether borra el pod |
| Vast.ai | Posterior | Fase 8 | Mediante dstack; solo material que podría ser público |
| Hugging Face Jobs | Posterior | C29, fase 5 | Ejecutor opcional: sin máquina que administrar |
| Lambda y otros | Posterior | Fase 8 | Mediante dstack |
| Máquinas por horas | En el diseño previo | C27, C28 y el adaptador elegido, fase 5 | Reserva previa y hasta tres apagados, según el destino |
| Añadir un proveedor como extensión | Cambio de arquitectura | C27, fase 5 | Adaptador interno; proceso externo solo en fase 8 |
| Separar administrar lo existente de crear lo nuevo | En el diseño previo | C11 y C31, fases 2 y 5 | El alta por SSH no usa el contrato de proveedor |
| No suponer las mismas garantías en todos | Posterior | C27, fase 5 | Cada adaptador declara `caps`, `hard_stop` y `max_trust` |

### A.6 Entornos reproducibles y portabilidad

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Contenedores | Posterior | C27 y destino compatible, fases 5 y 6 | En Jobs desde la fase 5; no son obligatorios en máquinas propias |
| Entornos virtuales de Python | Primera versión | C15, fase 2 | Con uv y el archivo de bloqueo |
| Versiones de lenguajes | Primera versión | C15, fase 2 | Las que declara el proyecto, con mise o rustup |
| Dependencias bloqueadas | Primera versión | C15, fase 2 | Huellas aparte en el recibo; no cambian `env_id` |
| Toolchains de compilación | Primera versión | C15, fase 2 | C15 creará `rust-toolchain.toml` para Aether |
| Imágenes reutilizables | Posterior | C27 y destino compatible, fases 5 y 6 | Fijadas por huella, no por etiqueta |
| Compatibilidad entre controladores y aceleradores | Posterior | C33, fase 6 | El controlador pertenece a la máquina, no a la imagen |
| Lista permitida para los agentes nocturnos | Ya existe | `src-tauri/src/aether/workbench/night/drivers.rs:197-228` | Los demás agentes heredan casi todo el entorno |
| Lista permitida para toda ejecución | Primera versión | C2, C9, fases 1 y 2 | Los secretos se piden por nombre |
| Configuración por proyecto | Ya existe | `crates/aether-worktrees/src/config.rs:99-104` | `.aether/project.json`; no cambia |
| Recetas por proyecto | Primera versión | C5, fase 2 | En `.aether/recipes/` |
| Entornos persistentes y efímeros | Primera versión | C15, fase 2 | Copia preparada en equipos propios; limpia en los temporales |
| Preparar una máquina | En el diseño previo | C11, C15, fase 2 | Instala lo aprobado; lo que pide `sudo` se indica |
| Validar antes de enviar | En el diseño previo | C15, C16, fase 2 | Lo que falta se dice antes de empezar |
| Versionar entornos | Primera versión | C15, fase 2 | `env_id`: huella de lo pedido |
| Identificar el entorno usado | Primera versión | C15, fase 2 | `env_seen`: mismas herramientas, no mismos bytes |
| Ejecución nativa sin exigir Docker | Primera versión | C15, fase 2 | Valor por defecto |

### A.7 Datos, almacenamiento y artefactos

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Transferencia incremental de código | En el diseño previo | C13, fase 2 | Con Git |
| Transferencia incremental de datos | Posterior | C35, fase 6 | rclone o restic |
| Compresión de datos | Posterior | C35, fase 6 | restic; Git ya comprime el código |
| Reanudar transferencias | Posterior | C35, fase 6 | restic; rclone [no continúa un archivo a medias en S3](https://github.com/rclone/rclone/issues/87) |
| Deduplicación | Posterior | C35, fase 6 | restic; sin sistema propio |
| Integridad de los resultados | Primera versión | C14, fase 2 | Tamaño y SHA-256 antes del nombre final |
| Integridad de los datos | Posterior | C35, fase 6 | La de cada herramienta, anotada en un manifiesto |
| Caché distribuida entre máquinas | No conviene o no es viable | Sección 29 | Con menos de diez equipos no compensa |
| Conjuntos de datos persistentes | Posterior | C36, fase 6 | Se suben una vez |
| Versiones de los datos | Posterior | C36, fase 6 | Una versión publicada no cambia |
| Almacén de objetos | Posterior | C35, fase 6 | Compatible con S3; se recomienda Cloudflare R2 |
| Usar una carpeta local en su sitio | Primera versión | C14, fase 2 | `path:`, sin copiarla |
| Saber en qué lugares está cada dato | Posterior | C36, fase 6 | Tabla `data_places` |
| Traer solo lo pedido | En el diseño previo | C14, fase 2 | `bring`, `offer` o `never` |
| Caducidad de resultados y copias en cada máquina | En el diseño previo | C14, fase 2 | Avisa antes de borrar lo no recogido |
| Retención en el almacén | Posterior | C36, fase 6 | Coste mensual a la vista |
| Espacio disponible | En el diseño previo | C14, fase 2 | Mínimo libre y limpieza explicada |
| Coste de mover y guardar | Posterior | C28, C36, fases 5 y 6 | Entra en la estimación y en el tope |
| No volver a subir un conjunto de 100 GB | Posterior | C35, C36, fase 6 | Después viajan solo los cambios |
| No descargar cientos de GB sin pedirlo | Primera versión | C14, fase 2 | Más de 100 MB por ejecución nunca vienen solos |
| Ubicación de los datos al elegir máquina | Posterior | C36, fase 6 | Los datos llegan al almacén antes de alquilar |

### A.8 Autonomía y tolerancia a fallos

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Guardar el intento nocturno antes de lanzarlo | Ya existe | `src-tauri/src/aether/workbench/night/engine.rs:240-242` | Solo en encargos nocturnos |
| Guardar todo trabajo antes de lanzarlo | Cambio de arquitectura | C4 y C6, fases 1 y 2 | Hoy la misión se guarda después (`src-tauri/src/aether/dispatch/tools.rs:1030-1034`) |
| Volver a las terminales de este PC | Ya existe | `docs/terminal-host.md:3` | El host sobrevive al cierre de la interfaz |
| Reconectar con otras máquinas | En el diseño previo | C10, C19, fases 2 y 3 | Desde el último suceso recibido |
| Reinicio con noches o cadenas locales | Ya existe | `src-tauri/src/persistence/workbenches/night.rs:475-506` | Quedan inciertas o en pausa; no se repiten |
| Reinicio de otra máquina | En el diseño previo | C9, C26, fases 2 y 4 | Detecta otro arranque y aplica los reintentos |
| Cortes de red | En el diseño previo | C10, fase 2 | El trabajo sigue; la vista dice cuándo se comprobó |
| Seguir con el PC apagado | Cambio de arquitectura | C9, C24, fases 2 y 4 | Ejecución suelta, fase 2; planes y agentes, fase 4 |
| Relevo automático del coordinador | No conviene o no es viable | Sección 29 | Puede haber dos al mando; se reconstruye preguntando |
| Reinicio inesperado de una máquina | En el diseño previo | C9, C10, fase 2 | Sin recibo, el intento es `lost` |
| Interrupción de un proveedor | Posterior | C27, C28 y el adaptador elegido, fase 5 | Se confirma con el proveedor antes de sustituir la máquina |
| Máquinas interrumpibles | Posterior | C32, fase 6 | Solo con trabajos repetibles o puntos de control |
| Reintentos configurables | Primera versión | C5, C8, fase 2 | Por clase de fallo, sin renovar el presupuesto |
| Puntos de control | Posterior | C32, fase 6 | Extensión opcional del contrato |
| Reanudar en otra máquina desde un punto de control | Posterior | C32, fase 6 | Proceso nuevo que carga lo guardado |
| «Continuar allí» con un agente | En el diseño previo | C25, fase 4 | Sesión nueva con código exacto y resumen |
| Trasladar un proceso vivo | No conviene o no es viable | Sección 14 | CRIU [tiene límites con dispositivos y conexiones](https://criu.org/What_cannot_be_checkpointed) |
| Cancelar un proceso del chat en este PC | Ya existe | `src-tauri/src/aether/processes.rs:80-107` | Espera a confirmar el cierre |
| Cancelar en otra máquina | En el diseño previo | C9, C10, fase 2 | Separa «pedida» de «confirmada» |
| Pausar un agente entre turnos | Primera versión | C23, C25, fase 4 | No a mitad de una herramienta |
| Pausar un trabajo con puntos de control | Posterior | C32, fase 6 | Guarda, termina y libera la máquina |
| Pausar cualquier proceso y liberar su memoria | No conviene o no es viable | Sección 14 | Congelar no libera memoria ni GPU |
| Evitar duplicados | En el diseño previo | C6, C10, fase 2 | Repetir `start` devuelve el mismo intento |
| Reconciliar estados | En el diseño previo | C6, C10, fase 2 | Manda el disco de la máquina que ejecuta |
| Recuperar registros y resultados | En el diseño previo | C10, C14, fase 2 | Registro con tamaño máximo |
| Trabajos sin supervisor | Primera versión | C9, C10, fase 2 | `lock` libre y sin recibo |
| Máquinas alquiladas olvidadas | Posterior | C28, fase 5 | Barrido por etiqueta |
| Avisos dentro de Aether | Primera versión | C20, fase 3 | La política existe; hoy ninguna pantalla la usa |
| Aviso con el PC apagado | Primera versión | C24, fase 4 | Canal externo con frases fijas |
| Trabajo de ocho horas con el PC apagado | En el diseño previo | C9, C10, fase 2 | Cuando la máquina confirma que lo aceptó |
| Distinguir reconectar de reanudar | En el diseño previo | C9, C10, fase 2 | Textos distintos (sección 14.1) |
| Límites de tiempo y permisos sin el PC | Cambio de arquitectura | C5, C9, fase 2 | El permiso viaja entero y no se renueva |
| Límites de gasto sin el PC | Posterior | C28, fase 5 | Reserva previa y corte del proveedor |

### A.9 Observabilidad y telemetría

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| CPU de este PC | Ya existe | `crates/aether-worktrees/src/resources.rs:92-99` | Lectura puntual |
| CPU por máquina y por trabajo | Primera versión | C9, C11, fase 2 | Durante el trabajo |
| RAM de este PC | Ya existe | `crates/aether-worktrees/src/resources.rs:92-99` | Memoria disponible |
| RAM por máquina y por trabajo | Primera versión | C9, C11, fase 2 | Guarda el máximo |
| Uso de GPU | Posterior | C33, fase 6 | Medido |
| Uso de VRAM | Posterior | C33, fase 6 | Medido |
| Temperaturas | Posterior | C33, fase 6 | GPU; la CPU, donde el sistema la publique |
| Vatios de la GPU | Posterior | C33, fase 6 | Si el controlador los da |
| Consumo total del equipo | No conviene o no es viable | Sección 9 | Ningún contador lo mide; haría falta un enchufe medidor |
| Disco por máquina y por trabajo | Primera versión | C11, C14, fase 2 | Incluye copias y resultados |
| Transferencias de red | Primera versión | C14, fase 2 | Solo los bytes que mueve Aether |
| Tiempo transcurrido | Primera versión | C6, C9, fase 2 | Por fases del intento |
| Tiempo restante | Primera versión | C6, C16, fase 2 | Con historial; si falta, «sin historial» |
| Progreso | Primera versión | C5, C9, fase 2 | Lo escribe el programa o se deduce de la herramienta |
| Coste acumulado | Posterior | C28, fase 5 | Calculado; la factura llega después |
| Coste final estimado | Posterior | C28, fase 5 | Junto al máximo reservado |
| Registro en directo | En el diseño previo | C10, fase 2 | Desde el último suceso recibido |
| Historial de ejecuciones | Primera versión | C6, fase 2 | También en local |
| Métricas propias del trabajo | Posterior | C33, fase 6 | Se guardan desde C9; se comparan en C33 |
| Consulta desde el chat y la TUI | Primera versión | C11, C8, C20, fases 2 y 3 | Crece por fases; C40 la completa |
| Consulta desde el teléfono u otras interfaces | Posterior | Fase 8 | Los sucesos con cursor ya lo permiten |
| Distinguir medido, estimado y sin dato | Primera versión | C11, fase 2 | Con origen, hora y motivo si falta |
| Telemetría fuera del dibujo de la pantalla | Ya existe | `src-tauri/src/tui/coordinator.rs:1-4` | La lectura remota seguirá el mismo patrón (C20) |

### A.10 Control de gastos y escalado automático

**Ampliación de 3.1.** La reserva de presupuesto de C28 incluye ahora el seguimiento separado de concesiones, vencimientos, cobertura estimada y cargo neto (13.11 y T13.6). Es una extensión del diseño, no otra capacidad de la petición original ni una función ya disponible. El recuento de A.15 conserva el inventario original.

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Tope de consumo de IA por misión | Ya existe | `src-tauri/src/persistence/budgets.rs:28-36` | Se mide tras gastar; no detiene una factura |
| Presupuesto por trabajo alquilado | Posterior | C28, fase 5 | De la ejecución, no del intento |
| Presupuesto por proyecto | En el diseño previo | C28, fase 5 | Hoy solo para consumo de IA |
| Presupuestos diario y mensual | Posterior | C28, fase 5 | Propuesta: 12 USD al día y 60 al mes |
| Presupuesto global | En el diseño previo | C28, fase 5 | En la misma tabla |
| Estimar antes de ejecutar | Posterior | C28, fase 5 | Con el máximo y lo que seguirá cobrándose |
| Comparar precios | Posterior | C28 y adaptadores habilitados, fases 5 y 6 | Solo proveedores conectados |
| Nivel de aviso del consumo de IA | Ya existe | `src-tauri/src/persistence/budgets.rs:83-93` | Avisa al 80 %; exceso al 100 % |
| Alertas de gasto en máquinas | Posterior | C28, fase 5 | Sobre reserva y gasto calculado |
| Límites de tiempo | Primera versión | C9, fase 2 | Los aplica la máquina, también sin el PC |
| Límites de recursos | Primera versión | C9, C16, fase 2 | Memoria y CPU con systemd; sin límite general de VRAM |
| Confirmar lo que cuesta dinero | En el diseño previo | C28, fase 5 | Al principio, todo alquiler pide tarjeta |
| Apagado automático | En el diseño previo | C28, C31, fase 5 | Hasta tres apagados, según el destino |
| Crear una máquina para un trabajo aprobado | En el diseño previo | C31, fase 5 | Reserva el bruto antes, incluso con créditos |
| Escalado automático sin una persona | Solo preparar | Reserva previa y hora de fin, C28 | Espera a tres meses de gasto previsto y facturado coincidentes |
| Eliminar recursos temporales | En el diseño previo | C28, C31, fase 5 | Solo lo creado por Aether, con los resultados comprobados |
| Detectar máquinas ociosas | Posterior | C28, fase 5 | Encendida y sin trabajo |
| Detectar recursos que siguen cobrando | En el diseño previo | C28, fase 5 | Barrido por etiqueta al abrir Aether |
| Costes de disco, IP y transferencia | En el diseño previo | C28, fase 5 | Forman el coste fijo de la ventana (sección 13.3) |
| Historial del consumo de IA | Ya existe | `src-tauri/src/persistence/usage_ledger.rs:1-6` | Sin precio no cuenta como cero |
| Historial de gasto en máquinas | Posterior | C28, fase 5 | Estimado y facturado, sin sobrescribir |
| Interruptores de autonomía por proyecto | Ya existe | `src-tauri/src/persistence/autonomy.rs:80-85` | No contemplan dinero de máquinas |
| Autorizar gasto dentro de límites previos | Posterior | C28, fase 5 | Política con topes; ningún agente la cambia |
| Límite de tiempo de máquina con el PC apagado | Posterior | C28, C31, fase 5 | Garantizable si el proveedor fija hora de fin |
| Factura limitada al céntimo | No conviene o no es viable | Sección 13 | Impuestos, redondeos y retrasos no dependen de Aether |

### A.11 Workflows y automatización

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| A1. Codex implementa en una rama | Ya existe | `src-tauri/src/aether/dispatch/worktree.rs:177-178` | Aquí; en otra máquina, C23 (fase 4) |
| A2. Otra máquina compila la rama | En el diseño previo | C13, C8, fase 2 | Con los cambios exactos |
| A3. Otra máquina ejecuta las pruebas | Primera versión | C16, C8, fase 2 | Compila sus propios binarios de prueba |
| A4. Los errores vuelven a Codex | En el diseño previo | C8, fase 2 | Solo los que causó su cambio |
| A5. Correcciones automáticas en este PC | Ya existe | `src-tauri/src/aether/workbench/night.rs:267-280` | Encargos nocturnos; dos como máximo |
| A5. Correcciones de un agente en otra máquina | Primera versión | C23, fase 4 | Encargo al mismo agente |
| A6. Verificar de nuevo | Primera versión | C8, fase 2 | El ciclo sin intervención llega con C42 (fase 7) |
| A7. Otro agente revisa en este PC | Ya existe | `src-tauri/src/aether/workbench/night/schedule.rs:36-50` | Claude o Codex; solo de noche |
| A7. Revisión dentro de un flujo entre máquinas | Posterior | C42, fase 7 | La opinión de un modelo no autoriza a integrar |
| A8. Presentar el resultado sin integrar | Ya existe | `src-tauri/src/aether/workbench/night/engine.rs:188-195` | Termina «Sin integración automática» |
| Integrar o publicar de forma automática | No conviene o no es viable | Sección 29 | Decide la persona |
| B1. Un agente prepara el script | Ya existe | `src-tauri/src/aether/dispatch/worktree.rs:177-178` | Misión normal |
| B2. Encontrar una GPU compatible | Posterior | C33, fase 6 | Filtros y prueba corta |
| B3. Preparar el entorno | Primera versión | C15, fase 2 | La parte de GPU, en la fase 6 |
| B4. Sincronizar los datos | Posterior | C35, C36, fase 6 | Una subida al almacén |
| B5. Experimentos en paralelo | Posterior | C26 y destinos compatibles, fases 4, 5 y 6 | En CPU propia, desde la fase 4 |
| B6. Comparar resultados | Posterior | C33, fase 6 | Métrica, tiempo y coste |
| B7. Elegir el mejor | Posterior | C41, C42, fase 7 | Paso `select`, con regla fija |
| B8. Traer lo necesario | En el diseño previo | C14, fase 2 | Como en cualquier trabajo |
| B9. Apagar lo temporal | En el diseño previo | C28, C31, fase 5 | Obligación del motor, no un paso |
| Dependencias entre misiones en este PC | Ya existe | `src-tauri/src/aether/pipeline.rs:14` | Cadenas de seis pasos como máximo |
| Dependencias entre trabajos de varias máquinas | Cambio de arquitectura | C41, C42, fase 7 | Motor condicional; la sustitución requiere además C43 y P25 |
| Ejecución paralela dentro de un flujo | Posterior | C42, fase 7 | Las series sueltas, en la fase 4 |
| Condiciones | Posterior | C41, fase 7 | Sobre hechos del recibo, nunca sobre texto |
| Reintentos dentro de un flujo | Posterior | C42, fase 7 | Un fallo de infraestructura no gasta una pasada |
| Cancelar un flujo completo | Posterior | C42, fase 7 | Muestra las máquinas sin confirmar |
| Aprobación humana entre pasos | Ya existe | `src-tauri/src/aether/pipeline.rs:56-59` | En las cadenas actuales |
| Aprobación ligada a la huella de lo aprobado | Primera versión | C5, C22, fases 2 y 4 | Cambiar algo obliga a aprobar de nuevo |
| Límite de iteraciones | Posterior | C41, fase 7 | `max` obligatorio |
| Que un agente pida recursos sin permisos ilimitados | Posterior | C39, fase 7 | Sobre delegado, vacío por defecto y sin dinero |
| Que un agente cree otros agentes por esa vía | No conviene o no es viable | Sección 19 | Multiplica el gasto; la profundidad es uno |

### A.12 Seguridad, privacidad y confianza

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Autenticación entre máquinas | En el diseño previo | C10, C11, fase 2 | Clave SSH por máquina y huella del servidor fijada |
| Comunicación cifrada | En el diseño previo | C10, fase 2 | La de SSH |
| No copiar sesiones ni credenciales de los CLI | En el diseño previo | C21, fase 3 | Se inicia sesión en cada máquina con la orden oficial |
| Sacar claves de argumentos y archivos legibles | Primera versión | C2, fase 1 | Hoy la del puente va en ellos (`src-tauri/src/aether/mcp_bridge.rs:123-129`) |
| Permisos por máquina, proyecto y trabajo | Primera versión | C5, C12, C22, fases 2 y 4 | Denegados por defecto |
| Carpetas, entorno y límites propios por ejecución | Primera versión | C9, C15, fase 2 | La misma cuenta puede leer otras carpetas |
| Aislamiento en contenedor con salida de red controlada | Posterior | Fase 8 | Para código ajeno en máquinas con sesiones |
| Separar niveles de confianza | Primera versión | C12, fase 2 | Tres; desde la fase 5, por oferta |
| Restringir qué proyectos salen del PC | Primera versión | C12, fase 2 | Clases `public`, `private` y `restricted` |
| Restringir qué conjuntos de datos salen | Posterior | C36, fase 6 | La misma clase, por conjunto |
| Proteger el código privado | Primera versión | C12, C13, fase 2 | Permiso por proyecto; la tarjeta dice qué sale |
| Código privado en un mercado de terceros | No conviene o no es viable | Sección 12 | El dueño del equipo puede leerlo |
| Acceso a los conjuntos de datos | Posterior | C35, C36, fase 6 | Permisos temporales y limitados |
| Proteger secretos | Primera versión | C2, C9, C12, fases 1 y 2 | Por referencia; solo al paso que los declara |
| Auditoría de acciones en este PC | Ya existe | `src-tauri/src/persistence.rs:120-129` | Sin máquina ni huella de aprobación |
| Auditoría con máquina, ejecución y aprobación | Primera versión | C6, C22, fases 2 y 4 | El recibo completa el registro |
| Revocar una máquina | Primera versión | C12, fase 2 | Si no responde, queda «pendiente» |
| Enumerar lo que hay que rotar al quitar una máquina | Primera versión | C12, fase 2 | Claves, secretos y sesiones que tuvo |
| Rotar credenciales de forma automática | No conviene o no es viable | Sección 12 | Exigiría guardar claves de administración de cada proveedor |
| Límites de ejecución | Primera versión | C9, C12, fase 2 | Se aplica el más estricto |
| Comprobar lo que vuelve | Primera versión | C13, C14, fase 2 | Cuarentena; nada se abre ni se ejecuta solo |
| Marcar resultados de agentes como datos | Ya existe | `src-tauri/src/aether/pipeline/coordinator.rs:406` | En las cadenas actuales |
| Limitar lo que un texto hostil puede provocar | Primera versión | C8, C22, fases 2 y 4 | Nunca autoriza; tras leer texto remoto, todo pide tarjeta |
| Detectar siempre instrucciones maliciosas | No conviene o no es viable | Sección 29 | Los filtros publicados se han superado con ataques adaptativos |
| Mínimo privilegio | Cambio de arquitectura | C2, C12, fases 1 y 2 | De heredar el entorno a conceder cada cosa |
| Vincular una máquina sin darle proyectos ni credenciales | Primera versión | C11, fase 2 | Solo permite ver su salud y ser candidata |
| Usar máquinas de un mercado de terceros | Posterior | Fase 8 | Solo con datos y código que podrían ser públicos |

### A.13 Experiencia de usuario y lenguaje natural

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| 1. «Compila Aether en la máquina más potente…» | Primera versión | C8, C7, fase 2 | La más rápida que sirva para Windows, no la mayor |
| 2. «Ejecuta las pruebas de todos los agentes…» | Primera versión | C8, C26, fases 2 y 4 | Una a una, fase 2; en serie, fase 4 |
| 3. «Entrena este modelo durante la noche…» | Posterior | C32–C35 y un destino compatible, fases 5 y 6 | Ejemplo 25.4 |
| 4. «Busca la opción más económica…» | Posterior | C28 y adaptadores habilitados, fases 5 y 6 | Coste total, no solo por hora |
| 5. «Ejecuta estos 20 experimentos…» · lanzarlos | Primera versión | C26, fase 4 | Con CPU propia |
| 5. «…y compárame los resultados» | Posterior | C33, fase 6 | Ejemplo 25.6 |
| 6. «Procesa estos 100 GB…» | Posterior | C35, C36, fase 6 | Ejemplo 25.7 |
| 7. «Utiliza primero mis computadores…» | Posterior | C30, fase 5 | Grupos en orden |
| 7. «…y solamente alquila si no hay capacidad» | Posterior | C28, C31, fase 5 | Propone; alquila solo con tarjeta o política |
| 8. «Muéstrame qué máquinas están encendidas…» | Primera versión | C11, C20, fases 2 y 3 | Sin respuesta es «sin contacto», no «apagada» |
| 8. «…y cuánto dinero estoy gastando» | Posterior | C28, fase 5 | Calculado y facturado por separado |
| 9. «Guarda el modelo, apaga la máquina y notifícame» | Posterior | C28, C32, C34, fases 5 y 6 | No borra la máquina sin comprobar el modelo |
| 10. «Reanuda el entrenamiento desde el último checkpoint…» | Posterior | C32, fase 6 | Ejemplo 25.5 |
| 11. «¿Me conviene más localmente…?» · equipos propios | Primera versión | C16, fase 2 | Con tiempos medidos |
| 11. «…o enviarlo a la nube?» | Posterior | C28, fase 5 | Añade el coste |
| 12. «¿Cuánto tiempo y dinero me ahorré…?» | Posterior | C28, fase 5 | Se mide desde C6; solo cuenta lo comparable |
| Uso sin ser especialista | Primera versión | C11, C8, fase 2 | Tarjeta breve, sin SSH ni Docker |
| Control técnico para usuarios avanzados | Primera versión | C5, C8, fase 2 | Receta editable; guardarla exige aprobar de nuevo |

### A.14 Escalabilidad y arquitectura a largo plazo

| Capacidad | Estado | Dónde | Nota breve |
|---|---|---|---|
| Una sola máquina | Ya existe | `crates/aether-worktrees/src/verify.rs:287-338` | La fase 2 añade registro y tiempos |
| Dos equipos | En el diseño previo | C10, C11, fase 2 | Uno dirige y otro ejecuta |
| Un grupo pequeño de equipos propios | Primera versión | C11, C16, fase 2 | Lista común que muestra las diferencias |
| Equipos propios y nube | En el diseño previo | C27, C28, C30 y un proveedor, fase 5 | GitHub Actions entra antes, en la fase 2 |
| Varios servidores con GPU | Posterior | C33, C34 y destinos compatibles, fases 5 y 6 | Un trabajo por servidor |
| Decenas de trabajos a la vez | Primera versión | C16, C26, fases 2 y 4 | Sin medir; cada máquina gestiona su cola |
| Varios proveedores a la vez | Posterior | C27 y al menos dos adaptadores, fases 5 y 6; dstack, fase 8 | Cada trabajo corre en uno solo |
| Componentes independientes, contratos y adaptadores | Cambio de arquitectura | C5, C9, C27, fases 2 y 5 | Recetas, carpeta del intento y dos interfaces internas |
| Kubernetes, Nomad o Ray como base | No conviene o no es viable | Secciones 20 y 21 | Exigen servicios permanentes; no conocen ramas, sesiones ni topes |
| Slurm y Kubernetes como destino existente | Posterior | Fase 8 | Primero mediante dstack, con acceso real a uno |
| Docker | Posterior | C27 y destino compatible, fases 5 y 6 | Entorno opcional, nunca obligatorio |
| BuildKit administrado por Aether | No conviene o no es viable | Sección 20 | `docker build` ya lo usa |
| Caché remota de compilación compartida | No conviene o no es viable | Sección 17 | Basta la copia preparada; sccache, en máquinas vacías |
| Separar el motor de la interfaz | Solo preparar | Funciones comunes de entrega y final, C18 | Espera a una de las condiciones de la sección 4.7 |
| Sin penalización para quien usa un solo PC | Primera versión | C5, C6, fase 2 | Presupuesto por comprobar con E5 (ejemplo 25.9) |

### A.15 Recuento por estado

Las 370 filas son capacidades o matices, no 370 entregas independientes. La clasificación refleja el orden revisado: elegir por coste, ordenar grupos y admitir por cantidades exige la fase 5; la fase 2 filtra por compatibilidad y respeta el destino elegido. Las filas «Posterior» que remiten a flujos declarativos o a la fase 8 son condicionales.

| Apartado | Ya existe | En el diseño previo | Cambio de arquitectura | Primera versión | Posterior | Solo preparar | No conviene o no es viable | Total |
|---|---|---|---|---|---|---|---|---|
| A.1 | 5 | 3 | 3 | 9 | 12 | 0 | 2 | 34 |
| A.2 | 4 | 10 | 0 | 7 | 1 | 2 | 2 | 26 |
| A.3 | 0 | 0 | 0 | 5 | 22 | 1 | 5 | 33 |
| A.4 | 4 | 4 | 1 | 18 | 16 | 1 | 0 | 44 |
| A.5 | 1 | 8 | 1 | 2 | 10 | 0 | 1 | 23 |
| A.6 | 2 | 2 | 0 | 10 | 3 | 0 | 0 | 17 |
| A.7 | 0 | 4 | 0 | 3 | 13 | 0 | 1 | 21 |
| A.8 | 4 | 11 | 3 | 5 | 7 | 0 | 3 | 33 |
| A.9 | 3 | 1 | 0 | 10 | 8 | 0 | 1 | 23 |
| A.10 | 4 | 8 | 0 | 2 | 9 | 1 | 1 | 25 |
| A.11 | 7 | 4 | 1 | 5 | 12 | 0 | 2 | 31 |
| A.12 | 2 | 3 | 1 | 14 | 4 | 0 | 3 | 27 |
| A.13 | 0 | 0 | 0 | 7 | 11 | 0 | 0 | 18 |
| A.14 | 1 | 2 | 1 | 3 | 4 | 1 | 3 | 15 |
| **Total** | 37 | 60 | 11 | 100 | 132 | 6 | 24 | **370** |
| **Porcentaje** | 10,0 % | 16,2 % | 3,0 % | 27,0 % | 35,7 % | 1,6 % | 6,5 % | 100 % |

«En el diseño previo» no significa «implementado». Para presupuestar una capacidad hay que leer también su columna «Dónde» y las dependencias de la sección 27.

[Volver al índice](#indice)

---

<a id="anexo-b"></a>

## Anexo B. Correspondencia con el plan 2.2

Casi todo el contenido de 2.2 tiene un lugar en 3.1. Se retiran la sincronización continua, la pantalla de nueve pestañas y las plantillas; se aplazan Colab y el traslado del coordinador. La sección 3 explica los motivos. «§» indica el apartado de 2.2; «Secciones», las de este documento.

### B.1 Requisitos y diseño

**Se conserva**

| Contenido de 2.2 | Secciones |
|---|---|
| Apertura. Una identidad y un historial por proyecto, extendidos ahora a todo trabajo | 1.2, 7.2, 15.4 |
| Apertura. Prueba principal: un agente en el PC y otro en Linux, que compila y corrige sin traer archivos pesados. Se reparte entre las fases 2 y 4, y el cambio integrado no se propaga a los demás equipos | 10.5, 25.1, 25.3 |
| §1. Abrir proyecto, crear agente, elegir equipo y lanzar | 15.3 |
| §1. Guardar no inicia máquinas ni autoriza | 6.9 |
| §1. «Cualquier proyecto»: una receta es una lista de órdenes, y si falta un requisito se dice cuál | 4.6, 11.2 |
| §1. Máquinas por SSH separadas de los proveedores; cuentas con su entrada oficial | 5.4, 6.7, 12.5 |
| §2. «Ejecutar en», sin sustitución silenciosa; un Enter aprueba lo que se pudo mostrar | 9.3, 15.3 |
| §2. Lotes con un equipo por fila, como lanzamientos separados que no duplican los que ya arrancaron | 8.3, 14.5 |
| §2. «¿Puedo apagar mi PC?»: lo responde la orden `/ausencia` | 15.2 |
| §3. Análisis del código, repetido sobre un commit posterior | 2 |
| §3. Servir a proyectos distintos de Aether | 6.3, 17.2 |
| §3. Recetas con argumentos, plataforma, entradas y salidas | 6.3, 10.4 |
| §3 y §8. Repositorio con varios componentes: cada paso fija su carpeta (`cwd`) | 6.3 |
| §3. Cachés separadas y espacio aislado por intento | 6.2, 17.4 |
| §3. Commit base y cambios pendientes sin publicar la rama; compilar cambios sin integrar; integrar solo si la base no cambió, con los conflictos en una revisión aparte. Hacia GitHub Actions sí hay que publicar | 10.2, 17.3, 17.4 |
| §4. Equipo con identidad verificada; inventario con fecha y, ahora, el origen de cada dato | 9.1, 12.3 |
| §4. Cada CLI usa la sesión de su equipo, en una cuenta distinta de la que compila | 12.6, 16.1 |
| §4. Intención previa, recibo e «inicio incierto» | 8.6, 14.5 |
| §4. Eventos recuperados desde el último cursor; acciones sobre la máquina exacta; pedir la parada no es confirmarla | 6.5, 14.2, 14.6 |
| §4. No publicar el canal local en la red | 5.3, 12.3 |
| §5. Recompilar o probar sin crear un agente | 15.2, 17.1 |
| §5. Ejecutar, clasificar, corregir, revalidar y entregar: el error llega al agente en la fase 2 y el ciclo completo en la 7 | 17.6, 19.2 |
| §5. La corrección no puede ocultar el error; registro de cada ronda | 6.8, 6.9, 17.6 |
| §5. `JobExecutor` y `AgentHost` separados; dónde ejecutar cada operación | 6.6, 6.7, 17.3 |
| §5. Reservas, monedas sin mezclar y plazo en el proveedor | 13.4, 13.5 |
| §5. «Liberar espacio» y bytes transferidos | 10.5, 10.8 |
| §6. Reconectar (fase 3) y ceder la coordinación (fase 4) | 6.9, 14.1 |
| §6. Recuperación con un solo escritor, sin repetir acciones externas inciertas | 14.2, 14.4 |
| §6. «Puedes apagar este PC» solo cuando la otra máquina aceptó el plan | 8.6 |
| §7. Comprobar la GPU antes de enviar datos | 18.4 |

**Cambia**

| Contenido de 2.2 | Qué ocurre en 3.1 | Secciones |
|---|---|---|
| §1 y §3. Vincular un proyecto con o sin Git | No hay copias que vincular. Sin Git, Aether ofrece crear un repositorio local (pregunta P30) | 10.2, 10.3 |
| §1. Detectar, copiar configuración o personalizar | Las recetas se detectan o se escriben, y el entorno se comprueba sin instalar nada | 6.3, 11.2 |
| §1. Vista previa, órdenes exactas y simulación | La tarjeta muestra órdenes, límites, coste y datos que salen. No hay simulación aparte | 6.9, 15.3 |
| §1. Ejemplos: API sin Git; Rust y Node; visión en Colab | El primero necesita un repositorio local; el segundo cabe en las fases 2 a 5; el tercero usa una GPU alquilada en la 6 | 10.3, 17.3, 18.7 |
| §2. Preguntar, repartir según reglas o campaña en el servidor | Orden de máquinas por receta, proyecto o usuario, y una política de autonomía. La campaña es un plan entregado | 6.9, 9.2, 13.8 |
| §2. Agentes descendientes | Un agente solo pide trabajos dentro de límites delegados, vacíos por defecto. Los subagentes internos se observan, sin ser trabajos | 7.5, 19.5 |
| §2. Seis niveles de prioridad | Tres | 9.2 |
| §3. `ProjectId`, `ReplicaId` y `WorkspaceRef` | Proyecto, máquina y copia preparada | 7.2, 10.2 |
| §3. Perfiles con versión; tablas en la base existente | Petición fija en `spec.json` y archivo `runs.db` aparte | 6.2, 7.1 |
| §3. Equipo desconectado; eliminar su copia | La máquina guarda su estado y se concilia al volver. Su baja avisa de lo no recogido | 12.10, 14.2 |
| §3. Una autoridad activa por proyecto | Registro, responsable del plan y ejecutor | 4.3 |
| §4. Servicio persistente y módulos propuestos | Dos paquetes nuevos, `aether-run` y `aether-node`, que se inician bajo demanda | 4.2, 5.1 |
| §4. Contrato JSON con `grant_id` y `ownership_epoch` | El permiso viaja en la petición y no se renueva. `epoch` se aplica desde la primera versión | 6.2, 6.9 |
| §6. Traspaso en siete pasos | «Continuar allí»: el segundo agente no empieza sin el recibo del primero | 8.4, 16.4 |

**Se retira o se aplaza** (secciones 3.3 y 29.1): las nueve pestañas, las plantillas, «Mantener actualizado», «Sincronizar ahora», las tablas de copias y los manifiestos para carpetas sin Git se retiran. Colab (§7), la conversación original (§6) y el traslado del coordinador se aplazan.

### B.2 Fases

| Fase de 2.2 | Equivalente en 3.1 |
|---|---|
| P0 Riesgo técnico | Fase 0, sin Colab |
| P1 Proyecto único y selector | Fases 1 y 4, sin registro de copias |
| P2 Varios equipos | Fases 2, 3 y 4 |
| P3 Corrección automática | Fase 2 en lo básico; fase 7, completa |
| P4 Varios proveedores | GitHub Actions, fase 2; alquiler, 5; GPU, 6; Colab, 8 |
| P5 Automatización | Fases 4 y 7 |
| P6 Continuidad y P7 Campaña remota | Fase 4; el traslado del registro se aplaza |
| Primer corte útil, de P0 a P3 | Fase 2; la primera versión funcional reúne las fases 1 a 4 |

### B.3 Casos que bloquean la entrega

Son los once casos de §8. Solo cambia una parte del cuarto.

| N.º | Caso de 2.2 | Cómo se cumple en 3.1 | Secciones |
|---|---|---|---|
| 1 | Dos proyectos con el mismo nombre y varios agentes | Permisos y copias se separan por identificador; cada secreto llega solo a su paso | 7.2, 12.3 |
| 2 | Monorepo con tres módulos | Una receta por módulo, con su `cwd`; un guion las encadena | 6.3, 19 |
| 3 | CLI ausente en el PC y presente en otro equipo | «Ejecutar en» lo ofrece allí. Cambiar de máquina invalida la aprobación | 6.9, 15.3 |
| 4 | Repositorio privado, carpeta sin Git y proyecto con una sola rama | El privado viaja por SSH con permiso; la rama única no cambia. **Cambia:** sin Git hace falta un repositorio local | 10.2, 10.3 |
| 5 | Instrucciones maliciosas o cambios en CI | Leer la configuración no ejecuta nada; si cambia, hace falta otra aprobación | 6.9, 12.8 |
| 6 | Compilación de varios GiB | Las cachés se quedan en la máquina; al PC vuelven hasta 100 MB por ejecución | 6.3, 10.5 |
| 7 | Dos agentes cambian la misma línea y un equipo está desconectado | Cada resultado tiene su referencia; el conflicto se muestra antes de integrar | 10.2, 14.2 |
| 8 | Compilar la versión de otro agente | Se fija una instantánea de su carpeta; su rama no cambia | 10.2, 25.1 |
| 9 | Dos ventanas confirman a la vez, o hay un reinicio a mitad | El intento se guarda antes de enviar; un alquiler se busca por etiqueta antes de repetir | 6.2, 8.5, 14.5 |
| 10 | Linux pasa y Windows falla | Cada plataforma tiene su recibo; Aether exige los dos del mismo commit | 6.8, 17.10 |
| 11 | Presupuesto vencido a mitad | El supervisor detiene el trabajo, conserva lo parcial y no reintenta; un borrado sin confirmar mantiene la reserva | 8.6, 13.4 |

### B.4 Validación, reversión y preguntas

- **§8.** Validar el desarrollo fuera del PC: 23.1.
- **§9.** Validar los cinco CLI: 16.5, 23.7 y T16.5. Desactivar la función sin perder trabajos: 28.3. Leer como locales los registros anteriores: 7.1, porque la base actual no se migra. Rechazar un formato desconocido: 6.10.
- **§10, preguntas 1 a 3.** Rutas de lanzamiento y dependencias locales: 2.4 y 2.5.
- **§10, 4 y 5.** Desconexión y doble escritura: 8.6 y 14.5.
- **§10, 6 y 7.** Credenciales y límites de cada CLI: 12.6, 16.2 y T16.
- **§10, 8.** Qué delegar en el sistema y qué probar antes: 4.2, 20.2 y 26.3.
- **§10, 9 y 10.** Copias, perfiles y ediciones simultáneas: 6.9, 7.3 y 10.2.
- **§10, 11.** Pruebas ligadas al código exacto: 6.8 y 17.6.
- **§10, 12.** Bytes por el PC y coste del almacenamiento: 10.5, 13.7 y 24.2.
- **§10, entrega.** Viabilidad, hallazgos, primer cambio y abandono: 22.1, 24.5, 26.4 y anexo A.

[Volver al índice](#indice)

---

<a id="anexo-c"></a>

## Anexo C. Resultado de la revisión independiente

**Alcance histórico.** C.1–C.5 describen la recuperación y la revisión de 3.0. Las decisiones posteriores de 3.1 se identifican en C.6; no se atribuyen a esos revisores.

Según los tres informes recuperados, la primera redacción completa pasó por nueve revisores que no la habían escrito. Todos son agentes de IA, cada uno con un encargo distinto y con la instrucción de buscar errores, no de confirmar el diseño. No consta una aprobación humana del conjunto. La revisión fue estática: leyeron el código, abrieron páginas oficiales y simularon reglas en pequeño. Nadie compiló Aether, usó un servidor ni contrató nada.

El recuento del primer borrador fue de 130 observaciones: 6 graves, 80 importantes y 44 menores.

| Revisión | Qué buscaba | Graves | Importantes | Menores |
|---|---|---|---|---|
| Simplicidad | Sobreingeniería y piezas sin uso | 0 | 9 | 5 |
| Coherencia | Contradicciones entre secciones | 0 | 10 | 6 |
| Sistemas distribuidos | Duplicados, pérdidas, reinicios, cortes | 2 | 10 | 4 |
| Seguridad y privacidad | Límites que no se cumplen, secretos, datos | 2 | 9 | 4 |
| Dinero | Costes ocultos y topes que no lo son | 0 | 11 | 3 |
| Código actual | Regresiones y afirmaciones falsas sobre Aether | 0 | 7 | 4 |
| Cobertura y uso | Peticiones tuyas sin responder | 0 | 10 | 6 |
| Tecnologías | Productos existentes y dependencias | 0 | 5 | 8 |
| Construcción | Lo que un programador no podría implementar | 2 | 9 | 4 |

### C.1 Las seis graves y cómo comprobar las correcciones propuestas

| Problema encontrado | Corrección | Sección |
|---|---|---|
| Se podía borrar una máquina alquilada antes de guardar su recibo y sus registros | Interrumpir la subida del recibo debe impedir el borrado automático. Tras un borrado externo, buscar el recibo antes de decidir si reintentar | T6.7, T8.5, T14.3, T23.8 |
| Con el PC apagado, nada volvía a mirar un plan entregado si el responsable se reiniciaba o fallaba | Reiniciar con el PC apagado: el temporizador reactiva la conciliación; un evento repetido no lanza otro trabajo | 5, T6.5, T14.4 |
| Las frases sobre los límites de un agente eran falsas: con terminal puede leer y usar todo lo que haya en su cuenta | Separar cuentas de compilación, agentes y coordinación. Comprobar que la primera no lee sesiones ni claves de las otras. Los límites de Aether solo gobiernan sus propias vías | 12 y D26 |
| Un proyecto marcado como restringido podía llegar al proveedor de un modelo a través de un agente o del chat | Aether bloquea ambos envíos sin permiso para el proveedor del modelo. Si la cuenta de terminal puede leer los datos por otra vía, separarla antes de admitirla | 12.4, P9, T23.9 |
| Las reglas de arranque permitían dos procesos del mismo intento, o ninguno, tras un corte en un mal momento | Cortar antes y después de publicar la carpeta y el estado. Repetir la misma identidad; nunca relanzar pasos iniciados. El cerrojo libre no basta para declarar pérdida | T6.2, T8.3, T14.1, T23.8 |
| La clave SSH restringida no dejaba pasar las propias operaciones del diseño | Probar control, bloques, terminal y las dos operaciones Git sobre el repositorio permitido. Deben rechazarse toda otra orden, ruta o reenvío | 12.3, T6.5, T23.9 |

### C.2 Lo que más cambió

1. **GitHub Actions pasa de última pieza de la fase 2 a primera.** El plan anterior exigía siete unidades y un servidor antes de compilar nada fuera, cuando `ci.yml` y `release.yml` ya compilan y prueban Aether en Windows y Linux.
2. **La fase 1 queda en cuatro mejoras que sirven aunque Compute no se construya.** Los tipos comunes y la base nueva se abren en la fase 2.
3. **El primer contrato solo contiene lo que usa compilar.** Entrenamiento, series, horarios y flujos quedan como borrador hasta su unidad.
4. **En 3.0 se priorizó Hugging Face Jobs** por su prepago y corte de tiempo. **Decisión sustituida en 3.1:** se prioriza Google para medir el valor de los créditos disponibles; se mantiene Jobs como alternativa.
5. **La cola de compilaciones del PC no se toca.** La admisión por cantidades vive solo en las máquinas remotas.
6. **El motor de flujos deja de ser un hecho.** Primero, un guion que pide trabajos; el motor, solo si dos flujos reales lo necesitan.
7. **Menos piezas propias:** Git por SSH para mover código, temporizadores de systemd para los horarios y dos tablas para el dinero.
8. **El documento se divide en plan y referencia técnica.**

Estos cambios adelantan el primer resultado, pero el total estimado sube: el canal SSH, el alta de máquinas y la entrega de planes estaban calculados por debajo de su coste.

### C.3 Lo que no se aceptó, o solo en parte

| Propuesta | Decisión | Motivo |
|---|---|---|
| Reducir el plan a 15.000 palabras en un archivo aparte | Un solo archivo con dos partes; la primera es más larga que esa cifra | Pediste 30 secciones con detalle. La separación en dos partes y el resumen inicial cubren la lectura rápida |
| No crear tipos comunes hasta tener dos destinos en marcha | Se mantienen al abrir la fase 2, reducidos | Los identificadores y los registros guardados son lo más caro de cambiar después |
| Sustituir el nodo propio por `systemd-run` y el recibo actual | Se mantiene un nodo pequeño | Con el PC apagado alguien debe hacer cumplir la hora de fin, distinguir un corte de un fallo y recoger los resultados |
| Llevar Google a la fase 8 | Queda en la fase 5, con condición | Alojar agentes en una máquina alquilada es uno de tus objetivos originales y exige un disco persistente |
| Reducir la unidad de dinero a tamaño medio | Se aceptan las dos tablas, no el tamaño | Incluye el barrido de máquinas olvidadas y varios apagados independientes |
| Un campo nuevo para enviar el código sin historial | No se añade; la tarjeta avisa y la comprobación de rutas sensibles recorre todo el historial | Las pruebas de Aether necesitan el historial; otro campo complicaría cada receta |
| Añadir ya campos de aislamiento y de red | Se dice que hoy no existe nada preparado | Un campo con un solo valor posible daría una seguridad aparente |

### C.4 Lo que la revisión no puede asegurar

Ningún revisor comprobó cuánto tarda Aether en compilar fuera, si los cinco CLI conservan su sesión en un servidor, ni si los tamaños estimados son correctos. Los precios son los que recogió la redacción anterior, sin reconfirmación en el cierre. La fase 0 existe para responder a esas preguntas antes de escribir código.

### C.5 Qué se recuperó y qué se completó

El archivo más reciente que ya estaba ensamblado como borrador no incluía las últimas escrituras de las secciones. Se tomó como fuente el conjunto de archivos individuales, no ese ensamblado. La interrupción dejó distintas partes en distintas revisiones.

| Procedencia local | Uso en esta edición |
|---|---|
| `Aether_Compute_2.2.md` y `vision.md` | Antecedente y ampliación del encargo. No se sobrescribió la 2.2 |
| `plan3/doc/00.md`, `01.md`–`30.md`, `A.md`–`C.md` | Texto real del resumen, treinta secciones y anexos. Se conservaron las propuestas; se corrigieron referencias, fases y afirmaciones que no se sostenían tras la revisión |
| `T6`–`T8`, `T16`–`T20`, `T23`, `T25` | Diez referencias originales. Se conservaron los ejemplos y se ajustaron las reglas de cierre. No se presupone que sus autores hubieran concluido o validado sus cambios |
| Versión anterior de 13, sección 14 y ejemplos de datos y GPU | **T13 y T14 son ediciones nuevas** a partir de esos materiales. No se encontraron como apartados independientes dentro de la carpeta de secciones |
| `review1.md`–`review3.md`, `canon2.md` y tabla de renumeración | Criterios de la segunda revisión. Los seis casos de C.1 corresponden a distribuido 1–2, seguridad 1–2 e implementación 1–2. Se actualizaron en particular recuperación, pruebas, criterios de abandono y dependencias (14, 23, 24 y 27) y se recontó el anexo A. En 6 y 17 se distinguió la prueba del código de la prueba del binario exacto |

**Segunda lectura independiente de este cierre.** Se contrastaron los seis problemas graves con el texto reunido. Se ampliaron los casos de corte de T23, se distinguió lo que una terminal puede leer de lo que Aether puede enviar y se corrigió el ejemplo de sustitución de GPU de 25.5. Se aclaró también qué puede hacer el responsable sin el PC y qué significa que el proveedor confirme una eliminación. Fue una lectura del diseño, no una prueba en máquinas reales.

El recuento de 130 describe la revisión del primer borrador. **No es una certificación de esta edición ni equivale a 130 pruebas superadas.** Las comprobaciones históricas que se citan en la referencia no se repitieron. Los casos de C.1 son condiciones de aceptación para una futura implementación.

### C.6 Qué cambia en 3.1 y qué falta demostrar

| Decisión nueva | Qué la justifica | Evidencia que aún falta |
|---|---|---|
| Evaluar primero Google en E2; mantener E0 para Windows y Linux | Interesa usar créditos de Cloud ya disponibles antes de contratar otro servicio | Cobertura real por concepto, coste neto, tiempo y limpieza del piloto |
| Separar concesiones, topes brutos y facturación | Un saldo pendiente, el beneficio mensual y una posible promoción de 300 USD no son una sola bolsa | Vigencia, combinabilidad, moneda, exclusiones, retrasos y protección frente a cobros |
| Separar entradas y recuperación de C29 | La ruta por SSH y Cloud Storage no necesita Jobs | Copia verificable, reinicio desde un punto íntegro y ausencia de recursos duplicados |
| Conservar los identificadores de las unidades y revisar su orden | Permite comparar sin perder trabajo del borrador | Reestimar las ampliaciones de crédito, ciclo de vida y almacenamiento |

La referencia de 3.0 es el archivo `docs/Aether_Compute_3.0.md` en `34640c03701e5d04e206429e7294119a301ef65e`. En esta edición no se consultaron cuentas ni precios en línea, no se ejecutó ningún piloto y no se añadió funcionalidad. La próxima decisión es **comprobar P4 y valorar una sola prueba**, no autorizar todas las fases.

[Volver al índice](#indice)
