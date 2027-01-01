# Preparación manual y vista previa de /equipos

El camino corto es [un archivo y una línea](vm-installer.md). Esta página sirve para preparar la máquina paso a paso.

`/equipos preparar <alias> <build|agent>` muestra un JSON de referencia local para el proyecto seleccionado. Es una vista previa, no un instalador: no se conecta, no consulta Google, no lee una clave privada, no escribe política y no concede permisos. El JSON contiene valores de ejemplo deliberadamente inválidos hasta que el operador los complete y revise.

## Ruta breve

1. Crea la VM manualmente en la consola de tu proveedor y registra un alias con `/equipos agregar`. La aplicación no crea ni modifica recursos cloud.
2. Elige el proyecto y revisa el alias/pin: `/equipos @"<ruta-del-proyecto>" preparar <alias> <build|agent>`.
3. En el host, prepara el usuario Linux dedicado, herramientas, systemd persistente, repositorio bare local y caches requeridos; revisa la política según esta guía.
4. Solo cuando quieras hacer una conexión real, pide `/equipos probar <alias>`. Revisa el destino, usuario, pin y confirmación exacta; la sonda no concede ACL.
5. Con un probe compatible y el proyecto declarado por el nodo, concede por separado `/equipos permiso <alias> <build|agent> conceder`. La preview nunca crea esa autorización.
6. Si la VM es de Google, registra y vincula también el compromiso de apagado. El permiso del proyecto no reemplaza esta revisión.

## Google: fijar un límite antes de enviar trabajo

Registra el equipo como `google`, no como `own`. Si la misma huella de servidor figura como `google`, cambiar el alias o el usuario a `own` no permite omitir este control. El nombre de una obligación de gasto y el alias SSH son independientes. Ejemplo: la declaración se llama `taller` y la cuenta de compilación se registró como `lab`.

1. `/gasto manual crear taller +5h` muestra una propuesta. Revisa el corte absoluto y confirma con la línea que muestra Aether.
2. Comprueba tú mismo en la consola de Google el estado de la VM, discos, IP y facturación. Si procediera, prepara `/gasto manual revisar taller 1 <corte-ms-UTC> running active reserved open`, usando el corte real y el estado **observado** de cada recurso. Confirma la revisión. Crear la fila por sí solo no basta.
3. Con la revisión actual de `/gasto manual lista`, usa `/gasto manual vincular taller 2 lab`. Revisa el host, puerto, clave pública y usuario antes de copiar su confirmación. Para los agentes, vincula también el alias de la otra cuenta.
4. Antes de proponer trabajo deja margen para todo el permiso: **2 h 45 min** para una compilación, **4 h 15 min** para un agente o **45 min** para un envío Git. Una revisión posterior o un nuevo sondeo invalidan el vínculo: repite el paso 3 y prepara otra propuesta. Si la revisión cambió durante un envío, cierra su seguimiento antes de preparar otro.

Esta comprobación local no reserva dinero, no consulta la cuenta ni programa el apagado. **La parada y su comprobación siguen a tu cargo.** En el flujo de lanzamiento automático, una confirmación aparte puede detener e iniciar una VM GCE compartida únicamente cuando se identifican de forma única la instancia y todas sus cuentas, y no hay un trabajo o envío pendiente. Esa confirmación no autoriza el trabajo: Aether vuelve a comprobar SSH, los pins y el plazo, y después pide la aprobación normal de lanzamiento. [Registro y límites de gasto](spending.md).

## Cuentas y roles

- Una cuenta de Linux no puede ser Build y Agent, aunque se use otro alias o proyecto. El registro vincula el rol al usuario más la huella SSH fijada, conserva el historial y bloquea el cambio de rol.
- Build usa una cuenta dedicada sin credenciales de proveedor ni red de trabajo. Agent usa **otra cuenta** solo en una VM de confianza, con la red del servicio de modelo que use cada agente; gasto de máquina y reintentos permanecen desactivados. No copies la cuenta, HOME, clave o sesión personal.
- La preview muestra el usuario, host, puerto, trust local y pin público registrados, pero oculta por completo la ruta local del archivo de identidad.
- La capacidad, el espacio libre y systemd no se infieren de la preview. Un probe posterior debe confirmar Linux x64, systemd persistente y recursos conocidos. Si la máquina aún no está lista, no se concede ACL.

## Políticas que genera la preview

El nodo builder lee `~/.config/aether-node/policy.json`. Su struct serde usa `version`, `machine` y `projects`; cada proyecto usa `sourceBare`, `allowImport`, `full` y `release`. `sourceBare` debe ser una ruta absoluta a un espejo bare local, completo y preaprovisionado. En la plantilla `full` y `release` aparecen en `false`: la política no se aceptará hasta que se active al menos una de las recetas autorizadas. `allowImport` permanece `false` salvo que se decida y configure por separado una importación en cuarentena.

