# Ver, verificar e integrar worktrees y ramas, en cualquier repositorio git

`aether-worktrees` también permite [coordinar pruebas y compilaciones entre agentes](global-test-coordinator.md) con `coordinate`.

Sus comandos de worktrees indican **qué ramas y worktrees hay y cómo están
respecto de la rama base** (`status`), comprueban **si un checkout pasa su
verificación** (`verify`, rápida o completa), **compilan el proyecto** (`build`) e
**integran en la base las ramas pendientes, en orden seguro, limpiando después**
(`integrate`). No asume `main`, ni prefijos `aether/`, ni Rust: la rama base se
detecta o se configura, y los pasos de verificación y compilación salen de un archivo
del repositorio o del tipo de proyecto detectado.

`status` no escribe en Git. `verify` y `build` no cambian las referencias ni el índice por sí mismos, pero los comandos configurados pueden crear o modificar archivos locales. `integrate` simula los cambios salvo que se use `--apply`.

El comando forma parte de Aether en Windows x64 y Linux x64. Desde el wrapper npm usa `aether worktrees <comando>`; si el binario está en tu `PATH`, usa `aether-worktrees <comando>`. Para desarrollo, el crate y su implementación están en `crates/aether-worktrees` y no dependen de la interfaz TUI.

## Inicio rápido

Usa primero las consultas de solo lectura para entender qué se ejecutaría. Con el wrapper npm, usa `aether worktrees <comando>`; con el ejecutable instalado en `PATH`, usa `aether-worktrees <comando>`.

```powershell
aether worktrees status
aether worktrees verify --list
aether worktrees build --list
aether worktrees integrate --dry-run
aether worktrees --help
```

`status` muestra el checkout actual; añade `--repo <directorio>` para elegir otro. `verify --list` y `build --list` muestran los pasos configurados o detectados sin ejecutarlos. `integrate --dry-run` presenta el plan sin mutar ramas ni worktrees.

### Ejecutar verificaciones o compilación

Los comandos de `verify` y `build` se leen de `.aether/project.json` en el checkout que selecciones; si no hay configuración, se detectan según los archivos del proyecto. Ejecutarlos puede compilar y crear o cambiar artefactos locales. `--quick` selecciona el nivel rápido configurado, pero no garantiza que esté libre de compilación.

```powershell
aether worktrees verify --quick
aether worktrees verify          # nivel completo por defecto
aether worktrees build
```

### Integrar cambios: operación mutante

Revisa el plan y resuelve cualquier bloqueo antes de aplicar. `--apply` puede integrar ramas, actualizar el checkout base y eliminar worktrees y ramas ya integradas. No lo incluyas en un bloque de consulta rápida ni lo ejecutes si solo quieres inspeccionar.

Los pasos de verificación pueden modificar archivos. Antes del merge se vuelve a comprobar
que sigan en su sitio los dos commits y que no haya cambios pendientes en la candidata
ni cambios versionados en la base. Si algo cambió, se detiene la integración sin deshacer
lo que hayan escrito esos pasos.

```powershell
aether worktrees integrate --dry-run
aether worktrees integrate --apply
```

Para desarrollo, el crate está en `crates/aether-worktrees`; no necesitas compilarlo para consultar el binario ya instalado.

| Comando | Qué hace | ¿Modifica el repositorio? |
|---|---|---|
| `status [--repo <dir>] [--base <rama>] [--json]` | Lista worktrees y ramas con su estado respecto de la base. | No, ni siquiera refresca el índice. |
| `verify [--repo <dir>] [--quick \| --full] [--list] [--json]` | Ejecuta (o, con `--list`, solo muestra) los pasos de verificación del checkout. | No por sí mismo; los comandos que ejecuta pueden crear artefactos de compilación. |
| `build [--repo <dir>] [--list] [--json]` | Ejecuta (o, con `--list`, solo muestra) los pasos de compilación del checkout. | No por sí mismo; los comandos que ejecuta crean artefactos de compilación. |
| `coordinate status` / `coordinate profile` / `coordinate run` | Consulta el estado, cambia el perfil común o ejecuta un comando bajo el coordinador local. | `status` solo lee; `profile` persiste el perfil; `run` inicia el programa indicado. |
| `integrate [...]` | Muestra el plan de integración y limpieza. | No. |
| `integrate [...] --apply` | Ejecuta ese plan. | **Sí**: mueve la rama base, puede actualizar las ramas integradas y elimina worktrees y ramas ya mergeadas. |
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
| `CAMBIOS SIN COMMITEAR` | `no`, `sí (N)`, o `-` si la rama no tiene worktree. N cuenta cada archivo modificado, preparado o sin seguimiento (uno a uno, sin depender de la configuración de git del usuario) más los archivos versionados que git no mira por estar marcados `skip-worktree` o `assume-unchanged`. Es independiente del estado. |
| `NOTAS` | `merge en curso`, `rebase en curso`, `cherry-pick en curso`, `revert en curso`, `bloqueado`, `cambios ocultos (skip-worktree/assume-unchanged)`, `directorio ausente` (git lo considera *prunable*). |
| `WORKTREE` | Ruta del checkout, o `-`. |

Orden: la base, luego los worktrees, luego las ramas sin worktree; dentro de cada grupo
por estado (mergeada, adelantada, desfasada) y después por nombre. Un worktree con
`HEAD` separado aparece como `(detached <commit>)`. Durante un rebase detenido, git
separa `HEAD`: la rama sigue mostrándose unida a su worktree, con `rebase en curso`.

"Mergeada" compara commits: una rama integrada con *squash* no aparece como mergeada,
porque sus commits no están en la base.

### `status --json`

La salida estándar contiene un único documento JSON. Este ejemplo muestra una sola entrada de `entries`, la rama `carrito`:

