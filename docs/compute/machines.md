# Registro local de máquinas Compute

El registro conserva cuentas Linux añadidas manualmente, clasificadas como `Own` o `Google`. Esta etiqueta no conecta con Google ni habilita gestión de facturación. Emparejar una cuenta no concede acceso a ningún proyecto ni inicia una conexión: el transporte SSH queda fuera de este módulo.

## Flujo

1. `begin_pairing` guarda el alias, destino SSH exacto, referencia de identidad opcional y clave pública `ssh-ed25519` fijada manualmente.
2. El adaptador futuro pasa una sonda autenticada a `record_probe`. La huella debe coincidir; el módulo registra Linux/x64, persistencia systemd, memoria y herramientas disponibles.
3. Un cambio de huella bloquea el destino. Solo `confirm_new_pin` —con la revisión visible— sustituye el pin; después hace falta otra sonda.
4. Un permiso por proyecto se concede explícitamente por rol: `Build` o `Agent`. La ausencia de fila significa denegación.
5. `eligible` devuelve solo destinos activos con permiso, Linux x64, systemd persistente, memoria suficiente y herramienta observada. No añade el PC ni otro destino de reserva.

## API de integración

Todas las funciones son locales y reciben la conexión existente. `initialize(&Connection)` crea únicamente las tablas `compute_machines`, `compute_machine_grants` y `compute_machine_role_history`, todas con `IF NOT EXISTS`.

```rust
let machine = machines::begin_pairing(
    db, "build-linux", "build.example", "aether", 22, machines::MachineTrust::Google,
    "ssh-ed25519 <public-key-base64>", Some("C:/Users/me/.ssh/aether-build"), now_ms,
)?;
let machine = machines::record_probe(db, &machine.id, &probe, now_ms)?;
let acl_revision = machines::set_grant(
    db, &machine.id, &project_sha256, machines::Role::Build, true, 0, now_ms,
)?;
let grant = machines::get_grant(db, &machine.id, &project_sha256)?;
let candidates = machines::eligible(
    db, &project_sha256, machines::Role::Build, 16 * 1024, "cargo",
)?;
```

`project_sha256` debe ser exactamente 64 dígitos hexadecimales en minúscula. `get_grant` devuelve denegado con revisión `0` si no existe una fila. `set_grant` compara la revisión del ACL: para el primer permiso se pasa `0`; cualquier edición con una revisión anterior falla sin cambiar el permiso. Revocar deja una fila en denegado para conservar el estado y la revisión.

La referencia `identity_file_ref` se valida como ruta local absoluta y se almacena como texto. Este módulo no comprueba si existe, no la abre y no busca claves del agente SSH. El pin y el fingerprint solo contienen la clave pública del host; no se acepta material privado.

## Última ficha conocida

`compute_machine_vitals` guarda por cuenta lo último que dijo Google de su VM, la última medida de uso con su hora y el último contacto. La escribe `/nube` después de preguntar; `/equipos` solo la lee. No decide dónde se trabaja ni concede nada, no guarda la dirección y se borra si la cuenta pasa a tener otra clave de servidor. Véase [qué muestra](ask.md#cómo-está-la-máquina).

## Estados y retención

`pairing → active` requiere una sonda con pin coincidente y persistencia systemd confirmada. `active → paused → active` es explícito. Una huella distinta lleva a `blocked`; confirmar un pin nuevo regresa a `pairing`. La baja pasa por `removing → removed` durable. No se borran registros de máquinas ni filas de auditoría de permisos; al iniciar la baja se revocan los permisos locales vigentes. La confirmación queda ligada a la revisión y huella exactas y rechaza todo intento enviado, activo o incierto dirigido a la máquina. Una propuesta local sin confirmar no bloquea la baja: ya no puede enviarse tras revocar sus permisos. Si el proceso se interrumpe entre ambas transiciones, la baja confirmada se puede reanudar desde `removing`; la transición final vuelve a comprobar el trabajo pendiente dentro de una transacción. Es una operación del registro local, no apaga la VM ni cambia cuentas, revoca claves o limpia archivos remotos. El operador debe inspeccionar esos elementos por separado.

Los datos de capacidad faltantes nunca califican para colocación. Una cuenta no Linux/x64, sin systemd persistente, con memoria insuficiente o sin la herramienta solicitada queda fuera. Los campos de carga, disponibilidad, precio, datos, clases de confianza y otros límites de C16 permanecen fuera de este primer registro.

## Restricciones de cuenta

No se permite emparejar `root` ni destinos que empiecen con `-`. La misma cuenta fijada por usuario y huella solo puede recibir uno de los roles `Build` o `Agent` en todo el registro, incluso si se agrega bajo otro alias o proyecto. Un pin reemplazado invalida las capacidades y revoca los permisos históricos; después de una nueva sonda, los permisos deben volver a concederse explícitamente.

La ruta de identidad es solo una referencia local absoluta. Nunca se lee durante el emparejamiento ni se admite una ruta con comodines. La conexión real y sus opciones de seguridad se describen en [ssh.md](ssh.md).
