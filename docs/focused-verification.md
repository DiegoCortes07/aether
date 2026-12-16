# Verificación focalizada (optativa)

La selección de pruebas por cambios es una optimización voluntaria, no una sustitución de la política normal de verificación. Sin `.aether/test-map.json` válido, ante cualquier cambio no clasificado o si falta evidencia, ejecuta la verificación habitual. `runFocused` solo reutiliza el resultado exitoso de un comando que el proyecto declara explícitamente puro y determinista. Aun así, quien integra el trabajo es responsable de las verificaciones completas/build requeridas.

## Flujo rápido

1. Mantén un mapa revisado que vincule archivos del proyecto, dependencias directas y pruebas afectadas.
2. `selectTests(root, base)` devuelve `null` si no puede justificar la selección; usa entonces la verificación normal. `[]` significa que no detectó cambios del mapa respecto de la base, no que ejecutó una prueba.
3. Declara un comando en `reusableCommands` solo si puedes justificar que es determinista, puro y apto para reutilizar. Si no, ejecútalo sin caché.
4. Conserva la verificación completa en el cierre o límite de integración establecido. Una ejecución focalizada o un resultado reutilizado no la satisface.

La interfaz CLI actual es `node scripts/focus.mjs <base> -- <ruta-absoluta-al-ejecutable> [argumentos...]`. Ejecuta el comando desde la raíz del proyecto y añade las rutas seleccionadas a sus argumentos. Ejemplo de forma (no lo ejecutes sin permiso para correr la prueba):

```powershell
node scripts/focus.mjs HEAD -- C:/tools/node.exe --test
```

El ejecutable tiene que ser una ruta absoluta. La interfaz JavaScript ofrece mayor control:

```js
import { selectTests, runFocused } from './scripts/focused-verification.mjs';

const tests = await selectTests(projectRoot, baseRef);
if (tests === null) return runNormalVerification();
if (tests.length === 0) return { status: 0, reused: false };
return runFocused({
  root: projectRoot,
  command: absoluteApprovedExecutable,
  args: [...approvedArgs, ...tests],
  env: approvedEnvironmentOverrides,
  cacheDir: privateCacheOutsideProject,
  execute: () => executeApprovedCommand(absoluteApprovedExecutable, [...approvedArgs, ...tests]),
});
```

El callback `execute` debe ejecutar exactamente el mismo binario y argumentos entregados a `runFocused`; el helper no inicia procesos al planificar ni descubre scripts o comandos del proyecto. Quien lo llama decide y autoriza el ejecutable y el callback.

## Formato de `.aether/test-map.json`

La versión actual es `1`. Todas las rutas son relativas al proyecto, usan `/` y distinguen mayúsculas/minúsculas. Se rechazan rutas absolutas, separadores `\\`, `.` y `..`. Cada dependencia y prueba debe aparecer también como clave en `files`, para que los enlaces del grafo no se supongan.

```json
{
  "version": 1,
  "files": {
    "src/app.js": {
      "dependencies": ["src/shared.js"],
      "tests": ["test/app.test.js"]
    },
    "src/shared.js": {
      "dependencies": [],
      "tests": ["test/shared.test.js"]
    },
    "test/app.test.js": {
      "dependencies": ["src/app.js"],
      "tests": []
    },
    "test/shared.test.js": {
      "dependencies": ["src/shared.js"],
      "tests": []
    }
  },
  "reusableCommands": [
    {
      "id": "app-unit-tests-v1",
      "command": "C:/tools/node.exe",
      "args": ["--test"],
      "appendTests": true,
      "inputs": ["src/app.js", "src/shared.js", "test/app.test.js", "test/shared.test.js"],
      "dependencies": ["src/shared.js"],
      "pure": true
    }
  ]
}
```

El grafo usa dependencias directas: cuando cambia un archivo, la selección recorre transitivamente a quienes dependen de él y reúne sus pruebas. Las pruebas también son nodos, así que un cambio en una prueba la selecciona. El resultado se ordena y deduplica.

La reutilización requiere opt-in separado. `command` debe ser la ruta absoluta canónica de un ejecutable; `args` debe coincidir exactamente, salvo que `appendTests: true` permita un sufijo único de rutas declaradas como pruebas del mapa. Declara `inputs`, `dependencies` y `pure: true` solo tras revisar qué hace el comando. Cambia `id` cuando cambie su semántica. El `id` no es un límite de seguridad y las listas declaradas no recortan la huella usada por el cache: para seguridad se examina el árbol completo del proyecto.

## Fallos seguros y reutilización

| Evidencia | Resultado |
|---|---|
| Falta el mapa, es inválido, hay una ruta insegura/archivo desconocido/cambio del mapa/fallo de Git o rename no clasificable | `selectTests` devuelve `null`; ejecuta la verificación normal. |
| El mapa es válido y no hay cambios frente a la base | Devuelve `[]`; no se ejecuta prueba ni se crea un recibo de cierre. |
| Hay enlace simbólico, objeto especial, contenido inaccesible, caché insegura/no disponible o no se puede probar el ejecutable | `runFocused` ejecuta el callback dado sin reutilizar el resultado y devuelve `reused: false`. |
| Mismo comando declarado y huella intacta después de un resultado exitoso | Una invocación posterior idéntica puede devolver `{ status: 0, reused: true }`. |
| Falla el comando, el callback devuelve un resultado inválido o el proyecto cambia durante la ejecución | No se guarda el resultado; se informa el código recibido o `1` si no se pudo ejecutar. |

Para reutilizar, se calcula una huella SHA-256 del árbol de archivos/directorios del proyecto (rutas, modos, ocultos e ignorados), raíz absoluta, OS/arquitectura, contenido del ejecutable canónico, argumentos, entorno heredado y overrides, y declaraciones del mapa. Se excluye `.git`, no porque se ignore el árbol del proyecto, sino porque el historial/índice es metadato del repositorio. Enlaces simbólicos y objetos especiales hacen fallar la prueba de seguridad. El árbol se compara antes y después; solo un resultado exitoso sin cambios se reutiliza.

El cache guarda esquema, digest y estado de éxito, no comandos, argumentos, rutas del proyecto ni valores de entorno. El escritor usa un archivo temporal exclusivo, permisos restrictivos, flush y renombre atómico. Proporciona un directorio de cache privado fuera del proyecto; en Windows, Node no puede verificar por sí solo las ACL de un directorio existente, así que debes asegurar tú ese permiso.

## Límites

- El mapa es metadata manual, no detección automática de dependencias por lenguaje/build. Si está incompleto o desactualizado, puede omitir pruebas; revísalo junto con cambios de código y dependencias.
- Ninguna huella demuestra pureza semántica. No marques `pure: true` si la salida depende de red, tiempo, azar, archivos no declarados, estado mutable o efectos externos. Si tienes dudas, no declares reutilización.
- El helper no ejecuta scripts del proyecto por su cuenta, pero su callback sí puede hacerlo. Pasa solo un callback aprobado y conserva los mismos permisos/protecciones que en la verificación normal.
- Una huella completa puede costar más que una prueba corta. Si el proyecto cambia mientras corre, prima la corrección sobre el ahorro.
- No es verificación completa/build/final, no cancela trabajos, no coordina colas y no acredita cobertura de integración.

**Implementación:** `scripts/focused-verification.mjs`, `scripts/focus.mjs` y su llamador de verificación normal `scripts/verify.mjs`.
