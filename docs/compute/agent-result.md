# Resultados sellados de Codex

El nodo Linux ofrece un resultado solo para un intento de agente cuyo registro persistido identifica exactamente la ejecución completada con código de salida `0`. Las respuestas `held`, canceladas, fallidas o ambiguas no se pueden exportar. Cada solicitud vuelve a comprobar run, intento, epoch, `spec_sha` y la política del proyecto.

## Flujo v1

1. El cliente solicita `offer(run, attempt, epoch, spec_sha)`. El nodo compara, sin invocar Git en el checkout mutable de Codex, los archivos regulares del checkout con una materialización nueva del SHA aprobado.
2. Para cambios, crea en un repositorio efímero limpio un commit sintético con un solo padre: el SHA aprobado. El commit usa identidad genérica fija; no modifica refs. El pack incluye únicamente la diferencia respecto de ese padre. Si no hay cambios, la respuesta identifica el SHA base, `files: 0`, `bytes: 0` y el SHA-256 de bytes vacíos.
3. El nodo publica una vez el pack y su `Bundle` en el directorio privado del intento. Repetir la oferta devuelve exactamente esa misma descripción. Un staging incompleto se rechaza; no se sobrescribe ni se reconstruye como si fuese una oferta nueva.
4. `chunk` solo lee ese pack inmutable. Devuelve `{run, attempt, epoch, spec_sha, sha256, offset, data, chunk_sha256, next_offset, complete}`. `data` es Base64 estándar con padding y cada bloque no supera 512 KiB. El cliente debe verificar digest de cada bloque, el SHA-256 total y la identidad de la oferta.

La lista de archivos no se transmite en la oferta ni en los bloques. No se envían rutas, logs, diagnósticos del proveedor ni información de autoría del usuario. El protocolo no ejecuta modelos ni comandos de Codex.

## Alcance y límites

- Se consideran adiciones, cambios de bytes o modo ejecutable y eliminaciones observables en el checkout. Se ignora únicamente `.git` en la raíz; no se usa ni se confía en ese repositorio, sus refs, hooks, filtros o reglas de ignore.
- Para no transferir artefactos reproducibles, se omiten las adiciones no rastreadas bajo directorios llamados `target`, `node_modules`, `dist`, `build`, `coverage`, `.next`, `.turbo`, `.cache`, `.aether-test-temp` o `out`, en cualquier profundidad. Si la base aprobada ya rastrea archivos bajo uno de esos directorios, esos archivos se siguen comparando y sus eliminaciones no se ocultan; las nuevas salidas no rastreadas se excluyen.
- Se rechazan enlaces simbólicos, archivos especiales, hard links, archivos inestables, repositorios Git anidados, rutas no portables/ambiguas o con nombres sensibles, contenido reconocido como puntero LFS o bloque privado, y excesos de tamaño/cantidad. La detección de claves es deliberadamente conservadora pero no es un escáner general de secretos: se deben revisar los cambios antes de aplicar el pack.
- Límites: 512 rutas cambiadas, 10 MiB por archivo elegible, 100 MiB de pack, 512 KiB por bloque; cada recorrido admite hasta 50.000 entradas y 512 MiB de contenido, con profundidad máxima 128. El checkout se recorre dos veces para rechazar cambios concurrentes observables. Los comandos Git de empaquetado tienen como máximo 45 s antes del cierre forzado y 180 s de presupuesto total, 1 GiB de memoria virtual por proceso y stdout acotado; stderr se descarta. La materialización previa delegada a `checkout::materialize` aplica su propio límite por comando.
- No se conserva el árbol base temporal tras sellar la oferta. Un error que deje `result.pending` exige intervención/limpieza controlada fuera de esta API; nunca se reemplaza automáticamente. Un `result` parcial/corrupto tampoco se reconstruye: las ofertas y bloques fallan cerrados.

El resultado es un delta local hacia el SHA aprobado, no una ref, una rama ni una aprobación automática. Su recepción y aplicación permanecen en el cliente y deben comprobar el bundle y el pack de nuevo.

El nodo comprueba los nombres nuevos con las reglas de exclusión de la base aprobada, no con la configuración que pudo cambiar el agente. Conserva los cambios en archivos ya versionados, incluso dentro de carpetas de compilación. `/usr/bin/timeout` y `/usr/bin/git` son necesarios. El sellado no mantiene bloqueada la cola de agentes mientras empaqueta; publica la carpeta completa mediante un único renombrado.
