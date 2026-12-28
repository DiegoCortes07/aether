# Validación manual en Windows y Linux

El flujo `Aether Compute validation` valida un commit publicado y exacto en ejecutores GitHub separados. No publica código ni integra ramas.

## Ejecución

1. Comprueba que el repositorio sea privado y que no puedas incurrir en cargos (incluido el almacenamiento; [condiciones](actions.md)). El evento de GitHub debe indicar tanto `private: true` como `visibility: private`; en caso contrario se omiten los trabajos, lo que no equivale a superar las pruebas. En GitHub, abre **Actions → Aether Compute validation → Run workflow** desde la rama predeterminada protegida.
2. Indica `commit` con los 40 caracteres hexadecimales de un commit ya publicado. Un SHA abreviado se rechaza antes de descargar el candidato.
3. Opcionalmente indica `run` (32 hex minúsculos), `attempt` (entero positivo, por defecto `1`), `spec_sha` (64 hex minúsculos) y `control` (SHA completo de esta revisión confiable). Si `control` está presente debe coincidir con `github.sha`.
4. Espera ambos trabajos; el fallo de una plataforma no cancela la otra. Cada trabajo tiene un límite de 150 minutos.
5. Descarga los artefactos `compute-<run>-<attempt>-windows-x64` y `compute-<run>-<attempt>-linux-x64` (para una ejecución manual sin `run`, el nombre usa `manual`). No interpretes una plataforma omitida como aprobada.

El nombre de ejecución es `Aether Compute <run>.<attempt> <commit>` cuando `run` está presente. El flujo solo se puede iniciar desde la rama predeterminada protegida. Los dos checkouts desactivan la persistencia de credenciales; el trabajo candidato tiene permiso de solo lectura y no recibe secretos de publicación.

## Qué se ejecuta

En cada plataforma, la preparación comprueba el SHA real del checkout y ejecuta `npm ci --ignore-scripts`. Después se registran por separado `node scripts/verify.mjs full` y `node scripts/verify.mjs release`; el paso de compilación no se omite si falla la suite. El runner consulta `.aether/compute-smoke-v1` mediante `git show <SHA comprobado>:.aether/compute-smoke-v1`. Solo el texto exacto `aether-compute-smoke/v1` seguido de LF habilita la prueba de arranque. Si falta el marcador (por ejemplo, en un commit anterior), no se ejecuta el binario y se valida únicamente su cabecera PE (Windows) o ELF (Linux).

En las máquinas externas Linux de Compute (`AETHER_COMPUTE_CHECKS=1`, `full` o
`release` sin filtros), el directorio temporal usa una carpeta nueva y privada
con nombre aleatorio de seis bytes (`/tmp/XXXXXX`). Esto acorta las rutas de sockets Unix y evita
reutilizar o borrar una carpeta determinista junto al checkout. El runner
comprueba el tipo, propietario, permisos e identidad de esa carpeta antes de
usarla y solo la retira si sigue siendo la misma. La validación ordinaria y
Windows conservan su ubicación temporal actual. En `aether-node` el lanzador fija
el perfil después de comprobar el aislamiento de `full`, o en el comando exacto
de `release`. No lo hereda del cliente SSH ni lo entrega a la preparación de
npm o Cargo. El propio verificador lo retira antes de iniciar sus subprocesos.

Con el marcador `.aether/compute-smoke-v1`, el runner ejecuta el archivo ya copiado al artefacto, no el archivo de `target`, con el único argumento `--compute-smoke`, sin shell, ventana oculta, 3 segundos de límite, máximo 4 KiB de salida y un entorno reducido. Exige código cero, stderr vacío y exactamente una línea `aether-compute-smoke/v1 <nombre>`; después vuelve a calcular SHA-256. Si el archivo cambió durante la prueba, se retira del artefacto y el smoke queda fallido. No se ejecutan binarios de commits sin el marcador.

La toolchain se fija a Rust 1.93.0 solo en este flujo, a partir de la versión de ejemplo de `env_seen` en T6.8; esto no demuestra compatibilidad. No cambia el entorno local ni otros flujos. Su compatibilidad debe confirmarse en la validación externa. La caché Cargo usa el ámbito `compute-31-c1`, distinto de la publicación. La instalación de Node no comparte caché con los flujos de publicación.

