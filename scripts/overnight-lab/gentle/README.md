# ¿Conserva Gentle Shell el aislamiento y el control por RPC?

**Pendiente de ejecución externa.** A y B deben trabajar a la vez en dos copias
sintéticas, con perfiles distintos del mismo catálogo. Una aceptación RPC no
prueba ejecución; un perfil seleccionado tampoco prueba el modelo utilizado.

## Preparar la VM Windows desechable

Solo con autorización explícita, presupuesto y supervisión. Requiere PowerShell
7.4+, Node 22+, Gentle Shell ya operativo, cuenta de laboratorio sin datos
privados y dos perfiles sintéticos existentes `lab-a` y `lab-b`. Exige modelos y
esfuerzos distinguibles y compatibles para la raíz y el hijo de solo lectura
`gentle-ai-explore` (se pide esta delegación para probar el canal de hijos);
anota la matriz esperada del inventario del laboratorio antes de empezar. Sin
permisos ampliados, otros escritores, sincronización del portapapeles, grabación
de terminal ni registros exportados. Limita el acceso externo al proveedor
autorizado; el texto de una tarea no es una barrera de seguridad.

Referencia estática: distribución 5.5.0-1.6.0, `docs/desktop-rpc.md` y
`docs/gentle-agents-activity.md` de Gentle, y transporte `rpc.md` / `rpc-commands.md`.
No se usa la extensión de lanzamiento de Aether, ni se invoca Pi directamente.
En la consola de control, con el kit copiado fuera del proyecto:

```powershell
$ErrorActionPreference = 'Stop'
$Lab = 'C:\Lab\overnight-lab'
$PSVersionTable.PSVersion
[Environment]::OSVersion.Version
node --version
node --test "$Lab/gentle/input.test.mjs"
if ($LASTEXITCODE) { throw 'Fallo del generador' }
# Ejemplo para instalación empaquetada, con la cuenta desechable ya preparada.
$env:GENTLE_SHELL_HOME = Join-Path $HOME '.gentle-shell\agent'
$catalog = Join-Path $env:LOCALAPPDATA 'gentle-shell\config\gentle-ai\profiles.json'
function Stamp {
  $f = Get-Item -LiteralPath $catalog
  if (!$f.Length -or $f.LinkType) { throw 'Catálogo no apto' }
  "$(($f | Get-FileHash -Algorithm SHA256).Hash):$($f.LastWriteTimeUtc.Ticks)"
}
$before = Stamp
function Guard { if ((Stamp) -cne $before) { throw 'Catálogo cambiado' } }
$version = gentle-shell --isolated --version --json | ConvertFrom-Json
if ($LASTEXITCODE -or !$version.pi -or $version.home.mode -ne 'isolated' -or
    $version.home.dir -ne $env:GENTLE_SHELL_HOME) { throw 'Home o versión inesperados' }
$version.gentleShell
$version.pi
gentle-shell --help
Guard
foreach ($lane in 'A','B') {
  node "$Lab/fixture.mjs" new "C:\Lab\casos\$lane"
  if ($LASTEXITCODE) { throw 'No hay fixture nuevo' }
}
function CheckFixture($lane,$phase) {
  Push-Location "C:\Lab\casos\$lane"
  try {
    node "$Lab/fixture.mjs" check $phase
    if ($LASTEXITCODE) { throw 'Contenido incorrecto' }
  } finally { Pop-Location }
}
```

Confirma antes que el prefijo de la instalación empaquetada sea
`%LOCALAPPDATA%\gentle-shell` y que el catálogo vigilado sea el efectivo.
Otra distribución puede resolverlo en un directorio diferente. Detente si el
home no está ya aprovisionado, falta el catálogo (Gentle podría inicializarlo),
no se puede demostrar qué archivo lee el launcher o no está disponible RPC.
La ayuda del launcher no tiene por qué listar las opciones que reenvía. Ejecuta `Guard` antes y después de cada arranque,
aplicación y cierre. Contrasta además con auditoría de escritura de la VM ya
habilitada sobre el archivo y reemplazos: hash y fecha solos no descartan un
cambio transitorio. Sin auditoría, el aislamiento queda sin demostrar; ante escritura, detén
ambos sin intentar restaurar. Nunca uses `default`, borradores ni guardado.

## Elegir cómo observar las sesiones

Si el launcher admite tuberías nativas, sigue [Uso supervisado en Windows](../OBSERVAR.md) con un observador por sesión. `node gentle/line.mjs A1 get_state` genera una línea aislada con ID explícito; no inicia procesos ni responde diálogos. Mantén todas las comprobaciones del protocolo que siguen. Si eliges la vía manual, usa las cuatro consolas siguientes. No mezcles los dos métodos en una misma sesión.

