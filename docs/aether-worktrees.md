# Ver el estado de los worktrees y verificar un proyecto, en cualquier repositorio git

`aether-worktrees` responde dos preguntas sin tocar el repositorio: **qué ramas y
worktrees hay y cómo están respecto de la rama base** (`status`) y **si el checkout
pasa su verificación** (`verify`, rápida o completa). No asume `main`, ni prefijos
`aether/`, ni Rust: la rama base se detecta o se configura, y los pasos de
verificación salen de un archivo del repositorio o del tipo de proyecto detectado.

Es un crate propio (`crates/aether-worktrees`, biblioteca `aether_worktrees` y
ejecutable `aether-worktrees`), independiente de `src-tauri`: su única dependencia es
`serde_json` y compila en segundos.

> `integrate` (integrar ramas en orden seguro y limpiar worktrees) **todavía no está
> documentado aquí**: llega en la siguiente fase y esta versión no lo incluye.

## Inicio rápido

Compila desde la raíz del repositorio (unos 6 s en limpio):

```sh
cargo build --manifest-path crates/aether-worktrees/Cargo.toml
```

```powershell
$cli = '.\crates\aether-worktrees\target\debug\aether-worktrees.exe'
& $cli status                      # el repositorio del directorio actual
& $cli status --repo C:\otro\repo  # cualquier otro repositorio
& $cli verify --quick              # comprobación rápida
& $cli verify                      # verificación completa
& $cli --help
```

En Unix el ejecutable es `./crates/aether-worktrees/target/debug/aether-worktrees`.

| Comando | Qué hace | ¿Modifica el repositorio? |
|---|---|---|
| `status [--repo <dir>] [--base <rama>] [--json]` | Lista worktrees y ramas con su estado respecto de la base. | No, ni siquiera refresca el índice. |
| `verify [--repo <dir>] [--quick \| --full] [--json]` | Ejecuta los pasos de verificación del checkout. | No por sí mismo; los comandos que ejecuta pueden crear artefactos de compilación. |
| `--help`, `help`, `<comando> --help` | Ayuda completa o de un comando. | No. |

`--repo` admite cualquier directorio dentro de un checkout; sin él se usa el directorio
actual. Los valores también se aceptan como `--repo=<dir>`.

## `status`

Ejemplo real: un repositorio cuya base es `trunk`, con dos worktrees enlazados y dos
ramas sin worktree (rutas acortadas a `C:/demo`):

```text
Base: trunk (rama del worktree principal)
RAMA      ESTADO      ADELANTADA  DETRÁS  CAMBIOS SIN COMMITEAR  NOTAS  WORKTREE
trunk     base                 0       0  no                     -      C:/demo/tienda
pagos     mergeada             0       1  no                     -      C:/demo/tienda-pagos
carrito   adelantada           2       0  sí (1)                 -      C:/demo/tienda-carrito
limpieza  mergeada             0       0  -                      -      -
informes  desfasada            1       1  -                      -      -
```

La primera línea nombra la rama base y dice cómo se eligió.

| Estado | Significa | En `--json` |
|---|---|---|
| `base` | Es la rama base. | `base` |
| `mergeada` | 0 commits por delante de la base: no tiene nada que integrar. | `merged` |
| `adelantada` | Tiene commits por delante y la base no se ha movido. | `ahead` |
| `desfasada` | Tiene commits por delante y la base ha avanzado (hay commits detrás). | `diverged` |

| Columna | Contenido |
|---|---|
| `ADELANTADA` / `DETRÁS` | Commits que la base no tiene / commits de la base que le faltan. |
| `CAMBIOS SIN COMMITEAR` | `no`, `sí (N)` con las N líneas de `git status --porcelain` (incluye archivos sin seguimiento), o `-` si la rama no tiene worktree. Es independiente del estado. |
| `NOTAS` | `merge en curso`, `rebase en curso`, `cherry-pick en curso`, `revert en curso`, `bloqueado`, `directorio ausente` (git lo considera *prunable*). |
| `WORKTREE` | Ruta del checkout, o `-`. |

Orden: la base, luego los worktrees, luego las ramas sin worktree; dentro de cada grupo
por estado (mergeada, adelantada, desfasada) y después por nombre. Un worktree con
`HEAD` separado aparece como `(detached <commit>)`. Durante un rebase detenido, git
separa `HEAD`: la rama sigue mostrándose unida a su worktree, con `rebase en curso`.

