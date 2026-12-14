# Velocidad de compilación y pruebas

Para coordinar trabajo entre proyectos y dejar pasar pruebas puntuales sin omitir el cierre, consulta el [coordinador global](global-test-coordinator.md). Las cifras históricas siguientes no miden esa cola.

Qué se midió, qué se cambió y cuánto se ahorra. Todas las cifras son ejecuciones reales del 2026-11-23/24 en la misma
máquina (Windows 11, 12 hilos, 16 GB, `jobs = 3` en `~/.cargo/config.toml`) y en el mismo worktree recién creado,
con otros agentes abiertos pero sin otra compilación de Aether en marcha.

## Resumen

| Qué esperas | Antes | Después | Ahorro |
| --- | --- | --- | --- |
| Primera compilación de los tests en un worktree nuevo | 288 s | 149 s (con caché compartida) · 228 s (sin ella) | −48 % · −21 % |
| Recompilar los tests tras cambiar una línea | 61 s | 20 s | −67 % |
| `cargo check` tras cambiar una línea | 17,7 s | 12,8 s | −28 % |
| Primer `cargo check` del worktree | 207 s | 88 s | −57 % |
| Compilar los binarios (dev) tras los tests | 108 s | 42 s | −61 % |
| Comprobación rápida completa tras cambiar una línea (`verify.mjs quick`) | no existía | 14 s | — |

Lo que **no** cambió: ejecutar la suite (`cargo test --lib`, 4.239 tests) sigue tardando unos 220 s, y los tests de la
interfaz 7 s.

## Dónde se iba el tiempo

Compilación en frío de los tests, 288 s, según el informe `--timings` de Cargo:

| Tramo | Tiempo | Qué es |
| --- | --- | --- |
| 467 dependencias | 141 s | Se recompilaban enteras en cada worktree: cada uno tiene su propio `target`. |
| Crate propio (tests) | 145 s | Un único crate de unas 159.000 líneas; se paga siempre, entero, ante cualquier cambio. |

Otros hallazgos:

- **Los worktrees compilaban sin los ajustes rápidos.** El `src-tauri/.cargo/config.toml` con el linker rápido y la
  información de depuración reducida existía solo en el checkout principal, porque estaba excluido de git
  (`.git/info/exclude`). Cada worktree de misión usaba `link.exe` y depuración completa.
- **Unos 42 GB de `target` duplicados** en 8 worktrees (entre 4,1 y 10 GB cada uno), más 22 GB en el principal.
- **Un `cargo test` normal falla decenas de tests** en Windows: la suite crea repositorios en el directorio temporal
  y rechaza uno bajo `AppData` o dentro de otro repositorio. Cada agente perdía ciclos distinguiendo esos fallos de
  los suyos.
- Frontend: no hay empaquetado; `npm ci` 2,8 s y `npm test` 7,4 s. No es un cuello de botella.

## Qué se cambió

| Cambio | Dónde | Efecto medido |
| --- | --- | --- |
| Depuración reducida: `line-tables-only` en el crate, ninguna en dependencias | `src-tauri/Cargo.toml`, `[profile.dev]` | Junto con el linker: el crate propio pasa de 145 s a 85 s en frío, y el incremental de 61 s a 20 s. Los pánicos y backtraces conservan archivo y línea; se pierde inspeccionar variables en un depurador. |
| Linker `rust-lld` | `src-tauri/.cargo/config.toml`, ahora versionado | Ídem. Solo se aplica al compilar desde `src-tauri`: CI compila desde la raíz y no cambia de linker. |
| Caché de compilación compartida (`sccache` 0.19.0) | La usa `scripts/verify.mjs` si está instalada | Un worktree nuevo compila las dependencias en 74 s en vez de 150 s (240 aciertos de 357). |
| Un solo comando de verificación y compilación con su entorno | `scripts/verify.mjs quick\|full\|build`, `.aether/project.json` | Fija `TEMP` en una subcarpeta aislada por worktree junto al checkout (`.aether-test-temp/<worktree>`), limpia al iniciar/salir, resume tests fallidos, guarda recibo en `<git-dir>/aether-last-verify.json` y comparte `rust-lld`, `sccache` y el semáforo en `build`. |
| Semáforo de compilación entre procesos | `scripts/verify.mjs` y `crates/aether-worktrees/src/semaphore.rs` | Limita a 1 compilación/verificación concurrente por defecto con espera visible en `stderr`, sin perder `sccache`. |

