# Preflight de Compute en el nodo Linux

`preflight` informa si una propuesta de compilación fija parece ejecutable; no la aprueba ni inicia.

Un nodo Linux de compilación se provisiona manualmente y solo admite los pasos fijados `full` y `release`. La preparación no instala paquetes ni inicia trabajos: cada requisito debe estar listo antes de autorizar una ejecución.

## Preparación local

1. Use una cuenta de sistema dedicada, sin `root`, con el directorio privado de estado configurado.
2. Provisione manualmente los ejecutables fijados en [node-setup.md](node-setup.md). No dependa del `PATH` de usuario ni de shims de `~/.cargo/bin`.
3. Habilite el gestor systemd de usuario y linger. La sonda debe pasar con el sandbox completo; si falla, no reduzca sus propiedades.
4. Prepare el repositorio bare local y los tres caches offline por ID de proyecto; guarde las primeras líneas de versión exactas en `toolchain.json`.
5. Mantenga **40 GiB libres** en el volumen de estado/checkouts. El nodo verifica ese volumen antes de publicar un intento y rechaza espacio insuficiente o no medible sin borrar nada.
6. `probe` informa presencia de ejecutables fijos y la sonda `systemd_persistent`. Ningún dato por sí solo confirma que caches y versiones coincidan; `preflight` también consulta el entorno fijado.

## Contrato

El rol de compilación acepta una solicitud `op: "preflight"` del protocolo interno v1 dentro de la puerta SSH v2. La solicitud contiene `run`, `attempt: 1`, `epoch`, `spec_sha` y `spec` (JSON de Run sin transformar). El nodo valida primero digest, identidad, proyecto permitido, receta fija, límites y efectos. Una propuesta inválida o ajena se deniega antes de consultar herramientas o repositorios.

Una respuesta satisfactoria observa exactamente la identidad validada (`run`, `attempt`, `epoch`, `spec_sha`, `machine`, `project`, `commit`, `recipe`) y los datos `environment`, `systemd`, `space`, `source` y `busy`. No contiene rutas ni diagnósticos del host. `environment` se limita a `ok`, `tool_missing`, `toolchain_changed`, `cache_unavailable`, `isolation_unavailable` o `unknown`; las otras cuatro observaciones son booleanas.

## Interpretación y seguridad

- Una falta local se devuelve como observación no lista, no como permiso para iniciar.
- No se crea un intento, no se materializa checkout, no se transfiere código y no se lee aprobación ni credenciales.
- `start` vuelve a validar todo bajo su propio control de concurrencia; el resultado de preflight no es autorización y puede quedar obsoleto.
- `systemd` resume la comprobación de confinamiento ya establecida. Para `full`, la comprobación concreta de namespace privado y loopback ocurre de nuevo al entrar al hijo real; preflight no la certifica por adelantado.
- El preflight no ejecuta `scripts/verify.mjs`; full y release conservan sus controles de confinamiento y ejecución existentes.

El espacio mínimo es una guarda conservadora, no una predicción exacta del uso. Si el disco queda bajo el umbral, revise el host manualmente; nunca inicie una compilación para “probar si alcanza”. `preflight` no instala ni descarga herramientas, no hace `git fetch`, no libera espacio y no cambia la política del sandbox.

Para proceder, el flujo PC debe presentar la propuesta y pedir confirmación por separado. Nunca debe convertir una respuesta positiva de preflight en una orden de inicio.