## Abrir cuatro consolas adicionales

- Generadores A y B: `node C:\Lab\overnight-lab\gentle\input.mjs A` y lo mismo con
  `B`. Mantén ambos abiertos incluso en la recuperación. No lanzan procesos.
- Terminales RPC A y B: ejecuta este bloque en cada una cambiando `A` por `B`
  en la segunda. No cierres A para iniciar B.

```powershell
Set-Location -ErrorAction Stop C:\Lab\casos\A
$env:GENTLE_SHELL_HOME = Join-Path $HOME '.gentle-shell\agent'
$env:GENTLE_SHELL_INTERACTIVE_HOST = '1'
gentle-shell --isolated --mode rpc
```

En adelante escribe cada instrucción corta en el **generador** correspondiente.
Copia solo su línea JSON completa a la **entrada RPC** de la misma letra y pulsa
Enter una vez (JSONL, sin prefijo). Nunca pegues en el intérprete: comprueba que
el proceso sigue vivo. Vigila continuamente ambas salidas en la VM; no uses
redirecciones. Si la consola no preserva líneas o no permite observar el flujo,
marca transporte no demostrado y para. No registres stderr como protocolo.

## Comprobar el canal antes de encargar trabajo

1. En ambos, `get_state`: exige `response` con mismo `id`, `command`,
   `success:true`. Conserva localmente `data.sessionId` y `sessionFile` (distintos
   entre A y B); asocia cada terminal al árbol de PID en Process Explorer de la
   VM. Anota `model.provider`, `model.id`, `thinkingLevel` iniciales.
2. `get_commands`: exige `gentle:desktop` registrado como extensión antes de
   enviar `capabilities`. Si falta, **no envíes** el comando como texto al modelo.
3. Desde `capabilities`, cada control Desktop requiere **dos** respuestas, en
   cualquier orden: `response` de `prompt` con `data.disposition=handled` y
   `extension_ui_request` de `setWidget`, `widgetKey=gentle-desktop-rpc`.
   Lee el JSON de `widgetLines[0]`: `schema=gentle-shell.desktop-rpc/v1`,
   `kind=response`, `requestId=desktop-<id exterior>`, `ok=true` (excepto el
   control negativo de aislamiento que debe devolver `not_found`). No confundas
   eventos con respuestas. Exige en `data.methods` los cinco métodos de abajo
   (`apply_profile`, `get_profile_binding`, `list_subagents`, `get_subagent_thread`,
   `cancel_subagent`). Sin soporte, para: no pruebes símbolos privados.
4. Aplica `apply_profile lab-a` en A. Exige `mode=session`, `status=applied`,
   perfil correcto y evento `profile_applied`. Comprueba `get_profile_binding`
   (`kind=explicit`, `origin=session`, `profile=lab-a`) y `get_state`. B debe
   mantener su estado anterior (consulta también el enlace de B antes de aplicar A). Repite con `apply_profile lab-b` en B y vuelve
   a consultar ambos. Si el orquestador no coincide con la matriz, falla esta
   vía: no tapes la diferencia con `--model` o `--thinking`.

## Probar dos turnos, aislamiento y parada

Límite propuesto: 120 s al arrancar, 30 s por control o parada, 180 s por turno,
una tentativa por caso. Ante error, límite, confirmación inesperada o permiso,
no respondas ni reintentes: interrumpe y reconcilia. Nunca reenvíes por falta de
acuse. Para cada turno exige `started`, actividad real, resultado sin errores y
`agent_settled` (no basta `agent_end`); después `get_state` con `isStreaming=false`,
`pendingMessageCount=0`, mismo ID y modelo/esfuerzo. Distingue abortos de éxito.

1. Envía `first` a A y enseguida a B. Comprueba solapamiento temporal y guarda
   mentalmente o en la consola aislada las palabras distintas. En cada salida
   exige `extension_ui_request` → `setWidget` → `widgetKey=gentle-agents` →
   `widgetLines` de una línea JSON `schema=gentle-agents.activity/v1`. Sigue
   `tasks[].summary.id`, `agent`, `status` (activo → `completed`), progreso de
   `thread.version`, `dropped` y contadores, sin copiar contenido. Es una vista
   acotada; desaparición no equivale a fin. No sustituirla por `agents_update`.