"Mergeada" compara commits: una rama integrada con *squash* no aparece como mergeada,
porque sus commits no están en la base.

### `status --json`

Un único documento en stdout:

```json
{"repo":"C:/demo/tienda-carrito","base":{"branch":"trunk","source":"main-worktree"},"entries":[ ... ]}
```

Cada entrada (ejemplo real de `carrito`):

```json
{"ahead":2,"behind":0,"branch":"carrito","committedAt":"2026-11-23T23:46:08-03:00","detached":false,"dirty":true,"head":"01486cc72bdd61fe985a677e287330a68453960d","lockReason":null,"locked":false,"operation":null,"prunable":false,"state":"ahead","uncommittedChanges":1,"worktree":"C:/demo/tienda-carrito"}
```

| Campo | Valores |
|---|---|
| `branch` / `detached` | Nombre corto de la rama, o `null` con `detached: true`. |
| `head` / `committedAt` | Commit al que se refieren los recuentos y su fecha de committer (ISO 8601). |
| `worktree` | Ruta del checkout o `null`. |
| `state` | `base`, `merged`, `ahead`, `diverged`. |
| `ahead` / `behind` | Recuentos respecto de la base. |
| `uncommittedChanges` / `dirty` | Número de cambios (`null` sin worktree o si falta su directorio) y si hay alguno. |
| `operation` | `merge`, `rebase`, `cherry-pick`, `revert` o `null`. |
| `locked` / `lockReason` / `prunable` | Estado del worktree según git. |
| `base.source` | `flag`, `config`, `origin-head`, `init-default-branch`, `main`, `master`, `main-worktree`. |

## Rama base

Se usa la primera regla que aplique; la primera línea de `status` dice cuál fue.

| # | Regla | Si no se cumple |
|---|---|---|
| 1 | `--base <rama>` | Error si no existe como rama local. |
| 2 | `"base"` en `.aether/project.json` | Error si no existe como rama local. |
| 3 | La rama por defecto del remoto (`refs/remotes/origin/HEAD`) | Se salta si no hay rama local con ese nombre. |
| 4 | `init.defaultBranch` de git | Se salta si esa rama no existe. |
| 5 | `main` | Se salta si no existe. |
| 6 | `master` | Se salta si no existe. |
| 7 | La rama del worktree principal (o el `HEAD` de un repositorio *bare*) | Error: indícala con `--base`. |

Una elección explícita (reglas 1 y 2) nunca se sustituye por una suposición.

## `verify`

Ejecuta los pasos en orden, sin shell, y se detiene en el primer fallo. `--full` es la
opción por defecto; `--quick` usa la lista rápida.

| Nivel | Para qué | Ejemplo típico |
|---|---|---|
| `--quick` | Saber en poco tiempo si el cambio compila o pasa el análisis estático. | `cargo check`, `tsc --noEmit`, lint |
| `--full` | La batería completa antes de integrar. | `cargo test`, `npm test` |

Ejemplo real, con pasos detectados (un `package.json` con scripts `lint` y `test`):

```text
Verificación rápida de C:/demo/tienda (pasos detectados por el tipo de proyecto)
[1/1] npm run lint (en .)

> lint
> node --check index.js


Resumen:
  OK  npm run lint (en ., 0.5 s)
```

Ejemplo real de un fallo, con pasos de `.aether/project.json` (salida de los tests
abreviada); el código de salida es 1:

```text
Verificación completa de C:/demo/tienda-carrito (pasos de .aether/project.json)
[1/3] npm run lint (en .)
> lint
> node --check index.js
[2/3] npm test (en .)
> test
> node --test
✖ el cupón descuenta (1.5474ms)
✔ suma los precios (0.7063ms)
...
Resumen:
  OK                npm run lint (en ., 0.6 s)
  FALLÓ (código 1)  npm test (en ., 0.7 s)
  NO EJECUTADO      git diff --check (en .)
```

| Línea del resumen | Significa |
|---|---|
| `OK` | El paso terminó con código 0. |
| `FALLÓ (código N)` | Terminó con otro código. `FALLÓ (sin código de salida)`: no se pudo iniciar (programa inexistente, `cwd` ausente o fuera del checkout). |
| `TIEMPO AGOTADO (N s)` | Superó el tiempo máximo y se mató el proceso. |
| `NO EJECUTADO` | Un paso anterior falló. |