```json
{
  "repo": "C:/demo/tienda-carrito",
  "base": {
    "branch": "trunk",
    "source": "main-worktree"
  },
  "entries": [
    {
      "ahead": 2,
      "behind": 0,
      "branch": "carrito",
      "committedAt": "2026-11-23T23:46:08-03:00",
      "detached": false,
      "dirty": true,
      "head": "01486cc72bdd61fe985a677e287330a68453960d",
      "lockReason": null,
      "locked": false,
      "operation": null,
      "prunable": false,
      "state": "ahead",
      "uncommittedChanges": 1,
      "worktree": "C:/demo/tienda-carrito"
    }
  ]
}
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
| `hiddenChanges` | Archivos versionados marcados `skip-worktree` (y presentes en disco) o `assume-unchanged`: git no muestra sus cambios. Ya están contados en `uncommittedChanges`. |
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

### `verify --list`

Muestra los pasos y de dónde salen, sin ejecutar nada. Código 0, o 1 con el mensaje
"No hay verificación configurada" si no hay pasos. Ejemplo real:

```text
Verificación completa de C:/demo/tienda (pasos detectados por el tipo de proyecto):
  1. npm test (en .)
No se ha ejecutado nada.
```

Con `--json`: `{"repo", "level", "source", "listed": true, "steps": [{"command", "cwd"}]}`.

## `integrate`

```text
aether-worktrees integrate [--repo <dir>] [--base <rama>] [--strategy merge|rebase]
                           [--verify quick|full|none] [--only <rama>]... [--all-branches]
                           [--keep] [--discard-ignored] [--dry-run | --apply] [--json]
```

**Sin `--apply` es una simulación**: muestra el plan y no cambia nada (ni una
referencia, ni el índice, ni un archivo). `--dry-run` la pide de forma explícita y no
se puede combinar con `--apply`. `--apply` es la única confirmación; no hay preguntas.

Ejemplo real de la simulación (rutas acortadas a `C:/demo`):

```text
Plan de integración de C:/demo/tienda (simulación)
Base: trunk (rama del worktree principal), en C:/demo/tienda
Estrategia: merge
Verificación: completa (pasos detectados por el tipo de proyecto del checkout de la rama base)
  1. npm test (en .)
Plan, en orden de ejecución:
 1. pagos     limpiar   ya está mergeada (0 commits por delante): se eliminan su worktree y su rama
 2. carrito   integrar  2 commits por delante
 3. buscador  integrar  1 commit por delante; la base avanzó 1 commit: antes se actualiza con merge
  - borrador  omitir    con cambios sin commitear: haz commit o guarda los cambios antes
  - trunk     omitir    es la rama base
