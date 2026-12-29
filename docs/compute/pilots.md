# Qué falta comprobar antes de usar Compute

**No hay aún una validación externa de esta implementación.** Esta guía distingue código disponible, pruebas por ejecutar y operaciones sin activar. Un recibo aislado de Linux o un paquete recuperado no bastan para integrar. Vuelve al [manual de Compute](README.md) para las órdenes.

## Primer paso: comprobar el candidato en otra máquina

El PC donde se desarrolla Aether no es un ejecutor de pruebas. Hace falta un destino autorizado, el commit exacto disponible allí y permiso específico para el traslado. Sigue el [procedimiento del repositorio](../development.md#validación-en-otra-máquina). No envíes material ni abras sesiones para descubrir si tienes permiso.

- **Identidad.** Registra el SHA completo de la rama entregada y, si ya se preparó una integración aislada, el del candidato que conserva lo que había en `develop`. Si son diferentes, el primero no valida al segundo. No sustituyas commits ausentes por la punta de otra rama.
- **Entorno externo.** Windows x64 y Linux x64, historial Git completo, Node 24, dependencias del repositorio y Rust 1.93.0 solo en el flujo de Compute. El objetivo Linux del flujo de entrega es compatible con glibc 2.35. El nodo Linux requiere además [cuenta y cachés preparadas](node-setup.md).
- **Pruebas y binarios.** En cada copia autorizada y limpia: instalación bloqueada por el fichero de dependencias (`npm ci --ignore-scripts` en Compute), `node scripts/verify.mjs full` y `node scripts/verify.mjs release`. El perfil interno de Compute usa `AETHER_COMPUTE_CHECKS=1` solo para esas dos invocaciones, no como configuración global. Ejecuta ambas aunque fallen pruebas; conservar binarios no convierte la suite en correcta.
- **Diagnóstico.** Si necesitas aislar un fallo, la [suite del controlador](../../.github/aether-compute/runner.test.mjs) se ejecuta con `node --test .github/aether-compute/runner.test.mjs`. Los contratos están en `cargo test --locked --manifest-path crates/aether-run/Cargo.toml`. En Linux, el supervisor tiene su propio `cargo test --locked --manifest-path crates/aether-node/Cargo.toml`. Las comprobaciones focalizadas no sustituyen la suite ni el build final.
- **Resultado por plataforma.** Anota identidad del código y del controlador, versiones, tiempos, fallos exactos, cobertura no comprobada, nombres, tamaños y SHA-256 de los cinco archivos. Distingue inspección de cabecera de ejecución del smoke. Vuelve a comprobar todo si cambia el candidato. No actualices ramas ni publiques sin autorización independiente.

Los pasos siguientes son **pilotos separados**, no consecuencias de descargar o validar esta rama.

## Pilotos y permisos pendientes

| Piloto | Qué se quiere saber | Qué falta autorizar y observar |
|---|---|---|
| E0 · GitHub | ¿Devuelve resultados completos por sistema? | Commit ya publicado, controlador protegido, repositorio privado, cuenta, cuota y bloqueo efectivo de cargos. Comparar el [flujo nuevo](validation.md) con la referencia disponible, sin publicar. Recuperar los archivos y verificar huellas. Los flujos anteriores no se lanzan automáticamente. |
| E1 · Agentes | ¿Conserva su identidad y funciona sin el PC? | Cuenta dedicada de confianza, sesión y modelo concretos para una tarea inocua de Codex. Probar la pérdida de conexión y el regreso. Hecho una vez con Codex ([registro](pilot-google.md)); faltan los demás agentes y apagar el PC a mitad del trabajo. |
| E2 · VM manual | ¿Compila el mismo commit fuera del PC? | VM Linux y ventana autorizadas; empezar por una pasada en frío. Medir tiempos, RAM y disco y comparar con E0. Repetir en caliente y con un cambio solo en otra ventana aprobada. |
| E3 · Uso real | ¿Qué falta al trabajar lejos del PC? | Dos semanas de uso voluntario con anotaciones. No hay vigilancia permanente ni avisos externos activados. |
| E4 · Gestión de Google | ¿Funcionan cortes independientes y contabilidad real? | **No activado.** Preparación local y proveedor simulado. La prueba de aprovisionamiento, apagado y facturación requiere un permiso y un presupuesto propios. |
| E5 · PC | ¿Cuál es el punto de partida de recursos y terminales? | Solo existen [observaciones pasivas](measurements.md). Cualquier medición activa o compilación local requiere autorización específica. No se sustituyen mediciones por estimaciones. |

## Antigravity alojado: alternativa para E1, no activada

El operador informó que, desde la CLI 1.6.0, `agy --remote-agent` inicia un agente alojado y `agy agentview --remote-agent` permite observarlo incluso si el PC estuvo apagado. También señaló compatibilidad con Ultra. **No se verificaron el contrato de la CLI, la cobertura del plan, los cargos ni la continuidad.** Estos nombres identifican la propuesta; no son pasos para ejecutar al registrar un equipo.

Esto podría sustituir el servidor dedicado **para el agente**, no la validación de Windows y Linux. Es un destino distinto de la [VM Linux con Codex](continuity.md), del observador local de Antigravity y de [Aether Cloud Integration](../cloud-integration.md). No hereda permisos de ninguno, no se activa al agotar cuota y no autoriza una publicación.

Antes de decidir si se integra:

1. **Contrato sin cuenta.** Identificar, en documentación o ayuda suministrada por el operador, la versión exacta, los campos de inicio, la salida estructurada por ID y las operaciones de observar, detener y recuperar. Si la vista solo es interactiva, tratarla como vista humana, no como una API estable.
2. **Permiso y coste.** Aclarar qué archivos, historial, instrucciones y servicios recibiría el proveedor; si requiere instalar una aplicación, publicar una rama o darle escritura en el repositorio. Mantener el envío bloqueado si no se puede acotar. Un plan de suscripción no demuestra cuota disponible ni gasto máximo.
3. **Prueba aparte y autorizada.** Con una tarea inocua y sin secretos, identificar una única ejecución, desconectar el cliente y volver por el mismo ID. Probar también respuesta perdida, petición de permiso, cancelación y cuota agotada. Una búsqueda vacía no justifica otro envío; esperar e informar, sin cambiar de cuenta.
4. **Retorno.** Exigir la base exacta y revisar los cambios en una copia aislada antes de ofrecerlos. Una vista que diga «terminado» no demuestra qué commit cambió ni sustituye las pruebas de las dos plataformas.

## Qué probar ante cortes

Usa material desechable en el entorno autorizado. No provoques pérdidas de datos ni cortes en cuentas de uso habitual. Conserva las diferencias observadas: estas son **expectativas**, no resultados ya obtenidos.

| Corte o cambio | Comportamiento que hay que demostrar |
|---|---|
| Se pierde la respuesta de Actions o de `start` | Una única intención, sin reenvío automático. Consultar solo la identidad original. Un resultado ambiguo sigue incierto. Para el piloto SSH completo, repetir la matriz de `start` 100 veces. |
| Dos ventanas recogen, actualizan o intentan cerrar el mismo trabajo de Actions | Solo una cambia el intento a la vez; una cancelación no espera una descarga larga. Tras un corte se puede consultar de nuevo sin reenviar el trabajo. |
| El equipo ya no responde al vencer el permiso | [Declarar la pérdida](lost-contact.md) no libera capacidad. Un recibo posterior invalida la tarjeta anterior. Si se comprobó la parada por otra vía, el cierre explícito solo queda como incompleto, sin sustituir el trabajo. |
| Falta una de las diez copias o cambia un byte después del cierre | La [entrega con archivos](delivery.md) se detiene. El resumen histórico no se reescribe. Comprueba también una recogida posterior al cierre. |
| Falta espacio en el nodo, o se conserva una salida demasiado grande | [Consultar el intento terminado](storage.md) no recorre el proyecto ni borra salidas. Distinguir disco desconocido, conservación de la copia de trabajo y validez de un archivo recuperado. |
| Se interrumpe un paquete Git o una descarga | Bloques y ficheros completos se vuelven a comprobar. Un byte distinto, una ruta reservada en Windows o un enlace no deben llegar al proyecto. [Entrada](incoming.md) · [Cuarentena](quarantine.md) · [Archivos](local-files.md). |
| Se apaga el PC o se suspende la VM | El límite sigue contando en el supervisor. Matarlo no debe dejar procesos de trabajo. Sin el recibo y las comprobaciones de unidad no se anuncia éxito. [Control](control.md) · [Nodo](node.md). |
| Se cancela durante la admisión o desde otra ventana | La intención de parada prevalece. Una respuesta perdida no libera la plaza por sí sola. Revisar también [misiones](missions.md) y [propiedad](ownership.md). |
| Cambia la clave SSH, el registro, el estado persistente o el reloj | El cliente no adopta silenciosamente otra identidad ni renueva el permiso anterior. Distinguir reinicio y cambio del disco de estado. [Canal](ssh.md) · [Puerta de entrada](gate.md). |
| Se pide `/llevar comprobar` sin confirmar el encargo | El mensaje enviado al nodo no lleva el resumen, el historial ni una aprobación. No se crea un turno. Cambiar el perfil o el permiso obliga a revisar la propuesta. |
| Codex comunica cuota agotada | No continuar ni cambiar de cuenta. Un aviso no es un recibo. Para rescatar un parcial se necesita [suspensión confirmada](continuity.md#si-se-agota-la-cuota), una oferta distinta y otra autorización. |
| Falla o se duplica una simulación | La reserva no se duplica; no se cuenta crédito pendiente. `/gasto recovery` no toca recursos reales. [Gasto](spending.md). |

## Alcance de la implementación frente al diseño 3.1

- **C1–C8.** [Actions](actions.md), [historial](history.md), [contrato](contract.md), [tarjetas](chat.md), diagnóstico y entrega. También hay cambios de [protección del puente](bridge.md), propiedad de misiones y resguardo de integración. No se da por validada la compatibilidad de hosts entre compilaciones ni se convierte una orden de integración en un permiso de publicación.
- **C9–C16.** Supervisor, [instalador de un archivo](vm-installer.md) y [distribución manual](node-distribution.md), [registro](machines.md), autorización por proyecto, Git y recepción de resultados. La selección es explícita con las órdenes; [desde el chat](ask.md) Aether elige una cuenta libre. No aprovisiona ni reemplaza equipos. No se promete una cola distribuida de varios usuarios, limpieza remota automática, compatibilidad con cualquier entorno ni ejecución de recetas arbitrarias.
- **C17.** No se publican ramas temporales. Una [instantánea privada](snapshot.md) no es un commit ya publicado para Actions.
- **C18–C26.** Codex, Claude, Antigravity y Gentle Shell en un turno sin pantalla, eventos, revisión al volver, resultado y [continuación](continuity.md). No es una terminal remota general, migración de sesión, ejecución programada, avisos externos ni supervisión autónoma de planes con el PC apagado.
- **C27–C31.** Contratos, reservas y simulaciones; [preparación de Google](google.md) sin contratación, apagado ni cargos automáticos. No se activan otros proveedores.
- **C32–C43.** Sin nuevos entrenamientos GPU, almacenes ni motor general de flujos. Se conservan los flujos preexistentes.

## Referencia para investigar un resultado

| Ruta | Dónde seguir |
|---|---|
| Compilación | [Selección de commit](source.md) · [Entorno y recibos](validation.md) · [Comparación de fallos](diagnosis.md) · [Aviso a la misión](author.md) · [Resumen externo](delivery.md) |
| Equipo Linux | [Alta](equipos.md) · [Preparación manual](manual-setup.md) · [Distribución](node-distribution.md) · [Sonda previa](readiness.md) · [Selección](placement.md) · [Progreso](progress.md) |
| Recuperación | [Paquete saliente](pack.md) · [Binarios del nodo](transfers.md) · [Compilaciones pendientes](build-absence.md) · [Transferencias pendientes](transfer-absence.md) |
| Agente | [Cuenta dedicada](agent.md) · [Actividad](agent-events.md) · [Avisos](notices.md) · [Sellado](agent-result.md) · [Contrato del paquete](bundle.md) · [Descarga y parche](results.md) |