El agente lee `~/.config/aether-node-agent/policy.json`, con `version`, `machine`, `sessionAlias`, `codexVersion`, `codexPath`, `codexHome`, `model`, `network`, `spending` y `projects`. Su `sourceBare` y `allowImport` tienen el mismo alcance por proyecto. `sessionAlias` debe ser una etiqueta pública elegida por el operador, nunca un identificador o ruta de sesión. `codexVersion` y `model` deben completarse con valores exactos que el operador haya verificado; no se adivinan. `codexPath` es la ruta absoluta al ejecutable confiable. `codexHome: null` indica que no se propone una ruta de HOME. Claude, Antigravity, OpenCode y Gentle Shell se declaran en `agents`; el formato está en [agent.md](agent.md). Agent exige `network: true` para el servicio de modelo y `spending: false`; no introduzcas claves o tokens en la política.

La preview fija el alias y el ID de 64 hex del proyecto seleccionado. No convierte el proyecto en permiso. El resto de los placeholders debe reemplazarse manualmente; la plantilla no se puede guardar tal cual. Mantén directorios de política privados y el archivo con permisos `0600`, según las instrucciones del nodo.

## Restricción SSH fija

Usa una cuenta sin privilegios con una clave dedicada. El archivo `authorized_keys` de cada cuenta debe forzar la puerta y rechazar shell y reenvíos. En cada cuenta usa la orden que muestra `/equipos preparar <alias> <build|agent>` para ese registro. En estos ejemplos sustituye los identificadores (64 hexadecimales en minúscula) y las claves públicas correspondientes:

```text
restrict,command="/usr/local/bin/aether-node gate --client <registro-build> --role build" ssh-ed25519 <clave-publica-build> aether-build
restrict,command="/usr/local/bin/aether-node gate --client <registro-agent> --role agent" ssh-ed25519 <clave-publica-agent> aether-agent
```

Las líneas pertenecen a **usuarios Linux distintos**; no las pongas ambas en la misma cuenta. Sin terminal, el cliente solicita `/usr/local/bin/aether-node serve`; la [orden forzada](gate.md) comprueba esa cadena, el registro y el rol antes de entregar la petición. No uses `serve` o `agent-serve` directamente como órdenes forzadas. No habilites una shell para compensar una configuración incorrecta. La app no edita `authorized_keys`, cambia `sshd`, instala el binario ni agrega una sesión. El servidor SSH debe tener configurada la clave pública correspondiente. Nunca pegues una clave privada en el chat, en una política o en `/equipos`.

Para permitir también la terminal del agente, en esa cuenta añade `"terminal": true` a la política y cambia **solo** el prefijo de su línea a `restrict,pty,command=`. Sustituye la línea anterior, no agregues otra. Sin ambos cambios no se puede entrar. La clave permite tomar el control de los encargos autorizados de esa cuenta; no la compartas. El rol de compilación no acepta terminales.

El alta local crea `compute/controller.local`, una marca fuera de las copias de `runs.db`. Su identificador público es distinto para cada alta y cuenta. Un nuevo sondeo no lo cambia, pero sí una sustitución del pin. Ante `other_registry`, revisa el PC, la cuenta y la orden forzada; no repitas lanzamientos. Si se perdió el registro, aísla el PC anterior y concilia los intentos en el equipo antes de autorizar una nueva vinculación y una clave dedicada nueva. No copies la marca a otro equipo: no es una credencial ni demuestra que el PC anterior esté apagado.

## Tres bloqueos frecuentes

| Bloqueo | Resolución segura |
|---|---|
| El mismo usuario y pin SSH ya tiene el otro rol, incluso bajo otro alias. | Provisiona otra cuenta Linux dedicada; conserva el historial de roles y vuelve a emparejar la nueva cuenta. |
| El ID seleccionado no es un proyecto de 64 hex o no está declarado en la política manual. | Selecciona el proyecto correcto con `/equipos proyecto`; revisa el ID y la entrada del proyecto antes del probe. |
| La VM no confirma systemd persistente, herramientas o capacidad/espacio suficiente. | Para Build, deja al menos 40 GiB libres y completa la provisión según [node-setup.md](node-setup.md); verifica Agent por separado. No relajes el aislamiento ni marques una capacidad como disponible sin confirmarla. |

La vista previa puede orientar la preparación; no es prueba de que el host esté listo ni permiso para iniciar trabajos. El primer contacto requiere una acción `probar` separada y una confirmación explícita.