Si no hay nada que ejecutar, el resultado es propio y **no es un éxito** (código 1):

```text
No hay verificación configurada (nivel: completa) en C:/demo/vacio.
No se detectó ningún tipo de proyecto con pasos para este nivel y .aether/project.json no define "verify.full".
Define los pasos en .aether/project.json; `aether-worktrees --help` muestra el formato.
```

Cómo se ejecuta cada paso:

- **Sin shell**: no hay expansión de variables, `&&`, tuberías ni redirecciones. Lo que
  necesite eso va en un script del repositorio.
- **Programa**: en Windows se busca con `PATH` y `PATHEXT`, así `npm` o `pnpm` (archivos
  `.cmd`) funcionan sin shell. Un nombre con directorio (`scripts/check`) es relativo al
  `cwd` del paso.
- **Entorno**: el heredado más `verify.env`.
- **Salida**: se muestra mientras corre. La salida estándar del paso va a stdout y la de
  error a stderr.
- **Tiempo máximo**: `verify.timeoutSecs` por paso (1800 s por defecto).

### `verify --json`

stdout lleva un único documento; la salida en vivo de los pasos pasa a stderr. Ejemplo real:

```json
{
  "level": "quick",
  "notRun": [],
  "repo": "C:/demo/tienda-carrito",
  "result": "passed",
  "source": "config",
  "steps": [
    {
      "accelerator": null,
      "command": ["npm", "run", "lint"],
      "cwd": ".",
      "durationMs": 607,
      "exitCode": 0,
      "outputTail": "> lint\n> node --check index.js",
      "status": "passed"
    }
  ]
}
```

| Campo | Valores |
|---|---|
| `result` | `passed`, `failed`, `not-configured`. |
| `source` | `config` (archivo del repositorio), `detected` (tipo de proyecto), `none`. |
| `steps[].status` | `passed`, `failed`, `timed-out`. |
| `steps[].exitCode` | Código de salida, o `null` si agotó el tiempo o no se pudo iniciar. |
| `steps[].outputTail` | Las últimas 30 líneas (4000 caracteres como máximo) de stdout y stderr juntos. |
| `steps[].accelerator` | `"RUSTC_WRAPPER=sccache"` cuando se aplicó, o `null`. |
| `notRun[]` | Pasos que no llegaron a ejecutarse (`command`, `cwd`). |

## Archivo de configuración: `.aether/project.json`

Opcional, en la raíz del checkout al que apunta `--repo` (cada worktree lee el suyo).
Todas las claves son opcionales. Un archivo mal formado es un error que nombra el
archivo y el problema (sintaxis, tipo incorrecto, clave desconocida): nunca se ignora.

```json
{
  "base": "main",
  "integrate": { "strategy": "merge" },
  "verify": {
    "quick": [ { "run": "cargo check --lib --tests", "cwd": "src-tauri" } ],
    "full":  [ { "run": "cargo test --lib", "cwd": "src-tauri" }, { "run": ["npm", "test"] } ],
    "env": { "NOMBRE": "valor" },
    "timeoutSecs": 1800,
    "cache": true
  }
}
```

| Clave | Tipo | Efecto | Por defecto |
|---|---|---|---|
| `base` | texto | Rama base del repositorio (regla 2). | Detección (reglas 3 a 7). |
| `integrate.strategy` | `"merge"` o `"rebase"` | Se valida y se guarda para `integrate`; `status` y `verify` no la usan. | `"merge"` |
| `verify.quick` | lista de pasos | Sustituye a los pasos rápidos detectados. | Detección. |
| `verify.full` | lista de pasos | Sustituye a los pasos completos detectados. | Detección. |
| `verify.env` | objeto texto → texto | Variables que se añaden al entorno de cada paso. | Ninguna. |
| `verify.timeoutSecs` | entero mayor que 0 | Tiempo máximo de cada paso. | `1800` |
| `verify.cache` | booleano | `false` impide los aceleradores de caché. | `true` |

Cada paso es un objeto:

