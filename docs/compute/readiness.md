# Preparar la disponibilidad de un nodo Linux

Un nodo Linux de compilación se provisiona manualmente y solo admite los pasos fijados `full` y `release`. La preparación no instala paquetes ni inicia trabajos: cada requisito debe estar listo antes de autorizar una ejecución.

## Lista de preparación

1. Use una cuenta de sistema dedicada, sin `root`, con el directorio privado de estado configurado.
2. Instale/provisione manualmente los ejecutables fijados en [node-setup.md](node-setup.md). No dependa del `PATH` de usuario ni de shims de `~/.cargo/bin`.
3. Habilite el gestor systemd de usuario y linger. La sonda debe pasar con el sandbox completo; si falla, no reduzca sus propiedades.
4. Prepare el repositorio bare local y los tres caches offline por ID de proyecto; guarde las primeras líneas de versión exactas en `toolchain.json`.
5. Mantenga **40 GiB libres** en el volumen de estado/checkouts. El nodo verifica ese volumen antes de publicar un intento y rechaza espacio insuficiente o no medible sin borrar nada.
6. Inspeccione `probe`: `tools` refleja presencia de ejecutables fijos, mientras `systemd_persistent` refleja la sonda de viabilidad. Ninguno de esos campos confirma por sí solo que el cache y las versiones coincidan; la validación del entorno lo comprueba antes de reservar.

## Qué hace el nodo

- Usa `npm ci --ignore-scripts --offline` para la receta completa y `cargo fetch --locked --offline` para los manifiestos declarados.
- Monta caches de solo lectura y crea HOME, checkout y temporales privados por intento.
- Ejecuta solo `/usr/bin/node scripts/verify.mjs full|release` dentro de systemd con red privada, límites de tiempo y grupo de procesos.
- No instala ni descarga herramientas, no hace `git fetch`, no libera espacio y no cambia la política del sandbox.

El espacio mínimo es una guarda conservadora, no una predicción exacta del uso. Un disco con menos espacio debe revisarse manualmente; nunca se inicia una compilación “para probar si alcanza”. No se ejecutó una sonda ni un trabajo real durante esta preparación local.
