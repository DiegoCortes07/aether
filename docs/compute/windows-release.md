# Ejecutables de Windows desde la VM Linux

Actualiza el nodo con el instalador de Aether desde un terminal interactivo de la VM. En la cuenta de compilación, responde **s** a **¿Preparar también ejecutables de Windows x64…?**. Esto instala MinGW y la biblioteca de Windows de la versión de Rust instalada, y activa el permiso solo para ese proyecto. Omitir la pregunta no habilita proyectos nuevos ni revoca permisos anteriores. La preparación requiere acceso a los repositorios de paquetes y a la distribución de Rust; el trabajo posterior no.

En el PC, abre la carpeta de la rama que quieras compilar, guarda en Git los cambios y pide «compila esta versión en la VM para Windows». Comprueba el commit y el destino en la tarjeta antes de aceptar. Si cambias de rama o modificas archivos antes del envío, pide una tarjeta nueva. Los cinco archivos se guardan aparte, no reemplazan tu instalación y no se ejecutan al descargarlos. La validación del formato PE x64 y del hash no prueba que arranquen en tu entorno: comprueba también las DLL necesarias y el arranque en Windows antes de sustituir una instalación.

La VM puede compilar ejecutables x64 de Windows desde Linux y devolverlos como artefactos de la misma ejecución aprobada. Esto no ejecuta ni prueba los `.exe` en Windows; la receta Linux `release` sigue disponible y no cambia.

## Activación

El instalador puede habilitar el perfil solo para proyectos autorizados:

```json
{
  "sourceBare": "/srv/aether/source.git",
  "full": true,
  "release": true,
  "releaseWindows": true
}
```

`releaseWindows` es opt-in y se omite al serializar cuando está desactivado. Un perfil apagado no acepta la receta `release-windows`; anunciar la capacidad `release_windows` solo indica que el protocolo conoce la función, no que cada proyecto esté autorizado para usarla.

## Receta fija

La aprobación queda ligada al nombre `release-windows` y al comando exacto `node scripts/verify.mjs release-windows`. La receta compila en modo release para `x86_64-pc-windows-gnu`, con el enlazador fijo `/usr/bin/x86_64-w64-mingw32-gcc` y runtimes estáticos donde corresponda. No instala herramientas ni accede a la red durante una ejecución.

Antes del build, la VM rechaza cualquier salida previa en las rutas de destino. Después exige los cinco archivos `.exe` del contrato compartido y valida que cada uno sea un ejecutable PE x64 antes de sellar el manifiesto de resultados. Es una comprobación de formato, no una firma ni un veredicto de seguridad.

| Binario | Carpeta de salida |
| --- | --- |
| `aether-tui.exe`, `aether-observer.exe`, `agent-radar-history.exe`, `aether-agy-statusline.exe` | `src-tauri/target/x86_64-pc-windows-gnu/release/` |
| `aether-worktrees.exe` | `crates/aether-worktrees/target/x86_64-pc-windows-gnu/release/` |

La máquina debe provisionar previamente el target Rust `x86_64-pc-windows-gnu`, las dependencias offline y el compilador MinGW-w64 en esa ruta. La receta no cambia el perfil ni descarga dependencias.

## Entrega atómica doble (`deliver`)

Cuando el proyecto tiene habilitados `full`, `release` y `releaseWindows` y el nodo dispone de `/usr/bin/x86_64-w64-mingw32-gcc`, `hello` anuncia la capacidad `deliver_dual` y el nodo admite la receta fija `deliver` (`node scripts/verify.mjs deliver`) sin migrar `policy.json`.

En un único intento, checkout y recibo sobre el mismo commit, el nodo ejecuta la suite completa (`verify_full`), limpia los directorios `target/debug` de los crates para preservar espacio en disco, compila los cinco binarios Linux (`verify_release`) y los cinco `.exe` de Windows x64 (`verify_release_windows`), comprueba que cada `.exe` sea PE32+ x64 válido y sella los diez artefactos juntos en `evidence/outputs.json`. En `deliver`, superar el límite de 128 MiB en cualquiera de los diez binarios falla el intento.
