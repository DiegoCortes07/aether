# Trabajar en el repositorio

Para ejecutar la aplicación consulta [los requisitos e instrucciones de compilación](installation.md#desde-el-repositorio). Esta página describe **qué validar, qué puede modificar cada comando y cómo se prepara la distribución**. Los ejemplos sin otro directorio parten de la raíz de la copia de Aether.

## Validación en otra máquina

Para un commit individual, consulta [Aether Compute](compute/README.md) y sus [comprobaciones externas pendientes](compute/pilots.md). El flujo manual necesita un commit ya publicado; un cambio solo local requiere una entrega autorizada por separado. `/compilar entrega` resume evidencia: no avanza ramas.

Para coordinar varias ramas con GitHub Actions, consulta el [piloto de Aether Cloud Integration](cloud-integration.md). Preparar el perfil no activa el proyecto ni autoriza publicar código.

**En el PC de trabajo se edita y se revisa el diff. Las pruebas y la compilación se hacen en otra máquina.** Esta es la [regla para los agentes del repositorio](../AGENTS.md), no un bloqueo de los comandos. También se aplica a las pruebas filtradas y a `quick`, que puede compilar dependencias. No inicies una integración local que ejecute esos pasos.

1. **Prepara la entrega.** Revisa `git status --short --branch` y `git diff --check`. Identifica cada rama y su commit completo con `git rev-parse HEAD` en su copia. Los cambios sin commit no están en ese identificador.
2. **Entrega el código exacto.** Elige qué ramas incluir y facilita los commits al agente externo por un medio autorizado. Una rama local no aparece en otra máquina por compartir su nombre. Si intervienen varios agentes, asigna uno solo para actualizar `develop`.
3. **Recibe el resultado.** Comprueba que el commit final coincide con el probado y compilado. Si falta una plataforma, hay fallos o no se pudo actualizar la rama, la entrega sigue pendiente. No se publica una versión ni se modifica `main`.

### Encargo para copiar al agente externo

Sustituye los campos entre corchetes. Si no autorizas una actualización remota, pide el resultado en la copia externa sin hacer push.

```text
Trabaja en tu máquina externa, no en mi PC. Repositorio: [copia autorizada].
Incluye [ramas y SHA completos]. Destino: develop. Permisos: [operaciones autorizadas].
Comprueba que tienes esos commits. Si falta alguno, detente e identifícalo.
Prepara un candidato aislado que conserve el historial de develop si ya existe.
Si no existe, parte de la base acordada [SHA base] e incluye los cambios pedidos.

En un entorno limpio, instala las dependencias con npm ci. Desde la raíz ejecuta:
  node scripts/verify.mjs full
  node scripts/verify.mjs release
Valida Windows x64 y Linux x64 en los entornos disponibles. Si falta alguno, indícalo.
Corrige los fallos, añade las pruebas de regresión necesarias y haz commit de los arreglos.
Si cambiaste el código, repite ambos pasos sobre el mismo commit final.
No omitas pruebas para obtener un resultado verde ni uses cuentas reales sin permiso.

Solo si todo pasa, deja develop en ese commit, sin sobrescribir trabajo ajeno.
Si develop avanzó, incorpora los cambios y valida de nuevo. No toques main.
No hagas push sin autorización expresa, ni publiques paquetes o versiones.
Devuelve el SHA final, resultados por plataforma, fallos y correcciones, pruebas omitidas,
ubicación de los binarios y estado real de develop (local en tu máquina o publicada).
```

El paso `full` ejecuta las pruebas de Rust del paquete principal, `aether-worktrees`, `aether-desktop` y las pruebas de scripts. `release` compila los cinco ejecutables optimizados sin publicarlos. Los comandos de las secciones siguientes sirven de referencia para el entorno de validación, no de lista de tareas para el PC local.

## Mapa de trabajo

| Área | Punto de entrada |
|---|---|
| Programa principal y auxiliares | [`src-tauri/Cargo.toml`](../src-tauri/Cargo.toml), [`src-tauri/src/bin/`](../src-tauri/src/bin/) y [`src-tauri/src/lib.rs`](../src-tauri/src/lib.rs) |
| Gestor de Git, integración y coordinador | [`crates/aether-worktrees/`](../crates/aether-worktrees/) tiene su propio manifiesto, archivo de bloqueo, binario y pruebas. |
| Lanzador y paquetes de plataforma | [`npm/aether/`](../npm/aether/), [Windows](../npm/aether-win32-x64/) y [Linux](../npm/aether-linux-x64/) |
| Dependencias de los scripts | [`package.json`](../package.json) y [`package-lock.json`](../package-lock.json). Usa `npm ci` para una instalación reproducible; reemplaza el `node_modules` de la copia. |
| Integraciones y pruebas de scripts | [`scripts/`](../scripts/): lanzador, empaquetado, diagnóstico, comparadores, fixtures, perfiles y verificación. |
| Configuración propia de Aether | [`.aether/project.json`](../.aether/project.json) selecciona la base Git, la estrategia de integración y los pasos locales. No es la configuración personal del chat. |
| Compilación continua y distribución | [CI](../.github/workflows/ci.yml) y [release](../.github/workflows/release.yml) son flujos distintos. |

Los módulos internos, procesos y almacenes se describen en [arquitectura](ARCHITECTURE.md). Los recursos de uso local que [Git ignora](../.gitignore), como prototipos en `design/`, informes, notas de investigación e índices, no forman parte de la instalación ni son instrucciones para compilar.

## Seleccionar una comprobación

**En el PC local**, limita la revisión a Git. No ejecutes pruebas de scripts ni el nivel `quick`:

```sh
git diff --check
```

En la máquina externa, `npm test` ejecuta el grupo de ocho archivos de pruebas de Node definido por el paquete raíz: [runner de Cloud](cloud-runner.md), extensión de perfiles, verificador, comparación, captura de fixtures, navegador de pruebas, lanzador npm y selección de pruebas. No significa «todas las pruebas Rust» ni «cada archivo `*.test.*` del repositorio». Para una comprobación aún más concreta puedes ejecutar, por ejemplo, `node --test scripts/npm-wrapper.test.mjs`.

En la máquina de validación, elige **una** de las dos entradas de cada fila. No hay que ejecutar ambas. El gestor `aether-worktrees` debe corresponder al esquema de la copia. Si solo tienes el paquete npm, el prefijo equivalente es `aether worktrees`.

| Propósito | A través del gestor | Paso configurado en este proyecto |
|---|---|---|
| Iterar | `aether-worktrees verify --quick` | `node scripts/verify.mjs quick` |
| Probar los tres paquetes Rust y los scripts | `aether-worktrees verify --full` | `node scripts/verify.mjs full` |
| Generar los binarios optimizados | `aether-worktrees build` | `node scripts/verify.mjs release` |
| Generar binarios de desarrollo | — | `node scripts/verify.mjs build` |

- **Antes de ejecutar**: `aether-worktrees verify --list` y `aether-worktrees build --list` muestran pasos sin correrlos. Comprueba siempre la configuración de un repositorio nuevo: sus comandos ejecutan código local.
- **Rápida**: `cargo check --lib --tests` desde `src-tauri/`, `cargo check --manifest-path crates/aether-worktrees/Cargo.toml --all-targets` desde la raíz y el grupo de pruebas Node. Cargo puede compilar dependencias y ejecutar scripts de construcción.
- **Completa**: pruebas Rust del paquete principal desde `src-tauri/`, pruebas de `aether-worktrees` y `aether-desktop` y `npm test`. El ejecutor puede detenerse en el primer paso fallido: no cuentes los restantes como aprobados. Las pruebas ignoradas, incluida la evaluación que consume cuentas reales, no se activan por defecto.
- **Compilación**: `release` genera los cinco ejecutables optimizados y es lo que hace «recompila» desde el chat; `build` compila ambos paquetes en perfil de desarrollo. Ninguna publica, crea los paquetes npm ni sustituye las pruebas.
- **Con Aether abierto** (Windows no deja sobrescribir un `.exe` en uso): `release` aparta el que esté corriendo como `….exe.old-…`, deja una copia en su sitio y compila encima. La sesión abierta sigue con la versión anterior: ciérrala y vuelve a abrirla para usar la nueva. La siguiente compilación borra lo apartado que ya no se use.

La configuración del repositorio limita a 2.700 segundos los pasos de verificación y a 1.800 los de compilación cuando se ejecutan a través del gestor. No confundas esos límites con el tiempo estimado del trabajo.

### Acotar un fallo

```sh
node scripts/verify.mjs full -- --lib aether::dispatch
```

El filtro posterior a `--` se pasa a la ejecución Rust del **paquete principal**. No es una certificación completa ni filtra automáticamente el segundo crate o Node. Para mapas que relacionan cambios con pruebas consulta [verificación focalizada](focused-verification.md). La ruta más corta depende del cambio:

| Si cambias… | Contrasta con… |
|---|---|
| Un nombre o argumento | El registro, el analizador, la ayuda en pantalla, el lanzador si aplica y la [referencia de comandos](aether-tui-commands.md) |
| Un adaptador | Datos sintéticos del proveedor, casos de falta de cobertura y tabla de [adaptadores](adapters.md) |
| Conversaciones o entrega de trabajo | Persistencia, reanudación, privacidad, ejemplos de [handoff](aether-handoffs.md) y [continuidad](portable-conversation.md) |
| Empaquetado | El manifiesto raíz del lanzador, ambos destinos, las versiones y las comprobaciones locales de paquete |
| Solo documentación | Enlaces relativos y anclas, sintaxis frente al código, ejemplos pegables, cercos, tablas, `git diff --check` y contratos de texto de la sección siguiente |

### Entorno, recibos y fallos comunes

[`verify.mjs`](../scripts/verify.mjs) elige directorios de trabajo y asigna `TEMP`, `TMP` y `TMPDIR` a una carpeta hermana de la copia, bajo `.aether-test-temp/`. En Windows evita crear repositorios de prueba bajo AppData o dentro de otro repositorio. Por eso `cargo test` ejecutado desde un directorio arbitrario no siempre reproduce el mismo contexto.

El ejecutor puede escribir `aether-last-verify.json` en el directorio Git de la copia. Describe la revisión, nivel, estado del árbol, resultado, pruebas fallidas y si la ejecución fue completa. Un cambio de HEAD, un árbol con cambios, un filtro o un nivel rápido no acreditan una verificación completa de la revisión actual. No edites el recibo a mano.

| Síntoma | Qué comprobar |
|---|---|
| El gestor rechaza una clave como `build` | Comprueba qué ejecutable resolvió el shell y compara su ayuda con el [esquema de la copia](../crates/aether-worktrees/src/config.rs). No borres claves para ocultar la diferencia. |
| Cargo parece esperar o el equipo se queda sin memoria | Revisa [el coordinador](global-test-coordinator.md), [su perfil](coordinator-profiles.md) y [las cachés](build-speed.md) antes de abrir otra ejecución. |
| Un ejemplo pasa localmente pero no en CI | Registra sistema, versión de herramientas, directorio, variables no sensibles y filtro. Comprueba finales de línea, directorios temporales, rutas y disponibilidad de Zsh. |
| `npm test` no encuentra una dependencia | Verifica el directorio actual y el archivo de bloqueo. Instala dependencias solo si está permitido. No confundas ese fallo con un problema del proveedor de chat. |

## Documentos que también son entradas del programa

No retires estos archivos solo porque estén en `docs/`:

| Recurso | Quién lo utiliza |
|---|---|
| [Plantilla de hooks](claude-code-hooks.json) y [ejemplo de barra](claude-statusline.json) | [Setup](../src-tauri/src/setup.rs) integra la primera; el empaquetado lleva esa plantilla y el [script de la barra](../scripts/claude-statusline.mjs). El segundo JSON es un ejemplo que requiere adaptar la ruta. |
| [Matriz de observación](adapters.md) | [Prueba de capacidades](../src-tauri/src/adapters/capabilities.rs): exige una fila exacta por agente. |
| [Ejemplos de entrega](aether-handoffs.md) | [Prueba de generación](../src-tauri/src/aether/edit/handoff_tests.rs): comprueba los ejemplos Markdown y las líneas de la tarjeta, no solo su significado. |
| [Comandos](aether-tui-commands.md) | [Pruebas del registro](../src-tauri/src/tui/commands/tests.rs): verifican también la ausencia de un comando retirado. |
| [Preguntas de evaluación](perf/aether-native-eval.md) | Las baterías JSON sirven de entrada a evaluaciones opcionales y, en algunos casos, se incluyen en [pruebas Rust](../src-tauri/src/aether/eval_live.rs). |

### Preparar fixtures sin exponer sesiones

Usa primero datos **sintéticos**. Para ejemplos ya existentes, revisa el [corpus de mensajes](../src-tauri/tests/fixtures/agent_digest/README.md). Si necesitas una captura real autorizada, `node scripts/capture-fixtures.mjs --help` muestra opciones sin leer la instalación. La [utilidad de captura](../scripts/capture-fixtures.mjs):

1. Admite `codex`, `agy`, `pi` y `claude`. Sin `--file` propone la transcripción más reciente, **no necesariamente cerrada**. Con `--file <ruta>` puedes indicar hasta tres archivos bajo las raíces admitidas. No admite OpenCode.
2. Pide verificar que las sesiones están cerradas antes de escribir `CLOSED`, y anotar la versión de la CLI y cómo se obtuvo. No ejecuta ese comando.
3. Acepta `--project <ruta>` para normalizar otra ruta absoluta y `--mask-prompt` o `--mask-reply` para ocultar texto de una línea (numeración desde 1; `archivo:línea` con varios archivos).
4. Solo escribe en un destino vacío `src-tauri/tests/fixtures/<proveedor>/`. Limita la salida a 400 líneas por transcripción y 256 KiB por proveedor, incluidos metadatos. **Revisa cada línea del diff antes de compartirlo**. El filtrado automático no demuestra que no haya datos privados.

## Preparación de paquetes y versiones

El flujo de [release](../.github/workflows/release.yml) construye los cuatro binarios del paquete principal y `aether-worktrees` por separado para Windows y Linux x64. En Linux comprueba el límite de glibc con [`check-glibc.mjs`](../scripts/check-glibc.mjs). El resultado incluye ejecutables, sumas SHA-256 y paquetes comprimidos.

[`npm-stage.mjs`](../scripts/npm-stage.mjs) toma la versión de `src-tauri/Cargo.toml`, sincroniza el lanzador y sus dependencias opcionales con los manifiestos de plataforma, copia recursos y binarios y calcula los hashes. **Modifica archivos**. [`npm-e2e.mjs`](../scripts/npm-e2e.mjs) comprueba el empaquetado e instalación local; no equivale a publicar. Para variantes y argumentos, consulta los pasos `Stage npm packages` y `Local install e2e` del flujo de release.

Hay tres identificadores diferentes:

- `aether --version` muestra la versión del **paquete npm** instalado.
- La etiqueta de la **TUI** toma mayor y menor del manifiesto. [`build.rs`](../src-tauri/build.rs) y [`label.rs`](../src-tauri/src/version/label.rs) calculan el parche con el número de commits por encima de una referencia. No tienen que coincidir los dos parches.
- Para reproducir un problema de desarrollo, indica además el **commit exacto** de la copia, el sistema y la vía de instalación.

El flujo de CI ejecuta las pruebas en Windows y Linux. El flujo de distribución puede adjuntar binarios a una versión de GitHub. La publicación npm exige además una ejecución manual en una etiqueta `v*` con la opción de publicación y la autorización correspondientes. Una compilación local, una etiqueta o una página de release no prueban que exista un paquete publicado.

[Mediciones y evaluación](perf/aether-native-eval.md) · [Rendimiento de compilación](build-speed.md) · [Índice](README.md)