### Misiones de Aether: `target` compartido automático

Al abrir un agente con `dispatch_mission`, `resolve_worktree_conflicts` o `start_agent` en un worktree enlazado,
Aether usa por defecto `<repositorio>.aether-target`, junto al checkout principal. Los worktrees del mismo
repositorio reutilizan la carpeta. El host solo cambia el entorno del agente nuevo: conserva un
`CARGO_TARGET_DIR` ya definido y no modifica `~/.cargo/config.toml`. Los arranques normales no reciben este `target`.
La detección requiere un checkout principal con su directorio `.git` local. Si queda un host de terminales de una
compilación anterior con sesiones abiertas, ciérralas antes de pedir un nuevo arranque con el `target` compartido.

El encargo recuerda qué comprobaciones usar en este repositorio: `node scripts/verify.mjs quick` durante el trabajo
y `node scripts/verify.mjs full` antes de integrar. Cargo puede hacer esperar a otro worktree mientras usa el
`target` compartido; las ejecuciones manuales sin `CARGO_TARGET_DIR` conservan el flujo de `sccache` descrito abajo.

Para priorizar `sccache`, configura `AETHER_CARGO_CACHE_MODE=sccache` antes de iniciar Aether. El host deja que Cargo elija su `target` por worktree sin inyectar `CARGO_TARGET_DIR`; no borra un valor explícito. Este modo no instala ni activa el compilador caché: configura `sccache` como se indica más abajo. Sin esa variable se mantiene el `target` compartido para misiones en worktrees enlazados.

### Prioridad de las terminales y pruebas

Las nuevas terminales de agentes arrancan con prioridad `BelowNormal` en Windows y `nice +10` (hasta 19) en Unix. En Linux también se solicita prioridad baja de E/S; su efecto depende del planificador del disco. La UI no cambia de prioridad. Para conservar la prioridad normal, inicia Aether con `AETHER_AGENT_NORMAL_PRIORITY=1`; en Windows el host de terminales fija entonces la prioridad `Normal` aunque Aether se haya iniciado con una más baja.

Al ejecutar `cargo test` mediante el shim, las pruebas reciben `RUST_TEST_THREADS=2` si no se ha elegido un valor. El shim comprueba la configuración Cargo desde el directorio de invocación y `CARGO_HOME`; no cambia el entorno del shell. Respeta el valor del proyecto, la variable heredada y `--test-threads`. Si recibe `--config`, opciones que pueden cambiar el directorio, o encuentra configuración ambigua (por ejemplo `include`), deja la elección a Cargo. No es un límite de memoria ni controla los hilos internos de un compilador. Para que los cambios de entorno surtan efecto, cierra las sesiones y reinicia el host de terminales.

### Comparación: `sccache` y un `target` compartido

Un `CARGO_TARGET_DIR` (o `build.build-dir`) común a todos los worktrees también comparte las dependencias, pero Cargo
bloquea ese directorio durante toda la compilación: dos worktrees compilando a la vez se esperan uno al otro
(«Blocking waiting for file lock on build directory»). El bloqueo fino (`-Z fine-grain-locking`) sigue siendo
inestable en Cargo 1.99. `sccache` guarda cada dependencia compilada por separado y no bloquea nada: cada worktree
conserva su `target` y los builds en paralelo no se estorban.

Límites de `sccache`, medidos aquí:

- No guarda el crate propio (se compila de forma incremental) ni los crates que enlazan (binarios, macros
  procedimentales): 87 de 452 llamadas no son cacheables.
- La clave incluye todas las variables `CARGO_*`. Con `CARGO_TARGET_DIR` en el entorno no acierta nunca (18 de 357
  en la primera prueba); usa el `target` por defecto o `--target-dir`.
- La caché ocupa 1,1 GB tras dos compilaciones completas; el máximo por defecto es 10 GB.

## Cómo usarlo

```sh
node scripts/verify.mjs quick      # mientras trabajas: comprueba tipos de los dos crates y los tests de scripts
node scripts/verify.mjs build      # compila los dos crates Rust (con rust-lld, sccache y semáforo)
node scripts/verify.mjs full       # antes de integrar: lo que ejecuta CI
node scripts/verify.mjs full -- --lib aether::dispatch   # solo los tests del módulo que tocaste
```

`aether-worktrees verify --quick|--full` y `aether-worktrees build` ejecutan lo mismo (lo leen de `.aether/project.json`), y `aether-worktrees
integrate` corre la verificación completa antes de integrar cada rama.