1 rama sin worktree queda fuera del plan (añade --all-branches para incluirla).
No se ha cambiado nada. Usa --apply para ejecutar este plan.
```

Y el mismo plan ejecutado con `--apply` (salida de los tests abreviada):

```text
Integración en trunk (estrategia merge, verificación completa)
pagos: limpiada (worktree y rama eliminados)
--- carrito (C:/demo/tienda-carrito) ---
[1/1] npm test (en .)
✔ suma los precios (0.6489ms)
carrito: integrada en trunk; worktree y rama eliminados
--- buscador (C:/demo/tienda-buscador) ---
[1/1] npm test (en .)
✔ suma los precios (0.6542ms)
buscador: integrada en trunk; worktree y rama eliminados
borrador: omitida: con cambios sin commitear: haz commit o guarda los cambios antes
trunk: omitida: es la rama base
Resumen: integradas 2, limpiadas 1, omitidas 2, conflictos 0, verificaciones fallidas 0, fallos 0, no intentadas 0, avisos 0.
```

### Opciones

| Opción | Efecto | Por defecto |
|---|---|---|
| `--repo <dir>` | Cualquier directorio dentro de un checkout del repositorio. | El directorio actual. |
| `--base <rama>` | Rama base. | El mismo orden de detección que `status`. |
| `--strategy merge\|rebase` | Cómo se pone al día la rama y cómo entra en la base. | `integrate.strategy` del checkout de la base; si no, `merge`. |
| `--verify quick\|full\|none` | Verificación previa a cada integración. `none` solo si se pide. | `full` |
| `--only <rama>` | Solo esa rama; se puede repetir. Un nombre que no es una rama local es un error de uso (código 2). | Todas las del alcance. |
| `--all-branches` | Incluye las ramas locales sin worktree. | Solo ramas con worktree. |
| `--keep` | Integra, pero no elimina worktrees ni ramas. | Se limpian. |
| `--discard-ignored` | Permite eliminar un worktree con archivos ignorados fuera de los directorios regenerables; el plan lista lo que se descarta. Un repositorio anidado fuera de un directorio regenerable sigue impidiéndolo. | No se elimina. |
| `--dry-run` | La simulación, pedida de forma explícita. Con `--apply` es un error de uso (código 2). | Es el comportamiento por defecto. |
| `--apply` | Ejecuta el plan. | Simulación. |
| `--json` | Un único documento JSON en stdout. | Texto. |

### El plan

| Acción | Cuándo | Qué hace `--apply` |
|---|---|---|
| `limpiar` | La rama ya está mergeada (0 commits por delante). | Elimina su worktree y su rama. No integra nada. |
| `integrar` | Tiene commits que la base no tiene, su worktree está limpio y no hay nada en curso. | Los seis pasos de abajo. |
| `omitir` | Ver la lista siguiente. | Nada: no se toca. |

Se omite, con su motivo:

- la rama base;
- la rama del worktree principal (no se puede eliminar);
- un worktree con `HEAD` separado;
- un worktree con cambios sin commitear, versionados o sin seguimiento
  ("haz commit o guarda los cambios antes"). Se buscan sin depender de la configuración
  de git del usuario (`status.showUntrackedFiles=no` no los esconde);
- un worktree con archivos versionados marcados `skip-worktree` o `assume-unchanged`
  ("con cambios ocultos por skip-worktree/assume-unchanged: ..."): git no muestra sus
  cambios, así que cuentan como cambios sin commitear;
- un worktree con un merge, rebase, cherry-pick o revert en curso;
- un worktree bloqueado o cuyo directorio falta;
- una rama mergeada cuyo worktree tiene archivos ignorados que se perderían o un
  repositorio anidado (ver "Archivos ignorados");
- una rama mergeada cuyo worktree es el directorio desde el que se ejecuta la herramienta;
- con `--keep`, las ramas ya mergeadas (no hay nada que integrar ni se limpia nada);
- una rama sin worktree nombrada con `--only` pero sin `--all-branches`.

**Orden seguro**: primero las limpiezas (no pueden entrar en conflicto), luego las ramas
solo adelantadas, luego las desfasadas; dentro de cada grupo por fecha del último
commit (la más antigua primero) y después por nombre. Las omitidas se listan al final.

### Qué hace `--apply` con cada rama a integrar

1. **Vuelve a leer sus datos**: la base se mueve con cada integración. Si la rama ya
   quedó integrada por una anterior, solo se limpia. Si ahora tiene cambios sin
   commitear o una operación en curso, la ejecución se detiene sin tocarla.
2. **La pone al día con la base, en su propio worktree**: `git merge --no-edit <base>`
   (estrategia `merge`, solo si la base avanzó) o `git rebase <base>` (estrategia
   `rebase`). Una rama sin worktree (`--all-branches`) usa un worktree temporal bajo el
   directorio temporal del sistema. Se elimina solo si sigue en la rama prevista, está
   limpio y no contiene archivos que deban conservarse.
3. **Los conflictos nunca se resuelven**: se listan los archivos, se aborta
   (`git merge --abort` / `git rebase --abort`), se comprueba que la rama y su
   worktree quedaron como estaban y **la ejecución se detiene**.
4. **Verificación** en el worktree de la rama. Si un paso falla o agota su tiempo, la
   ejecución se detiene sin integrar. La herramienta no revierte la actualización del
   paso 2 ni los cambios que haya hecho el propio comando. También comprueba si quedaron
   archivos preparados, ocultos por marcas del índice o sin seguimiento en la candidata.
5. **Integra en la base, en el worktree de la base**: se usa el identificador del commit
   comprobado, no el nombre mutable de la rama. Con la estrategia `merge` se crea un
   commit de merge (`--no-ff`) con el mensaje de la rama; con `rebase` se usa
   `git merge --ff-only <commit>`
   (avance rápido, historia lineal). Antes comprueba que la rama no añade
   ningún archivo que ya exista, sin seguimiento o ignorado, en el worktree de la base
   (git sobrescribiría en silencio uno ignorado): si lo hay, la ejecución se detiene y
   nombra los archivos. Si el merge no se puede completar, se aborta y la base queda
   como estaba.
6. **Limpia**, salvo con `--keep`: `git worktree remove <ruta>` y `git branch -d <rama>`.
   Si no se debe (archivos ignorados que se perderían) o no se puede (una rama que git
   no considera mergeada en su *upstream*), es un **aviso** para esa rama: la
   integración se mantiene y la ejecución sigue.

### Archivos ignorados

`git worktree remove` solo se niega ante archivos sin seguimiento o modificados. Lo que
git **ignora** (`.gitignore`, `.git/info/exclude`) se borra con el directorio sin decir
nada: artefactos de compilación, pero también un `.env`, notas locales o un repositorio
anidado entero. Por eso, antes de eliminar cualquier worktree (al limpiar una rama
mergeada y al limpiar tras una integración) se lista lo ignorado:

| Lo ignorado es... | ¿Se elimina el worktree? |
|---|---|
| Contenido de un directorio regenerable, incluidos los repositorios git que haya dentro | Sí. Ese contenido se borra con él. |
| Cualquier otro archivo o directorio | **No.** El plan nombra las rutas (las primeras y cuántas más). Solo con `--discard-ignored`, que lista todo lo que se descarta. |
| Un repositorio git anidado fuera de un directorio regenerable | **Nunca**, tampoco con `--discard-ignored`. |

Directorios regenerables por defecto: `target`, `node_modules`, `dist`, `build`, `.venv`,
`venv`, `__pycache__`, `.next`, `.turbo`, `.cache`, `.pytest_cache`, `.mypy_cache`,
`.gradle` (el nombre vale a cualquier profundidad). Se amplían con
`"integrate": { "regenerable": ["out", "tools/cache"] }` en el `.aether/project.json`
**del checkout de la rama base**: un nombre vale a cualquier profundidad, una ruta con
`/` solo desde la raíz del worktree.

En el plan, una rama mergeada en ese caso pasa a `omitir`:

```text
  - done  omitir  tiene archivos ignorados que se perderían: .env, vendor/lib (repositorio anidado) (guárdalos, o usa --discard-ignored para descartarlos; un repositorio anidado no se elimina nunca)