Las dos invocaciones de verificación de Compute activan un perfil local al flujo: las pruebas Cargo usan `--locked --no-fail-fast` para continuar con el resto de objetivos aunque uno falle, sin excluir las pruebas de documentación; release usa `--locked`. El modo ordinario de `scripts/verify.mjs`, `npm ci` y los smokes no cambian. Una lista de fallos solo se certifica si el registro completo contiene conteos coherentes y nombres inequívocos (Cargo, o aserciones de Node con un informe TAP o spec coherente); compilaciones fallidas, diagnósticos mixtos, registros cortados o conteos dudosos quedan como desconocidos, nunca como lista vacía. En este perfil cada nombre lleva un prefijo fijo de suite (`src_tauri::`, `aether_worktrees::`, `aether_desktop::`, `aether_run::`, `npm::` o `aether_node::`) para no mezclar pruebas homónimas de crates distintos.

## Evidencia por plataforma

Cada artefacto contiene un `receipt.json` y, cuando existen, los binarios en la raíz del artefacto:

```json
{
  "schema": "aether.compute-evidence/v1",
  "control_sha": "<40 hex>",
  "commit": "<40 hex solicitados>",
  "checked_commit": "<40 hex comprobados contra HEAD o null>",
  "provider_run_attempt": "<intento de Actions>",
  "dependencies": "passed | failed",
  "base_failed_tests": null,
  "run": "<32 hex o null>",
  "attempt": "<entero positivo como texto>",
  "spec_sha": "<64 hex o null>",
  "platform": "windows-x64 | linux-x64",
  "suite": { "status": "passed | failed | not_run", "command": "node scripts/verify.mjs full", "failed_tests": null },
  "build": { "status": "passed | failed | not_run", "command": "node scripts/verify.mjs release" },
  "smoke_tests": [{ "name": "<binario copiado>", "command": "--compute-smoke | inspect-executable-header", "status": "passed | failed", "sha256": "<huella de la copia verificada>" }],
  "outputs": [{ "name": "<nombre plano>", "bytes": 123, "sha256": "<huella SHA-256>" }],
  "failures": [{ "step": "<paso>", "exit_code": 1, "error": null, "log_tail": "" }],
  "versions": { "node": "<versión>", "npm": "<versión>", "rustc": "<versión>", "cargo": "<versión>", "test_scope": "crate-v1" },
  "step_times_ms": { "<paso>": 1234 },
  "provider_run_id": "<id de Actions>"
}
```

El controlador exige una copia independiente sin informe anterior en `.git/aether-last-verify.json`. No borra ni reutiliza uno preexistente. Solo conserva `versions.test_scope: "crate-v1"` para un informe válido con nombres por suite. La suite requiere el informe completo de `scripts/verify.mjs` para el mismo SHA y un árbol limpio. `failed_tests` es una lista completa solo cuando el informe sin filtros corresponde al SHA exacto y cada salida capturada confirma que no se perdió la cola; `null` significa desconocido, no «cero fallos». Las salidas parciales, truncadas, filtradas o sin resumen comprobable no producen una lista completa. Un informe antiguo sin `computeTestScope` conserva la lectura compatible; un valor desconocido, nombres sin el prefijo de suite esperado o una contradicción entre salida y fallo observado hacen que el listado quede desconocido, sin nombres confiables. El runner conserva los fallos de suite, compilación y smoke por separado y los fallos de recursos reconocidos (tiempo, disco o memoria) quedan clasificados en los diagnósticos acotados. El historial se descarga completo y en Linux se instala Zsh para cubrir la consola.

Los campos de pruebas y compilación no se combinan: compilar bien no convierte una suite fallida en aprobada. En commits con marcador, cada smoke enlaza la salida a la misma huella que se obtuvo después de ejecutarla; si la huella cambió, el binario se retira, el fallo se registra en `failures` y no se certifica ese smoke. En commits anteriores, `inspect-executable-header` solo confirma el formato. Los fallos previos solo se pueden etiquetar como tales con una ejecución de referencia identificada y su propia procedencia; este flujo no inventa esa clasificación ni adjunta evidencia de base. La evidencia no autoriza publicación o integración.

