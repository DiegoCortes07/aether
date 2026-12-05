# Registro de mantenimiento

Una entrada por unidad de trabajo del brief de mantenimiento, con este formato: cambios, archivos, verificación, métricas antes/después, decisiones y riesgos, y lo que queda pendiente. Las cifras de partida están en [maintenance-baseline.md](maintenance-baseline.md).

## WU-00 — Línea base

**Cambios**
- Medición del estado del repositorio sin tocar código.
- Instalado `cargo-nextest` 0.9.152 como herramienta (`cargo install cargo-nextest --locked`, 506 s). No es una dependencia del proyecto.

**Archivos**
- `docs/perf/maintenance-baseline.md`: comandos, métricas, los 20 archivos más grandes, los 50 tests más lentos, los 24 warnings y los riesgos.
- `docs/perf/maintenance-log.md`: este registro.

**Verificación**
- `cargo check --manifest-path src-tauri/Cargo.toml --message-format short`: verde con 24 warnings (51 s). La segunda ejecución dio los mismos 24 (47 s).
- `node scripts/verify.mjs full`: rojo, con 5.401 tests que pasan y 3 que fallan, en 618 s. Ningún archivo cambió, así que los tres fallos son de la base `db6d0c6`: uno ambiental por la longitud de la ruta temporal y dos intermitentes bajo carga. El detalle está en la línea base.
- `cargo test --manifest-path crates/aether-worktrees/Cargo.toml`: verde, 123 pasan y 1 ignorado.
- `npm test`: verde, 126 pasan y 3 omitidos.
- `cargo nextest run --no-fail-fast`, dos veces: 5.510 tests en cada una. La primera dio 11 fallos en 689 s y la segunda 4 en 610 s, todos de la base.
- No se añadieron ni eliminaron tests.

**Métricas antes/después**
- No aplica: es la medida de partida.

**Decisiones y riesgos**
- El brief vive sin rastrear en el checkout principal (`docs/agent-maintenance-brief.md`). No se copió a esta rama.
- Los scratch de raíz (`compile2.log`, `LatMon.Report.*`) solo existen sin rastrear en el checkout principal. Ninguno está en git, y no se tocaron porque el encargo pide conservar los cambios locales de ese checkout.
- El gate de PR en Linux no se midió, porque haría falta consultar GitHub Actions.
- Varias cifras del brief no coinciden con lo medido (archivos, documentos, `tiny_http`, dobles de test). Valen las de la línea base.
- Dos tests de `tui` fallan siempre bajo nextest y pasan con `cargo test`. Hay que resolverlo antes de llevar nextest al gate (WU-16).

**Pendiente / siguiente unidad**
- Esperar confirmación para seguir con WU-01 (licencia) y WU-02 (warnings).