```

Una rama que sí se integra queda `integrada`, con el aviso
`aviso: no se limpió: tiene archivos ignorados que se perderían: ...`; su worktree y su
rama se conservan y la ejecución sigue.

Dentro de un directorio regenerable no se busca nada: todo su contenido, repositorios
incluidos (los fixtures que dejan los tests bajo `target`, las dependencias git de
`node_modules`), es salida de compilación. La excepción es que el propio directorio
regenerable sea un repositorio (un clon que casualmente se llama `build`): eso sí
impide la eliminación. En los demás directorios ignorados se busca un repositorio
anidado hasta el fondo; uno demasiado grande para comprobarlo impide la eliminación
como si lo contuviera.

### Informes fieles al estado

- Si `git worktree add` falla después de crear o registrar el worktree temporal (por
  ejemplo, si falla un hook `post-checkout`), se aplican las mismas protecciones de
  limpieza. Si el hook o la verificación dejaron cambios, otra rama activa o archivos
  ignorados protegidos, el mensaje indica dónde revisarlos. No se fuerza el borrado.
- Si `git worktree remove` falla pero el worktree ya no está registrado (en Windows git
  borra los archivos y su registro, y luego falla con el directorio si otro proceso lo
  tiene como directorio actual), se informa de lo que pasó: worktree eliminado, quedó el
  directorio `<ruta>` y hay que borrarlo a mano; la rama se borra con normalidad.

### Qué detiene una ejecución

| Situación | Línea | Cómo queda todo |
|---|---|---|
| Conflicto al actualizar | `rama: conflicto: a.txt, b.txt (...)` | Rama y worktree como estaban; base sin tocar. |
| Verificación fallida | `rama: verificación fallida: <paso> (código N); ...` | No se integra. Se informa si la propia comprobación modificó la rama o la base. |
| Fallo de git o datos que cambiaron | `rama: falló: <detalle>` | El detalle dice dónde quedó cada cosa. |
| Ramas posteriores | `rama: no intentada` | Exactamente como estaban. |

Código de salida 1 en todos esos casos.

`--apply` **se niega a empezar** (código 1, nada cambia) si la rama base no está en
ningún worktree, o si ese worktree tiene una operación en curso o cambios sin commitear
en archivos versionados, incluidos los ocultos por `skip-worktree` o `assume-unchanged`.
Los archivos sin seguimiento o ignorados del worktree de la base no bloquean: no se
tocan, y si una rama añade un archivo con el mismo nombre la ejecución se detiene antes
del merge, con la base intacta (paso 5). La simulación avisa de antemano con una línea
`--apply se negará a empezar: ...`.

Si no hay verificación configurada ni detectada y no se pidió `--verify none`, el plan
lo dice y `--apply` no integra nada (`rama: no intentada: no hay verificación
configurada ...`, código 1). Las limpiezas sí se hacen: no integran nada.

### Qué configuración manda

**La del checkout de la rama base** (el worktree donde la base está en checkout). De su
`.aether/project.json` salen la estrategia, los directorios regenerables y los pasos de
verificación, o su detección por tipo de proyecto; nunca del archivo de la rama que se
integra, para que una rama no pueda rebajar su propia verificación. Los pasos **se ejecutan** en el worktree de la
rama.

La rama base se resuelve como en `status` (desde el checkout al que apunta `--repo`).
Si el archivo del checkout de esa base nombra otra `base`, es un error: indícala con
`--base`.

### Garantías

- Nunca hace `push` ni contacta con un remoto (tampoco `fetch` ni `pull`).
- Nunca usa `--force`, `git branch -D`, `reset --hard`, `clean`, `stash` ni
  `checkout -f`.
- Nunca elimina una rama que git no considera mergeada (`git branch -d` decide).
- Nunca integra ni elimina un worktree con cambios sin commitear: archivos modificados,
  preparados, sin seguimiento (uno a uno, diga lo que diga la configuración de git) u
  ocultos por `skip-worktree` / `assume-unchanged`.
- Nunca elimina un worktree con archivos ignorados fuera de los directorios regenerables,
  salvo con `--discard-ignored`; y nunca uno con un repositorio anidado fuera de ellos.
- Nunca sobrescribe un archivo sin seguimiento o ignorado del worktree de la base.
- La simulación no cambia nada; `--apply` es la única confirmación.

Lo que **sí** se pierde al eliminar un worktree, y conviene saber: el contenido ignorado
de sus directorios regenerables (compilaciones, dependencias instaladas, cachés, y los
repositorios git que haya dentro: fixtures de tests, dependencias git) y, con
`--discard-ignored`, los archivos ignorados que el plan haya listado. Un archivo
`skip-worktree` que no está en disco (lo normal en un *sparse checkout*) no cuenta como
cambio: no hay nada local que perder.

Además:

- Una parada deja intactas las ramas y worktrees que no se estaban procesando, y el
  informe dice con exactitud cómo quedó la que se estaba procesando.
- Los hooks de git se ejecutan con normalidad; nada espera una respuesta
  (`GIT_EDITOR=true`, `GIT_TERMINAL_PROMPT=0`, `GIT_MERGE_AUTOEDIT=no`).

Los tests comprueban estas garantías trazando cada comando git que emite la
herramienta (`GIT_TRACE2_EVENT`) contra una lista de comandos permitidos.

### `integrate --json`

Un único documento en stdout (con `--apply`, la salida de la verificación va a stderr):

| Campo | Valores |
|---|---|
| `applied` / `completed` | Si se ejecutó, y si terminó sin detenerse ni negarse. |
| `base` | `branch`, `source` (como en `status`), `worktree`. |
| `strategy` | `merge` o `rebase`. |
| `verify` | `level` (`quick`, `full`, `none`), `source` (`config`, `detected`, `none`), `steps`. |
| `blockers` | Motivos por los que `--apply` se niega a empezar. |
| `outOfScope` | Ramas sin worktree que quedaron fuera. |
| `entries[].action` | `cleanup`, `integrate`, `skip`. |
| `entries[].result` | Simulación: `planned`, `skipped`. Con `--apply`: `integrated`, `cleaned`, `skipped`, `conflict`, `verification-failed`, `failed`, `not-attempted`, `not-cleaned`. |
| `entries[].ignoredFiles` / `nestedRepositories` | Rutas ignoradas (fuera de directorios regenerables) y repositorios anidados que eliminar el worktree borraría. |
| `entries[].cleanup` / `cleanupDetail` | `done`, `kept` (se conserva a propósito), `blocked` (archivos ignorados o repositorio anidado), `failed` (git se negó), `none`; y su detalle. |
| `entries[]` (resto) | `branch`, `worktree`, `head`, `ahead`, `behind`, `reason`, `detail`, `conflictedFiles`, `verification` (el mismo informe que `verify --json`). |
| `summary` | Recuentos por resultado (solo con `--apply`). |

## Archivo de configuración: `.aether/project.json`

Opcional, en la raíz del checkout al que apunta `--repo` (cada worktree lee el suyo);
`integrate` usa siempre el del checkout de la rama base.
El bloque siguiente es **solo un ejemplo de sintaxis**, no la configuración de este repositorio: al copiarlo, los comandos de `verify` o `build` sí se ejecutarían en el checkout seleccionado. Revisa primero los pasos con `--list`. Todas las claves son opcionales. Un archivo mal formado es un error que nombra el
archivo y el problema (sintaxis, tipo incorrecto, clave desconocida): nunca se ignora.

```json
{
  "base": "main",
  "integrate": { "strategy": "merge", "regenerable": ["out", ".tmp"] },
  "verify": {
    "quick": [ { "run": "cargo check --lib --tests", "cwd": "src-tauri" } ],
    "full":  [ { "run": "cargo test --lib", "cwd": "src-tauri" }, { "run": ["npm", "test"] } ],
    "env": { "NOMBRE": "valor" },
    "timeoutSecs": 1800,
    "cache": true
  },
  "build": {
    "steps": [ { "run": "cargo build", "cwd": "src-tauri" } ],
    "env": { "NOMBRE": "valor" },
    "timeoutSecs": 1800,
    "cache": true
  }
}
```

### Configuración de este checkout

En este repositorio, `.aether/project.json` fija `base` en `main` y la estrategia
de integración en `merge`. Declara como regenerables `.codegraph`, `.atl`,
`src-tauri/gen` y `src-tauri/.tmp`. Para `verify`, los pasos `quick` y `full`
ejecutan respectivamente `node scripts/verify.mjs quick` y
`node scripts/verify.mjs full`; cada paso tiene un límite de 2700 segundos.
`build.steps` ejecuta `node scripts/verify.mjs release`, que genera los
ejecutables optimizados [aunque Aether esté abierto](development.md), con límite
de 1800 segundos. Esta configuración describe operaciones disponibles: no las
ejecutes como parte de una consulta de solo lectura.

| Clave | Tipo | Efecto | Por defecto |
|---|---|---|---|
| `base` | texto | Rama base del repositorio (regla 2). | Detección (reglas 3 a 7). |
| `integrate.strategy` | `"merge"` o `"rebase"` | Estrategia de `integrate` cuando no se pasa `--strategy` (se lee del checkout de la base). | `"merge"` |
| `integrate.regenerable` | lista de textos | Directorios (nombres, o rutas relativas con `/`) cuyo contenido ignorado se puede regenerar, además de los habituales: no impiden eliminar un worktree. Se rechazan las rutas absolutas y `..`. Se lee del checkout de la base. | Solo los habituales. |
| `verify.quick` | lista de pasos | Sustituye a los pasos rápidos detectados. | Detección. |
| `verify.full` | lista de pasos | Sustituye a los pasos completos detectados. | Detección. |
| `verify.env` | objeto texto → texto | Variables que se añaden al entorno de cada paso de verificación. | Ninguna. |
| `verify.timeoutSecs` | entero mayor que 0 | Tiempo máximo de cada paso de verificación. | `1800` |
| `verify.cache` | booleano | `false` impide los aceleradores de caché en `verify`. | `true` |
| `build.steps` | lista de pasos | Sustituye a los pasos de compilación detectados (`[]` significa sin pasos, no es un éxito). | Detección. |
| `build.env` | objeto texto → texto | Variables que se añaden al entorno de cada paso de compilación. | Ninguna. |
| `build.timeoutSecs` | entero mayor que 0 | Tiempo máximo de cada paso de compilación. | `1800` |
| `build.cache` | booleano | `false` impide los aceleradores de caché en `build`. | `true` |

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

| Marcador | Rápida | Completa | Compilación (`build`) |
|---|---|---|---|
| `Cargo.toml` | `cargo check --all-targets` | `cargo test` | `cargo build` |
| `package.json` | `<gestor> run typecheck` o, si no existe, `<gestor> run lint` | `<gestor> test` | `<gestor> run build` (si existe `scripts.build`) |
| `go.mod` | `go vet ./...` | `go test ./...` | `go build ./...` |
| `pyproject.toml` o `pytest.ini` | — | `python -m pytest` | — |
| `*.sln` o `*.csproj` | `dotnet build` | `dotnet test` | `dotnet build` |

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

## Semáforo de compilación entre procesos

`aether-worktrees verify`, `aether-worktrees build` (y también `scripts/verify.mjs`)
coordinan sus ejecuciones con un semáforo compartido en toda la máquina para evitar que
varios agentes o worktrees compilen a la vez y saturen la memoria.

- **Ranuras**: por defecto `1` (`slot-0.lock` .. `slot-{N-1}.lock`). Se ajusta con
  `AETHER_BUILD_SLOTS` (entero positivo).
- **Directorio**: `AETHER_BUILD_SEMAPHORE_DIR` si está definida; si no,
  `%LOCALAPPDATA%\aether\build-semaphore` en Windows (respaldo temporal
  `aether-build-semaphore`) o `${XDG_CACHE_HOME:-$HOME/.cache}/aether/build-semaphore` en
  Unix (respaldo `/tmp/aether-build-semaphore`).
- **Espera visible**: cuando todas las ranuras están ocupadas, se imprime en `stderr`
  `Esperando turno de compilación (ranura ocupada por PID <pid>, <etiqueta>)...` al
  empezar y periódicamente (~10 s), y al obtener turno
  `Turno de compilación obtenido (ranura <slot>, espera <X.X>s).`.
- **Recuperación automática**: si el PID registrado en el archivo de bloqueo ya no existe
  (proceso caído), o si el archivo está corrupto/vacío con más de 5 s de antigüedad, el
  bloqueo se limpia y se reutiliza la ranura.
- **Reentrada sin interbloqueo**: al adquirir una ranura se propaga
  un identificador opaco en `AETHER_BUILD_SEMAPHORE_HELD` a los hijos. Identifica **esa adquisición**, no solo el archivo de la ranura. Una invocación anidada (por
  ejemplo `aether-worktrees verify` ejecutando `node scripts/verify.mjs`) detecta esa
  variable y reutiliza el turno solo si la adquisición sigue vigente y el dueño sigue vivo. Un proceso en segundo plano que arranque otro build después de la liberación debe pedir un turno nuevo, aunque otro agente ya esté usando esa misma ranura.
- **Actualizaciones**: deja terminar los builds y cierra los hosts antiguos antes de cambiar de versión. Actualiza juntos `aether-worktrees` y `scripts/verify.mjs`: el protocolo v2 coordina la creación y recuperación de las ranuras mediante registros breves en `.admission-v2/`, dentro del directorio local del semáforo. No borres ese directorio mientras haya procesos activos ni configures manualmente `AETHER_BUILD_SEMAPHORE_HELD`.

### Comandos directos en una terminal de Aether

No hace falta cambiar el proyecto. Al iniciar el host, Aether busca `aether-worktrees` junto al ejecutable original de la aplicación y antepone un directorio de intermediarios (*shims*) al `PATH` de la terminal. En desarrollo, coloca ambos ejecutables juntos; sin el compañero, la terminal sigue funcionando pero no intercepta comandos. El `PATH` global no cambia.

| Ejemplo | Resultado |
|---|---|
| `cargo fmt`, `go version`, `npm --help` | Ejecutan la herramienta real sin esperar turno. |
| `cargo check`, `npm run lint`, `pnpm test`, `yarn build`, `bun run verify`, `go test`, `pytest`, `dotnet build` | Toman una ranura; si deben esperar, informan en `stderr` del PID cuando se conoce. Conservan el turno hasta que termina la herramienta. |
| `npm test` que llama a `cargo test` | El hijo hereda el turno; no espera por sí mismo. |

Los comandos no reconocidos como ligeros también toman turno. La búsqueda de la herramienta real omite los directorios de shims de Aether. En Windows se prefieren lanzadores nativos de `PATHEXT`; si solo hay un `.ps1`, se usa Windows PowerShell sin modificar su política de ejecución. En Linux, el shim libera el turno al terminar el proceso y el núcleo termina al hijo directo si muere el shim. En otros Unix, el proceso pesado conserva el PID del turno y la próxima adquisición recupera su ranura al terminar. En Windows, si se termina el shim a la fuerza también se termina su árbol de procesos; al terminar normalmente se conservan los servicios en segundo plano, como `sccache`. Una ruta absoluta, un alias de shell que no use ese `PATH`, o una herramienta distinta de las ocho anteriores no pasa por el shim. Para desactivarlo sin desactivar `verify` ni `build`, define `AETHER_DISABLE_BUILD_SHIM=1` antes de iniciar el host. Las sesiones existentes no cambian.

Usa `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar. Si necesitas filtrar pruebas, pasa el filtro al ejecutor del proyecto; en Aether, por ejemplo, `node scripts/verify.mjs full -- --lib aether::dispatch`. Consulta [Velocidad de compilación y pruebas](build-speed.md) para elegir entre `sccache` y el `target` compartido, ajustar los hilos de pruebas o recuperar la prioridad normal.

