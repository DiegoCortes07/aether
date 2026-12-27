# Reducir esperas al compilar y probar

Primero identifica **qué está esperando**: un turno del coordinador, el bloqueo del directorio `target` de Cargo, la compilación o enlazado, o la ejecución de pruebas. Son cuatro problemas distintos. Si solo cambiaste prosa y no debes compilar, usa las [comprobaciones de documentación](development.md#seleccionar-una-comprobación).

## Diagnóstico rápido

| Señal | Acción |
|---|---|
| El trabajo aparece en cola | Consulta `aether-worktrees coordinate status` o el [panel](coordinator-panel.md). Revisa perfil, solicitudes activas, memoria y disco antes de iniciar otra ejecución. |
| Cargo espera el bloqueo del directorio de salida | Comprueba si otra misión del mismo repositorio utiliza el mismo `CARGO_TARGET_DIR`. Esperar evita que dos compilaciones escriban los mismos artefactos. |
| Cada worktree recompila las dependencias | Revisa si la terminal es una misión alojada, qué `target` recibe y si existe un `RUSTC_WRAPPER` configurado. |
| El enlace es muy lento en Windows | Ejecuta el paquete principal desde `src-tauri/`. Pasar solo `--manifest-path` desde otro directorio no garantiza que Cargo lea su `.cargo/config.toml`. |
| Pruebas de Git fallan por rutas temporales | Usa los [pasos del repositorio](development.md). El ejecutor separa los temporales por copia; no los coloques dentro de otro repositorio ni bajo AppData. |
| Las pruebas tardan aunque Cargo no recompile | Separa el tiempo de compilación del de ejecución. Un enlazador distinto no acelera una prueba que espera procesos o hace operaciones Git. |

## Ajustes de la copia

[`src-tauri/.cargo/config.toml`](../src-tauri/.cargo/config.toml) selecciona `rust-lld.exe` para `x86_64-pc-windows-msvc`. El [perfil de desarrollo](../src-tauri/Cargo.toml) conserva líneas de origen para el paquete principal (`debug = "line-tables-only"`) y desactiva la información de depuración de dependencias. Reduce el trabajo de escritura y enlace a costa de información para el depurador. No es una modificación del perfil de distribución.

No fijes en el repositorio rutas personales de caché, el número de procesos de tu equipo ni un compilador externo que otros no tengan. Para comparar dos configuraciones anota el commit, plataforma, versión de Rust, perfil, filtro y si el directorio de salida ya estaba caliente. Compara por separado el primer arranque y una segunda ejecución sin cambios.

## Destino compartido o caché de compilador

- En [worktrees vinculados](../src-tauri/src/terminal/worktree_target.rs), el [host de terminales](../src-tauri/src/terminal/host.rs) puede proporcionar a una nueva misión `<repositorio>.aether-target` junto a la copia principal. Respeta un `CARGO_TARGET_DIR` explícito. No modifica la configuración global de Cargo ni el entorno de una terminal que ya estaba abierta.
- Compartir `target` permite reutilizar artefactos del mismo repositorio. También puede serializar procesos que necesitan el bloqueo de ese directorio.
- Si prefieres salidas independientes, `AETHER_CARGO_CACHE_MODE=sccache` evita que el host inyecte el destino compartido. No instala `sccache` ni borra un destino que ya hayas definido.
- [`verify.mjs`](../scripts/verify.mjs) aprovecha `sccache` fuera de Windows si lo encuentra en `PATH` y no hay `RUSTC_WRAPPER` elegido. En Windows no lo activa automáticamente: el servidor de caché puede sobrevivir al directorio temporal del ejecutor y conservar rutas que ya no existen. Se respeta un `RUSTC_WRAPPER` explícito, también en Windows. Es una decisión distinta de compartir `target`. El gestor de worktrees tiene además su propia [configuración de caché por paso](aether-worktrees.md#caché-de-compilación).

Para interpretar una medición comprueba por separado aciertos del compilador, bloqueos de Cargo y tiempo empleado por los procesos de prueba. Una medición en otra máquina no garantiza un tiempo concreto.

## Coordinación entre procesos

En Windows, `node scripts/verify.mjs full` usa **dos hilos de prueba por defecto** en los pasos de `cargo test`. Así evita que muchas pruebas con procesos Git simultáneos agoten las esperas de otras pruebas. Ejecuta la misma lista y conserva los plazos. Si ya indicaste `RUST_TEST_THREADS` o pasaste `--test-threads` al ejecutor de Rust, se respeta tu elección. No cambia la compilación, las pruebas de Node ni la configuración global.

[El coordinador](global-test-coordinator.md) decide la admisión de procesos según su perfil y recursos. [El semáforo de compilación](../crates/aether-worktrees/src/semaphore.rs) y el ejecutor de Node también reconocen `AETHER_BUILD_SEMAPHORE_DIR` y `AETHER_BUILD_SLOTS`. El mecanismo de ranuras usa una por defecto. No simules una reserva con `AETHER_BUILD_SEMAPHORE_HELD` ni elimines archivos de bloqueo mientras haya trabajos: los procesos anidados deben reconocer una reserva válida.

En terminales alojadas, los [intermediarios de comandos](../crates/aether-worktrees/src/shim.rs) pueden coordinar órdenes de herramientas conocidas. No suponen un límite de recursos impuesto por el sistema operativo. [Perfiles del coordinador](coordinator-profiles.md) · [Cómo seleccionar pruebas](focused-verification.md) · [Índice](README.md)