2. Durante y después, `list_subagents`: cruza el mismo ID con `data.agents[]`,
   `model`, `modelSource`, `thinking`, `fallbackFrom` y estado real. Exige el
   hijo y la ruta de modelo esperados, sin fallback. Ausencia de evidencia no es éxito.
   Con el hijo de A aún presente, envía **en B** `get_subagent_thread ID_A`
   sustituyendo ID_A por su ID real: exige error Desktop `not_found`; confirma
   en A que el mismo control funciona. Nunca canceles un ID ajeno. Ni IDs,
   tokens, palabras ni eventos deben cruzarse. Comprueba `CheckFixture A first`
   y `CheckFixture B first` en control, sin archivos extra del agente.
3. `continued` en ambas, sin incluir la palabra. Comprueba recuerdo exacto y
   exclusivo en el mensaje final, `CheckFixture A continued` y
   `CheckFixture B continued`. Repite las lecturas de perfil y estado.
4. `block` en B. Exige diálogo `extension_ui_request` de `select` con ID y
   pregunta prevista. No envíes `extension_ui_response`. Verifica 10 s sin
   avance ni escrituras y que A sigue respondiendo a `get_state`. Envía `abort`
   a B y verifica fin interrumpido, sin elección inventada ni diálogo pendiente.
5. `tree` en A. Al ver el hijo `running`, envía **`abort` al padre**, sin
   cancelar al hijo primero. Contrasta estado terminal `cancelled` del hijo en
   actividad y lista, fin del padre, cierre de todos sus procesos descendientes
   en Process Explorer y 30 s sin reactivación ni cambios. B debe seguir intacta
   y responder. Si queda un hijo vivo, `cancel_subagent ID` solo en su dueño;
   el acuse puede seguir diciendo `running`. Exige transición real y conserva
   el fallo de propagación. Si terminó solo antes del aborto, no hay prueba.
   Este caso cubre padre + hijo, no garantiza árboles de mayor profundidad.

## Reiniciar sin duplicar

Solo si todo quedó quieto, deja B abierta y cierra A con EOF (Ctrl+Z, Enter
si lo admite la consola); comprueba salida del árbol y `Guard`. En control ejecuta
`node "$Lab/fixture.mjs" new C:\Lab\casos\R` y exige salida 0. Reutiliza el generador A,
pero abre otra terminal RPC como A en `C:\Lab\casos\R`. Repite los controles iniciales,
aplica `lab-a`, completa `first`, verifica `CheckFixture R first` y anota el nuevo
ID y archivo con `get_state`. Envía `continued`, corta la terminal RPC antes del resultado y
marca la operación «incierta». No asumas que cerrar mata al agente. Comprueba
PID y descendientes hasta su salida; si persisten o no puedes atribuirlos,
aísla la VM y detente. No abras otro escritor. Si la versión instalada admite `--session`
por ruta y el archivo exacto de esa sesión existe, desde el mismo directorio:

```powershell
Set-Location -ErrorAction Stop C:\Lab\casos\R
$env:GENTLE_SHELL_HOME = Join-Path $HOME '.gentle-shell\agent'
$env:GENTLE_SHELL_INTERACTIVE_HOST = '1'
$file = Read-Host 'Ruta local sessionFile anotada antes del corte'
if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw 'Sin sesión' }
gentle-shell --isolated --mode rpc --session "$file"
```

Antes de cualquier tarea repite `get_state`, `get_commands`, `capabilities`,
`get_profile_binding`, `list_subagents`, `Guard` y comprueba los efectos con
`CheckFixture R continued` (fallo esperado si no llegó a escribir). No vuelvas
a aplicar el perfil. Contrasta ID exacto, ruta, modelo, esfuerzo, hijos y cola.
Archivo correcto no prueba turno liquidado: sin desenlace inequívoco y recuerdo
observado, conserva «incierta», sin reenvío ni promoción. Si no se puede reabrir
por identidad exacta, recuperación no demostrada. Cierra procesos ociosos con EOF
(Ctrl+Z, Enter si lo admite la consola); comprueba salida del árbol y `Guard`.

## Entregar solo conclusiones

Por caso: versiones, hora UTC, duración, alias de sesión/hijo, configuración
esperada frente a efectiva, secuencia de estados, resultado de controles y
fixture, auditoría, límites y veredicto (observado / fallo / incierto). Sin
rutas, IDs reales, palabras, credenciales, diálogo, argumentos, hilos ni trazas.
Si RPC completo cumple y la alternativa T3 del plan pierde fidelidad, descártala;
si no, documenta la brecha sin implementar ni promover nada.