## Herramientas en el chat de AETHER

Desde el chat de AETHER (TUI `aether-tui`) se exponen las mismas operaciones sobre
cualquier proyecto permitido (bajo una raíz de trabajo o visto en sesiones), invocando
`aether-worktrees` directamente como biblioteca Rust:

### Leer Git en un worktree enlazado fuera de las raíces

Si `git` o `git_status` apunta a un worktree real fuera de las raíces guardadas,
AETHER comprueba que Git lo enlaza en ambos sentidos con un repositorio en una
raíz autorizada. Antes de leerlo pregunta una vez para esa carpeta exacta.
El sí guarda solo un permiso de lectura local de Git: no añade una raíz, no
autoriza carpetas vecinas, escritura, comandos, agentes ni acceso a GitHub. Si
el enlace deja de coincidir o la raíz pierde autorización, el permiso ya no sirve.
Las consultas de este permiso no refrescan remotos; una configuración local que
pueda ejecutar filtros o incluir otra configuración se rechaza.

### Varios proyectos con un solo sí

Pide **«Deja todo en main en los repositorios»** para [integrar el trabajo de los agentes en cada proyecto](aether-agent-integrations.md).
Este modo exige raíces de trabajo autorizadas; haber visto un repositorio en una sesión no basta.
Revisa la lista ordenada y responde por teclado. La pregunta no vence mientras siga abierta.
La cabecera muestra la tarea actual y la siguiente. El informe distingue los proyectos completos
de los parciales y los bloqueados. No hay publicación ni limpieza de ramas.