| Clave | Tipo | Detalle |
|---|---|---|
| `run` (obligatoria) | texto o lista de textos | El texto se separa por espacios; un tramo `"entre comillas dobles"` conserva sus espacios (dentro de JSON: `\"`). No hay escapes ni expansión. La lista se usa tal cual. |
| `cwd` | texto | Directorio relativo al checkout. Se rechazan las rutas absolutas y `..`, y un enlace que salga del checkout. Sin `cwd`, la raíz. |

`quick` y `full` se sustituyen por separado: si el archivo define solo `quick`, `full`
sigue saliendo de la detección. Una lista vacía (`[]`) significa "no hay pasos": el
resultado es "no hay verificación configurada", no un éxito.

## Detección por tipo de proyecto

Cuando un nivel no está en la configuración, se buscan archivos marcadores en la raíz
del checkout **y en sus subdirectorios inmediatos** (un nivel; se ignoran los ocultos y
`node_modules`, `target`, `dist`, `build`, `vendor`, `.venv`). Cada paso corre en el
directorio de su marcador: primero la raíz y luego los subdirectorios por nombre.

| Marcador | Rápida | Completa |
|---|---|---|
| `Cargo.toml` | `cargo check --all-targets` | `cargo test` |
| `package.json` | `<gestor> run typecheck` o, si no existe, `<gestor> run lint` | `<gestor> test` |
| `go.mod` | `go vet ./...` | `go test ./...` |
| `pyproject.toml` o `pytest.ini` | — | `python -m pytest` |
| `*.sln` o `*.csproj` | `dotnet build` | `dotnet test` |

Para `package.json`:

| Regla | Detalle |
|---|---|
| Gestor | Por lockfile: `pnpm-lock.yaml` → pnpm, `yarn.lock` → yarn, `bun.lockb` o `bun.lock` → bun; sin lockfile, npm. Un subdirectorio sin lockfile propio usa el de la raíz. |
| Scripts | Solo se usan los que existen. `test` no cuenta si es el marcador de posición de npm (`no test specified`). |
| bun | La completa es `bun run test`, porque `bun test` ejecuta el runner propio de bun e ignora el script. |

Un proyecto que solo tiene pasos completos (Python, o un `package.json` sin `typecheck`
ni `lint`) no tiene verificación rápida: `--quick` lo dice en vez de pasar.

La detección es una tabla en `crates/aether-worktrees/src/detect.rs` (`RULES`): añadir
un tipo de proyecto es añadir una fila.

## Caché de compilación

Los aceleradores son otra tabla por tipo de proyecto (`ACCELERATORS` en
`src/verify.rs`). Hoy tiene una fila:

| Pasos | Condición | Efecto |
|---|---|---|
| Los que ejecutan `cargo` | `sccache` está en `PATH`, `RUSTC_WRAPPER` no está definida (ni en el entorno ni en `verify.env`) y la configuración no dice `"cache": false` | El paso corre con `RUSTC_WRAPPER=sccache` y la salida lo indica (`caché: RUSTC_WRAPPER=sccache`). |

Una `RUSTC_WRAPPER` ya definida, aunque esté vacía, se respeta.

## Códigos de salida

| Código | Cuándo |
|---|---|
| 0 | Correcto. En `verify`: todos los pasos pasaron. |
| 1 | `verify`: un paso falló, agotó su tiempo o no hay verificación configurada. Cualquier comando: no se pudo leer el repositorio o su configuración (no es un repositorio git, la rama base no existe, `.aether/project.json` mal formado). El mensaje va a stderr. |
| 2 | Uso incorrecto: comando u opción desconocidos, valor ausente, opción repetida, `--quick` con `--full`. stdout queda vacío y stderr remite a `--help`. |

## Límites conocidos

- Las ramas remotas no se listan: solo worktrees y ramas locales.
- La detección mira un nivel de subdirectorios. Un proyecto más profundo (por ejemplo
  `crates/aether-worktrees`) necesita su paso en `.aether/project.json`.
- Un espacio de trabajo con varios marcadores ejecuta un paso por cada uno; si eso
  duplica trabajo, define los pasos en la configuración.
- Al agotar el tiempo, en Windows se termina el árbol de procesos del paso; en otros
  sistemas solo el proceso directo.
- No hay opción para listar los pasos sin ejecutarlos.

## Siguiente paso

`integrate` usará estas mismas piezas (rama base, estado, verificación y
`integrate.strategy`). Su documentación se añadirá aquí cuando exista.
