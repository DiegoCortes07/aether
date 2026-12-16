# Coordinar pruebas y compilaciones en la misma máquina

Una prueba puntual puede avanzar mientras otro agente verifica un proyecto, si quedan recursos. Las verificaciones completas conservan todos sus pasos. La cola se comparte entre repositorios, worktrees y terminales del mismo usuario; no requiere un servidor.

## Primer uso

Usa una compilación de `aether-worktrees` que incluya `coordinate`. En una instalación anterior, comprueba primero `aether-worktrees coordinate --help`. Para compilar la herramienta desde Aether: `cargo build --manifest-path crates/aether-worktrees/Cargo.toml`. La ruta del binario depende de `CARGO_TARGET_DIR`.

```text
aether-worktrees coordinate status
aether-worktrees verify --quick --list
aether-worktrees verify --full --list
aether-worktrees coordinate run --light -- node --test tests/suma.test.mjs
aether-worktrees coordinate run --light -- cargo test --lib suma
aether-worktrees verify --full
```

- `verify --list` y `build --list` muestran el plan sin ejecutarlo. Aether usa la configuración del proyecto o la detección existente de su tecnología. Revisa el plan y los permisos antes de ejecutar código. [Detección, comandos e integración](aether-worktrees.md).
- `coordinate run` recibe un programa y sus argumentos, no una expresión de shell. Conserva la salida y el código de salida del proceso. Sin `--light` solicita un turno pesado. Reserva la clase ligera para pruebas de alcance y coste conocidos: un primer `cargo test` que necesita compilar todo el proyecto no es ligero.
- `coordinate profile Silencioso` limita la concurrencia a uno. También hay **Equilibrado** (predeterminado), **Rendimiento**, **Nocturno** y **Personalizado**. El perfil es común y afecta nuevas admisiones, no interrumpe tareas iniciadas. [Límites y unidades](coordinator-profiles.md).
- `coordinate status` muestra JSON con la capacidad actual, el máximo del perfil, la carga de CPU, la RAM y el disco libres, y la cola. `active` indica actividad del usuario, no una ejecución. Valores desconocidos: `null`. [Panel de Aether](coordinator-panel.md).

## Terminales y alcance

En las terminales de agentes con los lanzadores de compilación habilitados, Aether proporciona el identificador de la terminal y la ruta de su ejecutable auxiliar. Conserva una ruta explícita. Los lanzadores existentes de Cargo, npm, pnpm, Yarn, Bun, Go, pytest y dotnet pasan las operaciones costosas por la cola. La opción existente `AETHER_DISABLE_BUILD_SHIM=1` sigue disponible. Los cambios del host se aplican a terminales nuevas de la versión actualizada.

Para otros intérpretes o terminales externas, usa el prefijo voluntario `aether-worktrees coordinate run --`. Asigna un `AETHER_AGENT_ID` breve y no sensible por agente. Sin identificador se muestra el PID. En PowerShell:

```powershell
$env:AETHER_AGENT_ID = 'unidad-1'
$env:AETHER_WORKTREES_BIN = (Get-Command aether-worktrees -CommandType Application).Source
aether-worktrees coordinate run --light --replace parser -- node --test tests/parser.test.mjs
```

En Linux, por ejemplo: `AETHER_AGENT_ID=unidad-1 aether-worktrees coordinate run --light --replace parser -- pytest tests/test_parser.py`.

Una nueva solicitud con `--replace` retira **solo** una espera ligera con el mismo directorio real, agente y grupo. La solicitud sustituida sale con código 75 sin ejecutar su programa. Usa grupos exclusivos del agente. No se interrumpe trabajo en curso, ni se envían señales a procesos ajenos. Las verificaciones normales, compilaciones y cierres no se sustituyen.

Los procesos sin integración contribuyen a la carga global, pero no pueden ponerse en cola, atribuirse con certeza a un agente ni cancelarse desde aquí. Un bloqueo propio de Cargo sobre un mismo `target` puede seguir serializando pruebas ya admitidas.

## Cómo se decide el turno

El límite del perfil se calcula con muestras de CPU, memoria disponible y espacio libre del volumen de coordinación. Es una decisión de admisión, no una cuota de CPU, RAM ni ancho de banda de disco por proceso. Si no hay mediciones fiables o el equipo está saturado, se permite una tarea para no paralizar el sistema. La actividad del usuario reduce el margen.

Las ligeras cuentan con una ventaja inicial de 3 s, u 8 s con actividad observada. A los 10 s tiene prioridad la petición elegible más antigua. Una pesada no puede adelantar si todos los turnos de compilación están ocupados; entretanto una ligera puede aprovechar un hueco. No hay garantía de tiempo máximo si otra tarea no termina.

Todos los participantes deben usar el mismo directorio local de confianza (`AETHER_BUILD_SEMAPHORE_DIR`) y el mismo límite pesado (`AETHER_BUILD_SLOTS`, uno por defecto). Bajo el mismo protocolo de exclusión que el semáforo, los turnos activos cuentan como ocupados, se recuperan solicitudes de propietarios muertos y se valida la reserva heredada antes de permitir una llamada anidada. El estado no contiene la orden, sus argumentos ni variables de entorno. Un propietario antiguo puede ocupar un turno visible por PID sin participar de las prioridades.

Para que `node scripts/verify.mjs quick|full|build` entre directamente en la cola, apunta `AETHER_WORKTREES_BIN` al auxiliar actualizado. Con un perfil explícito y sin ruta se busca `aether-worktrees` en el entorno. Sin perfil explícito ni auxiliar, Node conserva el semáforo anterior. No mezcles versiones si necesitas que todos respeten el mismo límite: los clientes anteriores no consultan la nueva política.

## Pruebas por cambios y cierre

Para un proyecto que haya declarado su [mapa y contrato de pureza](focused-verification.md), desde su raíz:

```text
aether-worktrees coordinate run --light -- node /ruta/a/Aether/scripts/focus.mjs HEAD -- /ruta/absoluta/a/node --test
```

El comando añade las rutas seleccionadas a los argumentos del ejecutor. Si no puede justificar la selección, termina con 2 y pide la verificación normal; no ejecuta una orden distinta sin permiso. Una selección vacía no genera un recibo de cierre. La reutilización solo se habilita para órdenes puntuales declaradas explícitamente. Proyectos con enlaces, archivos mayores de 32 MiB, más de 256 MiB de contenido o demasiadas entradas se ejecutan sin reutilizar resultados.

`verify --full` y `build` **no consultan** la caché puntual. En la integración aprobada desde Aether se conserva el ejecutor conjunto existente: con dos o más ramas aptas para merge y un plan válido verifica el candidato combinado exacto. La cola coordina ese mismo plan. No concede aprobación, cambia la estrategia ni sustituye una comprobación completa por recibos individuales.

## Qué puedes esperar

La coordinación es una admisión local aproximada, no una reserva de recursos del sistema ni una promesa de tiempo de espera. Una tarea admitida sigue hasta terminar; cambiar el perfil afecta solicitudes nuevas y no pausa trabajos activos. Las verificaciones completas conservan todos sus pasos. Para ver límites y métricas por sistema, consulta [Perfiles](coordinator-profiles.md); el panel dentro de AETHER es solo informativo ([Panel](coordinator-panel.md)).

El modo ligero es explícito y solo conviene cuando conoces el alcance/coste del comando. Una ejecución que necesita compilar mucho no se vuelve ligera por el nombre del test. `verify --full` y `build` no usan la caché de pruebas puntuales; un recibo focalizado no reemplaza el cierre normal ni las reglas de integración.