### Verificación conjunta en el chat

Con estrategia `merge` y al menos dos ramas **por integrar**, AETHER prepara los
commits en un worktree temporal junto al destino. La vista previa indica
`combinedVerification: true`. Tras la autorización, comprueba cada rama y ejecuta
**una vez** todos los pasos del nivel solicitado sobre el resultado conjunto.
El nivel predeterminado sigue siendo `full`: no se sustituye por `quick` ni se
reutiliza una prueba hecha sobre otro commit. El contador de la tarjeta indica
ramas en preparación, no pruebas aprobadas.

- **Si pasa:** vuelve a comprobar las ramas y la base, avanza el destino al
  commit verificado y aplica la política de limpieza. `rebuild` sigue siendo
  independiente y posterior. Con `keep` conserva las ramas originales sin modificarlas.
- **Si hay conflictos o falla la verificación:** no aplica ninguna rama del lote ni
  recompila. El informe identifica el conflicto o el paso fallido del conjunto.
  Un conflicto entre dos ramas puede no existir frente a la base por separado.
- **Al resolver:** «Agente pendiente» significa que aún no se ha seleccionado uno.
  La confirmación y la tarjeta de resolución muestran el agente elegido para
  esa misión. Una recomendación no lo selecciona y abrir la tarjeta con **←**
  desde el chat vacío no autoriza su ejecución.

