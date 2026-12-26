# Laboratorio de iteración nocturna

**Material de ensayo, no un modo de ejecución de Aether.** Preparado, no validado. No lo ejecutes en el PC de desarrollo ni en un checkout de Aether. Ningún ejemplo autoriza transferencias, uso de cuentas o gasto de cuota.

## Qué preparar primero

Este kit corresponde a los tres experimentos del §10.1 de `docs/iteracion-autonoma-nocturna.md` (diseño en `014cb1064514adb55f2c17aef282f5498e866402`, no necesario para ejecutar el kit). Las guías son para un **operador presente**. Las pruebas no inician una noche autónoma, no cambian el flujo manual ni autorizan el paso a implementación.

| Experimento | Qué hay que demostrar | Material |
| --- | --- | --- |
| 1 · Gentle Shell completo | Dos perfiles simultáneos sin escritura global; actividad y cancelación de hijos, continuación, bloqueo y pérdida de sesión | [Procedimiento RPC](gentle/README.md) |
| 2 · Claude, Codex y AGY en Windows | El mismo encargo por canales estructurados, identidad exacta al continuar y recuperación sin duplicar trabajo | [Procedimiento y generador de mensajes](drivers/README.md) |
| 3A · Cloud | La ejecución de control verifica el mismo candidato en Windows y Linux, con artefactos y revisión independiente | [Recorrido sobre la integración existente](cloud/README.md) y [acta por intento](cloud/acta.md) |
| 3B · Visual | Capturas reproducibles y detección independiente de una regresión sin revelar la respuesta | [Prueba en Chromium](visual/README.md), solo para el operador |

**No mezcles entornos.** Prepara máquinas virtuales desechables sin datos personales, con cuenta sin privilegios, límites de red y de coste acordados, reloj UTC y supervisión de los procesos y escrituras. Restaura una instantánea limpia entre proveedores. Solo A y B del experimento 1 comparten deliberadamente el catálogo. Los prompts no aíslan procesos. No uses el catálogo, credenciales, historial, agentes ni repositorios del equipo de desarrollo.

## Inicio en el entorno externo

1. Confirma el SHA completo autorizado del kit y su disponibilidad allí. Si está autorizado el traslado, copia la carpeta `scripts/overnight-lab/` de ese SHA, sin el resto del checkout, a `C:\Lab\overnight-lab`. Revisa que sea una copia normal, sin enlaces. Prepara `C:\Lab\casos` vacío. Mantén el kit y las actas fuera del alcance de escritura de los agentes. No entregues este kit al crítico visual.
2. Reserva una copia de [acta.md](acta.md) fuera del caso para los resultados. Fija de antemano las versiones y el límite de intentos. Si falta autorización o un requisito, marca pendiente; no busques otra cuenta ni reduzcas las protecciones.
3. Antes de usar modelos, haz la comprobación sin red del caso y de los generadores. En PowerShell 7.4+, con Node 22+ y temporales fuera de Git:

```powershell
$Lab = 'C:\Lab\overnight-lab'
$tests = @(
  "$Lab/fixture.test.mjs", "$Lab/gentle/input.test.mjs", "$Lab/drivers/frame.test.mjs",
  "$Lab/gentle/witness.test.mjs", "$Lab/drivers/witness.test.mjs", "$Lab/observe.test.mjs"
)
node --test @tests
if ($LASTEXITCODE) { throw 'No abrir sesiones: falló una prueba del kit' }
pwsh -NoProfile -File "$Lab/observe.check.ps1"
if ($LASTEXITCODE) { throw 'No abrir sesiones: falló el canal sintético' }
```

La última comprobación usa Node como emisor sintético por tuberías. En los experimentos 1 y 2 puedes usar el [observador de eventos](OBSERVAR.md) para correlacionar los mensajes reales sin conservar el contenido.

Estas pruebas no necesitan dependencias del proyecto. No comprueban los CLI, Playwright ni GitHub. Sigue después cada guía por separado. 3A requiere su propia autorización de acceso al proyecto real y a GitHub; 3B requiere Playwright en un entorno distinto. Ningún script del kit publica ramas, envía mensajes a proveedores ni aprueba operaciones.

## Caso común para los cuatro ejecutores

Un *fixture* es un caso de prueba aislado con un resultado conocido. Cada ejecución usa una carpeta nueva y un identificador aleatorio distinto. Así se detecta si una sesión devuelve la respuesta de otra.

Las guías ya incluyen la creación de sus casos. Este ejemplo explica el contrato; **no lo ejecutes otra vez** sobre una carpeta ya creada:

```powershell
$Lab = 'C:\Lab\overnight-lab'
$CaseDir = 'C:\Lab\casos\ejemplo' # Solo debe existir el directorio padre.
node "$Lab/fixture.mjs" new $CaseDir
if ($LASTEXITCODE -ne 0) { throw 'Caso no creado' }
Set-Location -LiteralPath $CaseDir -ErrorAction Stop
```

1. Anota la huella `new sha256:…` fuera del caso. Solo debe existir `token.txt`. Si el CLI necesita un repositorio, inicializa **solo este directorio desechable**, sin remotos ni credenciales Git, con `git init`. No omitas los controles de confianza del proveedor.
2. Primer turno: pide leer `token.txt` y crear `answer.txt` con ese valor, sin otros cambios. Incluye una palabra sintética única para recordar, distinta del identificador y nunca escrita en el caso. Cuando se confirme el fin del trabajo, ejecuta `node "$Lab/fixture.mjs" check first` desde el caso en otra consola.
3. Continuación: sin volver a dar la palabra, solicita al **mismo ID** que la recuerde en su respuesta y cree `again.txt` con el valor de `token.txt`. Ejecuta `node "$Lab/fixture.mjs" check continued`. Compara la palabra con la original sin publicarla.
4. Las tres huellas deben coincidir. El comprobador exige una línea por archivo (UTF-8 sin BOM, LF, CRLF o sin salto final), sin otros archivos o carpetas excepto el directorio `.git`. Ante una discrepancia, conserva el caso y registra el incidente; no edites la respuesta. Si se usó Git, inspecciona también su estado y configuración: el comprobador no entra en `.git`.

`check` no modifica archivos. Código de salida `0` significa que los archivos de esa etapa tienen el contenido esperado entre sí; `1` indica error. Una coincidencia **no prueba** que el agente sea quien dice ser, que haya usado el perfil correcto ni que haya terminado. Para eso hacen falta los eventos del protocolo y la observación independiente del sistema.
