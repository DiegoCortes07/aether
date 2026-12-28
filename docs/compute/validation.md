# Validación manual en Windows y Linux

El flujo `Aether Compute validation` valida un commit publicado y exacto en ejecutores GitHub separados. No publica código ni integra ramas.

## Ejecución

1. En GitHub, abre **Actions → Aether Compute validation → Run workflow** desde la rama predeterminada protegida.
2. Indica `commit` con los 40 caracteres hexadecimales de un commit ya publicado. Un SHA abreviado se rechaza antes de descargar el candidato.
3. Opcionalmente indica `run` (32 hex minúsculos), `attempt` (entero positivo, por defecto `1`), `spec_sha` (64 hex minúsculos) y `control` (SHA completo de esta revisión confiable). Si `control` está presente debe coincidir con `github.sha`.
4. Espera ambos trabajos; el fallo de una plataforma no cancela la otra. Cada trabajo tiene un límite de 150 minutos.
5. Descarga los artefactos `compute-<run>-<attempt>-windows-x64` y `compute-<run>-<attempt>-linux-x64` (para una ejecución manual sin `run`, el nombre usa `manual`). No interpretes una plataforma omitida como aprobada.

El nombre de ejecución es `Aether Compute <run>.<attempt> <commit>` cuando `run` está presente. El flujo solo se puede iniciar desde la rama predeterminada protegida. Los dos checkouts desactivan la persistencia de credenciales; el trabajo candidato tiene permiso de solo lectura y no recibe secretos de publicación.

## Qué se ejecuta

En cada plataforma, la preparación comprueba el SHA real del checkout y ejecuta `npm ci --ignore-scripts`. Después se registran por separado `node scripts/verify.mjs full` y `node scripts/verify.mjs release`; el paso de compilación no se omite si falla la suite. Para cada archivo de salida se valida la cabecera ejecutable PE (Windows) o ELF (Linux), sin ejecutar el código candidato. Esto no es una prueba de arranque.

La toolchain se fija a Rust 1.93.0 solo en este flujo, a partir de la versión de ejemplo de `env_seen` en T6.8; esto no demuestra compatibilidad. No cambia el entorno local ni otros flujos. Su compatibilidad debe confirmarse en la validación externa. La caché Cargo usa el ámbito `compute-31-c1`, distinto de la publicación. La instalación de Node no comparte caché con los flujos de publicación.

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
  "smoke_tests": [{ "name": "<binario>", "command": "inspect-executable-header", "status": "passed | failed | not_available", "sha256": "<huella del binario comprobado o null>" }],
  "outputs": [{ "name": "<nombre plano>", "bytes": 123, "sha256": "<huella SHA-256>" }],
  "failures": [{ "step": "<paso>", "exit_code": 1, "error": null, "log_tail": "<máximo 12000 caracteres>" }],
  "versions": { "node": "<versión>", "npm": "<versión>", "rustc": "<versión>", "cargo": "<versión>" },
  "step_times_ms": { "<paso>": 1234 },
  "provider_run_id": "<id de Actions>"
}
```

La suite requiere el informe completo de `scripts/verify.mjs` para el mismo SHA y un árbol limpio. `failed_tests` conserva los nombres conocidos; `null` indica que no hay evidencia suficiente. El historial se descarga completo y en Linux se instala Zsh para cubrir la consola.

Los campos de pruebas y compilación no se combinan: compilar bien no convierte una suite fallida en aprobada. Cada `smoke_tests[].sha256` debe coincidir con el archivo `outputs[]` del mismo nombre; las huellas también permiten detectar cambios entre el binario compilado y el copiado al artefacto. El chequeo de formato solo detecta una salida ausente o una cabecera que no corresponde a la plataforma; no afirma que el ejecutable funcione. Un resultado ausente queda `not_available`. Los fallos previos solo se pueden etiquetar como tales con una ejecución de referencia identificada y su propia procedencia; este flujo no inventa esa clasificación ni adjunta evidencia de base. La evidencia no autoriza publicación o integración.

## Límites

- No se ejecuta una rama temporal, no se publica ni se integra código.
- El flujo manual usa commits que GitHub puede descargar; un commit no publicado falla al descargar.
- Una plataforma fallida o ausente sigue siendo fallida o desconocida, nunca aprobada por la otra plataforma.
- Los resultados externos aún deben observarse en Actions antes de afirmar que un candidato pasó.