El worktree parte de los archivos versionados: no copia dependencias locales
ignoradas. Si no puede ejecutar los pasos del proyecto, la integración se detiene.
La integración diferida utiliza la misma verificación y conserva sus propias
condiciones de autorización. Para una sola rama, `rebase`, `verify: none` explícito
y la CLI `integrate --apply` se conserva el flujo anterior.

### Integración diferida

«Cuando terminen los dos, integra las 5 ramas y recompila Aether» es una sola llamada a
`schedule_worktree_integration`: espera a quien siga trabajando, integra el lote y, si se
pidió, recompila. Tu petición la autoriza: cuando llega el momento integra sin volver a
preguntarte, salvo [en estos casos](#cuándo-te-pregunta-antes-de-integrar). Nunca hace push.

| Argumento | Qué indica |
|---|---|
| `branches` | Las ramas del lote. Vale el nombre completo o el corto: para `aether/mi-tarea-a1b2c3`, también `mi-tarea` y `a1b2c3`. |
| `missions` | Lo mismo, por id o slug de misión. Se suma a `branches`; una rama nombrada dos veces entra una vez. |
| `wait_for` | Trabajo que debe terminar antes y que no se integra. Puede ser de otro repositorio. |
| `repo`, `base` | Solo hacen falta si no se deducen de las misiones conocidas. |
| `strategy`, `verify`, `rebuild` | Como en `worktrees_integrate_apply`. `verify` es `full` si no se dice otra cosa. |
| `mode` | `preauthorized` (predeterminado en el chat): integra cuando el lote esté listo. `confirm_when_ready`: te pregunta entonces, si pediste decidir al final. Un host supervisado usa `confirm_when_ready` si no se dice otra cosa y conserva su tarjeta: la muestra al integrar, o al programar con `preauthorized`. |

- **Lo que se integra son ramas.** Da igual si su misión es de otra sesión de AETHER, si la
  detuviste o si no la lanzó AETHER.
- **Sin nombres**, entran todas las ramas con worktree que tengan algo por integrar. La
  respuesta dice cuáles quedan fuera y por qué; las que no tienen worktree hay que nombrarlas.
- **Una rama nombrada que no puede entrar** (por ejemplo, con cambios sin commitear y sin
  agente que los termine) impide programar el lote; se dicen todos los motivos a la vez. Un
  nombre que vale para varias ramas también se rechaza, con sus nombres completos.
- **La respuesta avisa** de lo que hoy impediría integrar: base con cambios, verificación sin
  configurar, conflictos previstos o falta de pasos de compilación. Es un aviso, no un rechazo.
- **Si además pides compilar en la nube**, la integración no recompila en este PC. Cuando
  termina, el modelo sigue con la compilación en la nube.

#### Cuándo da por terminado a un agente

Cada 20 segundos mira su terminal, su sesión y su worktree, también los de agentes que lanzó
otra sesión de AETHER:

| Lo que ve | Qué hace |
|---|---|
| La terminal o la sesión siguen activas, o quedan subagentes o procesos en segundo plano | Espera. |
| Te hizo una pregunta, te pidió un permiso o se cortó por un error después de programar el lote (por ejemplo, por límite de uso) | Espera y te avisa una vez. |
| 2 minutos en silencio, con cambios sin commitear o un merge a medias | Espera el commit. A los 10 minutos te avisa una vez. |
| 2 minutos en silencio y todo en su rama, o ya no hay agente | Terminó. |
| No puede leer las terminales (incluso si el host no responde tras los reintentos), o solo queda una consola activa en el worktree | Espera. A los 10 minutos te avisa una vez. |

- **Un agente en una terminal que no es de AETHER** cuenta igual, hasta 2 horas después de su
  última actividad.
- **Lo que pasó antes de tu pedido no hace esperar.** Si un agente ya había cerrado su turno con
  una pregunta o un error, la respuesta lo dice y su rama entra como está.
- **Una operación a la vez.** Si hay otra en curso en el repositorio, o una pregunta abierta en
  el chat, el lote espera su turno.
- **Lo que ya no hace falta, queda fuera.** Una rama que entretanto se integró por otra vía, o
  que acabó sin commits, sale del lote y se dice.
- **Cerrar AETHER no cancela la espera.** Mientras está cerrado no integra nada; al abrirlo
  sigue donde estaba. Con el lote se guardan en este PC las palabras de tu petición, sin las
  claves que Aether reconoce.
- **Con varias ventanas abiertas**, cada lote lo atiende la que lo programó. Si la cierras, lo
  recoge otra. Desde cualquiera puedes verlo y cancelarlo.

#### Cuándo te pregunta antes de integrar

El modelo te cuenta el motivo y te hace una sola pregunta, en la conversación que tengas
abierta: «¿La integro?». Pregunta si, después de tu petición:

- una rama cambió sin que su agente estuviera trabajando;
- un agente se cerró a medio trabajo, lleva más de dos horas con una pregunta sin responder o
  terminó con `RAMA LISTA PARA INTEGRAR: no`;
- se alcanzó un tope de gasto;
- [cerraste la petición](aether-chat-processes.md#hasta-cuándo-vale-una-petición), por ejemplo con
  «ya no hace falta» o `/reset`;
- cambiaste la rama a la que iba («mejor en develop»);
- AETHER se cerró y no había guardado ninguna petición con el lote;
- pediste decidir al final.

Un «sí» la inicia y un «no» la cancela sin tocar Git. Con cualquier otra respuesta sigue a la
espera. Si el motivo desaparece antes (por ejemplo, subes el tope), integra sin esperar tu
respuesta. Si te arrepientes de un «sí» antes de que empiece, escribe «mejor no»: te la volverá
a preguntar. Si hay varias listas, pregunta por una cada vez.

Si llegado el momento algo falla, hay conflictos o queda trabajo sin commitear y nadie que lo
termine, AETHER se detiene sin tocar Git y dice el motivo. `list_scheduled_integrations` muestra las
integraciones programadas y a quién esperan; `cancel_scheduled_integration` las cancela.

### Herramientas disponibles

| Herramienta | Tipo | Qué hace |
|---|---|---|
| `worktrees_status` | Solo lectura | Lista worktrees y ramas clasificadas frente a la base (`merged`, `ahead`, `diverged`, cambios sin commitear, notas). |
| `worktrees_integrate_plan` | Solo lectura (`dry-run`) | Calcula el plan de integración/limpieza y, con `rebuild: true`, previsualiza los pasos de `build`, sin modificar git. |
| `worktrees_integrate_apply` | Mutante (siempre con confirmación de Radar) | Ejecuta el plan aprobado en segundo plano. Si se completó y `rebuild: true`, ejecuta `build` sobre la base. No hace push ni descarta cambios sin commitear. El informe distingue ramas integradas y pendientes, y nombra las pruebas fallidas o su última salida. |
| `integrate_agent_projects` | Mutante (una confirmación para todo el plan) | Verifica en un worktree temporal incluso con una sola rama por proyecto y fusiona en `main`, en orden y en segundo plano. |
| `agent_integration_status` | Solo lectura | Consulta el avance o el último resultado del plan de este chat. |
| `schedule_worktree_integration` | Mutante (en el chat la autoriza tu petición; un host supervisado pide confirmación al programar o al integrar) | Programa la [integración diferida](#integración-diferida) de un lote de ramas. |
| `list_scheduled_integrations` | Solo lectura | Lista las integraciones diferidas, su estado y a quién esperan. |
| `cancel_scheduled_integration` | No toca Git | Cancela las que siguen en espera, por `id` o por `repo`. |
| `resolve_worktree_conflicts` | Mutante (siempre con confirmación de Radar) | Verifica en memoria que existen conflictos reales (`git merge-tree`) entre una rama y la base; tras confirmación crea un worktree aislado (`aether/resolve-<slug>-<id>`) partiendo de la rama, deja los marcadores de conflicto solo ahí y lanza un agente aislado con handoff para resolverlos y verificar sin tocar la base ni la rama original. |

Cuando una integración pedida desde el chat termina, falla o queda bloqueada,
[el modelo sigue solo](aether-chat-processes.md#cuando-algo-termina-el-modelo-sigue-solo): abre un turno
propio con el resultado y continúa con lo que pediste, sin que escribas. Si la detuviste tú con
`/stop-integrator`, no abre ninguno.

## Códigos de salida

| Código | Cuándo |
|---|---|
| 0 | Correcto. `verify` / `build`: todos los pasos pasaron (`--list`: hay pasos). `integrate`: simulación mostrada, o `--apply` hizo todo lo que no estaba omitido (un aviso de limpieza no cambia el código). |
| 1 | `verify` / `build`: un paso falló, agotó su tiempo o no hay pasos configurados. `integrate --apply`: se detuvo (conflicto, verificación fallida, fallo de git, datos que cambiaron) o se negó a empezar o a integrar. Cualquier comando: no se pudo leer el repositorio o su configuración (no es un repositorio git, la rama base no existe, `.aether/project.json` mal formado). El mensaje va a stderr. |
| 2 | Uso incorrecto: comando u opción desconocidos, valor ausente o no válido, opción repetida, `--quick` con `--full`, `--dry-run` con `--apply`, `--only` con un nombre que no es una rama local. stdout queda vacío y stderr remite a `--help`. |

## Límites conocidos

- Las ramas remotas no se listan: solo worktrees y ramas locales.
- La detección mira un nivel de subdirectorios. Un proyecto más profundo (por ejemplo
  `crates/aether-worktrees`) necesita su paso en `.aether/project.json`.
- Un espacio de trabajo con varios marcadores ejecuta un paso por cada uno; si eso
  duplica trabajo, define los pasos en la configuración.
- Al agotar el tiempo, en Windows se termina el árbol de procesos del paso; en otros
  sistemas solo el proceso directo.
- Un repositorio anidado en un directorio ignorado que no es regenerable impide eliminar
  el worktree, también con `--discard-ignored`: hay que moverlo o borrarlo a mano. Dentro
  de un directorio regenerable no impide nada y se borra con él.
- `status` y `integrate` listan cada archivo sin seguimiento: en un checkout con miles de
  ellos el recuento es alto y la lectura algo más lenta.
- La estrategia `rebase` reescribe los commits de la rama. Si la rama tiene un
  *upstream* que ya no la contiene, `git branch -d` la conserva y se informa como aviso.
- En la detección de pasos de `integrate` se usan los archivos marcadores del checkout
  de la base: un subproyecto que solo existe en la rama no se verifica hasta que esté
  en la configuración.
- La verificación de una rama sin worktree se ejecuta en un worktree temporal recién
  creado, sin cachés de compilación previas.
