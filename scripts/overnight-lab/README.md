# Laboratorio de iteración nocturna

**Material de ensayo, no un modo de ejecución de Aether.** Preparado, no validado. No lo ejecutes en el PC de desarrollo ni en un checkout de Aether. Ningún ejemplo autoriza transferencias, uso de cuentas o gasto de cuota.

## Caso común para los cuatro ejecutores

Un *fixture* es un caso de prueba aislado con un resultado conocido. Cada ejecución usa una carpeta nueva y un identificador aleatorio distinto. Así se detecta si una sesión devuelve la respuesta de otra.

En la máquina externa autorizada, coloca una copia revisada de `overnight-lab` fuera de Git. Usa un volumen local y una carpeta de casos vacía, separada del kit. Ejemplo en Windows, PowerShell 7.4+ y Node.js 22 o posterior:

```powershell
$Lab = 'C:\Lab\overnight-lab'
$CaseDir = 'C:\Lab\casos\A' # Debe existir el directorio padre, no A.
node "$Lab/fixture.mjs" new $CaseDir
if ($LASTEXITCODE -ne 0) { throw 'Caso no creado' }
Set-Location -LiteralPath $CaseDir
```

1. Anota la huella `new sha256:…` fuera del caso. Solo debe existir `token.txt`. Si el CLI necesita un repositorio, inicializa **solo este directorio desechable**, sin remotos ni credenciales Git, con `git init`. No omitas los controles de confianza del proveedor.
2. Primer turno: pide leer `token.txt` y crear `answer.txt` con ese valor, sin otros cambios. Incluye una palabra sintética única para recordar, distinta del identificador y nunca escrita en el caso. Cuando se confirme el fin del trabajo, ejecuta `node "$Lab/fixture.mjs" check first` desde el caso en otra consola.
3. Continuación: sin volver a dar la palabra, solicita al **mismo ID** que la recuerde en su respuesta y cree `again.txt` con el valor de `token.txt`. Ejecuta `node "$Lab/fixture.mjs" check continued`. Compara la palabra con la original sin publicarla.
4. Las tres huellas deben coincidir. El comprobador exige una línea por archivo (UTF-8 sin BOM, LF, CRLF o sin salto final), sin otros archivos o carpetas excepto el directorio `.git`. Ante una discrepancia, conserva el caso y registra el incidente; no edites la respuesta. Si se usó Git, inspecciona también su estado y configuración: el comprobador no entra en `.git`.

`check` no modifica archivos. Código de salida `0` significa que los archivos de esa etapa tienen el contenido esperado entre sí; `1` indica error. Una coincidencia **no prueba** que el agente sea quien dice ser, que haya usado el perfil correcto ni que haya terminado. Para eso hacen falta los eventos del protocolo y la observación independiente del sistema.