## Límites

- No se ejecuta una rama temporal, no se publica ni se integra código.
- El flujo manual usa commits que GitHub puede descargar; un commit no publicado falla al descargar.
- Una plataforma fallida o ausente sigue siendo fallida o desconocida, nunca aprobada por la otra plataforma.
- Los resultados externos aún deben observarse en Actions antes de afirmar que un candidato pasó.

## Comparación de pruebas

Compute registra `ImageOS`, `ImageVersion` y las versiones observadas de Node, npm, Cargo y Rust. No registra el nombre de la máquina. Al leer el recibo busca una ejecución del ancestro común con la rama de control, en el mismo proyecto, repositorio y plataforma, con igual receta, controlador y versiones observadas. No compara listas incompletas o modificadas al filtrarlas, ni atribuye fallos de recursos al autor del cambio. Si falta la base, propone pedirla por separado: no se repiten pruebas ni se consume cuota automáticamente. Una diferencia es orientativa: no demuestra causalidad ni descarta intermitencia.

## Límites del productor

- Durante `dependencies`, `full_suite` y `release_build`, se muestrea cada ~2 s y al terminar la RAM libre del ejecutor y el espacio libre del volumen de trabajo. `resource_samples` informa MiB, cantidad de muestras y el mínimo observado; cada categoría queda `null` si falta una lectura o no es plausible. Es el estado del ejecutor completo (incluido el sistema operativo), no el máximo exacto del proceso ni una medición apta para cancelar, admitir o dimensionar trabajos.

- El recibo se limita a 512 KiB. En vez de copiar texto libre del registro o del proceso, guarda códigos de fallo y nombres de pruebas acotados. No pegues secretos en los nombres de las pruebas.
- El límite conjunto de los binarios es de 96 MiB por plataforma, con margen para el recibo y el ZIP de 100 MiB que admite el PC. Una salida vacía, enlazada, ausente o demasiado grande no descarta las demás. Si falta un producto, la plataforma no queda aprobada.
- Tras todas las pruebas de arranque, el controlador prepara una carpeta nueva y revalida el tamaño y SHA-256 de cada copia. Solo se suben las rutas explícitas del recibo y los cinco nombres de esa plataforma. Sin una carpeta final preparada, no se intenta subir el directorio de trabajo.
- Los procesos de prueba y compilación no heredan variables de control de Actions, tokens, filtros de pruebas ni un directorio de destino alternativo de Cargo. **No es un entorno aislado de código hostil:** las pruebas y el controlador comparten usuario en un ejecutor efímero. Solo autoriza commits de confianza.
- `attempt` identifica el intento lógico de Aether; `provider_run_attempt` es el contador independiente de Actions. El cliente solo autoriza un primer intento por propuesta y no adopta reejecuciones manuales. Para repetir desde Aether se necesita una propuesta nueva con su propia confirmación.
- Para clasificar un fallo, el productor inspecciona el registro completo solo hasta 4 MiB. Reconoce diagnósticos explícitos de tiempo, disco (incluido `OS error 112` de Windows) y memoria; no infiere un timeout a partir del nombre de una prueba. Si hubo un error al iniciar el proceso, el registro no se pudo leer por completo o excedió el límite, registra `classification_unavailable`: se muestra como desconocido, nunca como fallo atribuible a una prueba.
- Antes de ejecutar un smoke marcado, el productor comprueba que cada copia sea un ELF64 little-endian x86-64 ejecutable/PIE o un PE32+ x64 ejecutable (no DLL), con tablas dentro del archivo. Linux se construye en `ubuntu-22.04`, acorde con la base glibc 2.35 de release. Para cada ELF usa `/usr/bin/objdump -T` con tiempo, salida y entorno acotados, y el parser compartido `scripts/check-glibc.mjs`. Una inspección ausente, ambigua o con ABI más nueva registra `glibc_abi` y `smoke_tests.status=not_available`; conserva la copia intacta para revisión manual y no ejecuta el candidato. `versions.glibc_max` aparece solo cuando los cinco productos Linux retenidos tienen un máximo numérico observado dentro de 2.35; cualquier copia ausente o revalidación fallida lo omite.