### Semáforo de compilación

Tanto `scripts/verify.mjs` como `aether-worktrees verify` comparten un semáforo basado en archivos de bloqueo atómicos
(`slot-0.lock` .. `slot-{N-1}.lock`) para evitar que varios agentes saturen una máquina de 16 GB compilando a la vez:

- **Variables de entorno**:
  - `AETHER_BUILD_SLOTS`: número de ranuras simultáneas (entero positivo, por defecto `1`).
  - `AETHER_BUILD_SEMAPHORE_DIR`: directorio de los bloqueos (por defecto `%LOCALAPPDATA%\aether\build-semaphore` en
    Windows —fuera de `TEMP`, ya que `verify.mjs` redirige `TEMP` por checkout— y
    `${XDG_CACHE_HOME:-$HOME/.cache}/aether/build-semaphore` en Unix).
  - `AETHER_BUILD_SEMAPHORE_HELD`: identificador de la adquisición actual. Lo propaga el dueño: no lo exportes manualmente. Si el turno ya terminó, el hijo vuelve a hacer cola; si sigue vigente, la verificación anidada no espera por sí misma.
- **Al actualizar:** deja terminar las compilaciones y reinicia los hosts con Rust y Node en la misma versión del protocolo. No mezcles verificadores antiguos con shims v2 en la misma máquina; consulta el [protocolo de turnos](aether-worktrees.md#semáforo-de-compilación-entre-procesos).
- **Espera visible y recuperación**: si todas las ranuras están ocupadas, se muestra en `stderr` quién la ocupa
  (`Esperando turno de compilación (ranura ocupada por PID <pid>, <etiqueta>)...`) y el tiempo esperado al obtenerla.
  Si el PID dueño murió o el archivo quedó corrupto (>5 s), la ranura se recupera automáticamente. `RUSTC_WRAPPER=sccache`
  se conserva intacto en ambos entornos.

**Tests por área afectada.** El proyecto es un solo crate, así que no hay «tests por crate»: el filtro es el módulo
(`-- --lib aether::dispatch`, `-- --lib tui::`). El crate nuevo `crates/aether-worktrees` sí es independiente: compila
en 6 s y su suite tarda entre 15 s y 90 s según la carga de la máquina.

**Activar `sccache` para todo Cargo** (opcional; hoy solo lo usa `verify.mjs`):

```toml
# ~/.cargo/config.toml
[build]
rustc-wrapper = "sccache"
```

No se dejó activado en global a propósito: una terminal abierta antes de instalarlo no lo tiene en su `PATH`, y con
esa línea todas sus compilaciones fallarían. Actívalo cuando no haya agentes compilando. Se desinstala con
`winget uninstall Mozilla.sccache`.

## Otros tipos de proyecto

Nada de lo anterior está atado a Rust en la herramienta: `aether-worktrees verify` y `aether-worktrees build` ejecutan los pasos `verify.quick`, `verify.full` y `build.steps`
que declare `.aether/project.json`, o los detectan por tipo de proyecto (Cargo, npm/pnpm/yarn/bun, Go, pytest, dotnet;
ver `docs/aether-worktrees.md`). Un proyecto pnpm ya comparte su almacén de paquetes entre worktrees; lo que necesita
es declarar su comprobación rápida (`pnpm run typecheck`), completa (`pnpm test`) y compilación (`pnpm run build`).

## Lo que queda sin resolver

- **El crate monolítico.** 85 s de los 149 s de un worktree nuevo, y los 20 s de cada cambio, son el crate propio.
  Partirlo en crates (por ejemplo `terminal`, `tui`, `aether`) permitiría recompilar y probar solo lo afectado. Es
  una refactorización grande y no se hizo.
- **Dos tests fallan en `main` sin ningún cambio**, así que la verificación completa no puede salir en verde:
  `aether::tests::staff_engineer_answer_goes_from_product_to_detail` y
  `aether::edit::integration_tests::advisory_a1_subdirectory_cwd_sees_parent_repo_ledger_and_live_agents_in_autonomy_status_line`.
- **La ejecución de la suite (220 s)** no se analizó test a test (`cargo-nextest` no está instalado y el informe de
  tiempos de `cargo test` es inestable).
- **Compilación release de la interfaz de escritorio anterior:** no se midió; esa interfaz fue eliminada.
- **CI** no cambia de linker ni usa caché; solo recibe el perfil de depuración reducido.
- `src-tauri/.cargo/config.toml` está versionado.
