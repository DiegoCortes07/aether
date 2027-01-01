# Aether Compute: compilar fuera de tu PC

**Estado: implementación para pilotos, sin validación externa todavía.** Preparar una propuesta no inicia el trabajo. Nada publica tu rama, crea una VM ni cambia a otro destino si falla el elegido.

## Consultar una máquina sin enviar trabajo

| Quiero… | Usa | ¿Hay conexión? |
|---|---|---|
| Ver el último estado guardado | [`/equipos`](equipos.md) sin argumentos | No. Lee el registro local. |
| Saber si la VM está encendida y qué trabajos tiene el proyecto | [`/nube`](ask.md#cómo-está-la-máquina) | Sí. Puede consultar por SSH y, para Google, mediante `gcloud`. |
| Ver CPU, memoria y disco junto al radar | [**F8**](ask.md#verlo-en-pantalla) o `/cuotas equipos` | Sí, mientras ves el panel. Vuelve a las cuotas con **F8** o `/cuotas ver`. |

Consultar una VM no la enciende. **Sin respuesta** no significa **apagada**: revisa la hora de la última medición.

## Preparar o enviar trabajo

| Quiero… | Empieza por | ¿Sale algo del PC? |
|---|---|---|
| Compilar o usar un agente en mi máquina, hablando | [Pídelo en el chat](ask.md#pedir-una-tarea): «compila en la nube», «lanza a Claude en la nube para…» | Preparar la tarjeta consulta la máquina. Los commits se envían después de tu «sí». |
| Elegir agente, modelo y destino en pantalla | [**Máquina virtual**](launch-location.md) en el selector de inicio | Sí, al autorizar el envío. **Enter sigue** no equivale a **Enter lanza**. Los cambios sin commit se quedan en el PC. |
| Ver trabajos y recuperar una descarga | `/compilar` o `/compilar buscar <SHA>`, después `/compilar ver <id>` | No, hasta consultar o recoger |
| Probar un commit en Windows y Linux | `/compilar full <SHA> en github` | No al proponer. Confirmar usa GitHub y consume cuota |
| Preparar una VM de Google o de otro proveedor | `/equipos instalador`: [un archivo y una línea](vm-installer.md) | No al crear el archivo. Pegar la línea consulta la máquina por SSH |
| Preparar a mano una VM Linux ya creada | `/equipos proyecto`, [preparación manual](manual-setup.md) | Registrar y preparar es local. La sonda confirmada usa SSH |
| Comparar equipos y tiempos | [`/compilar destinos`](placement.md) y [`/compilar recursos [id]`](measurements.md) | No |
| Encargar una tarea a Codex, Claude, Antigravity, OpenCode o Gentle Shell | [`/llevar`](continuity.md) | `comprobar` consulta el nodo sin el resumen; `confirmar` envía el encargo a la cuenta elegida |
| Revisar lo sucedido mientras no estaba | [`/ausencia informe`](briefing.md) y [`/ausencia avisos`](notices.md) | No; muestran lo último que conoce tu PC |
| Un equipo no responde | [Recuperar el contacto](lost-contact.md) sin duplicar el trabajo | Actualizar el intento consulta la máquina. Declarar la pérdida es local y no detiene el trabajo ni libera la reserva. |
| Revisar una VM o simular costes | [`/gasto`](spending.md) | No; no consulta al proveedor y **no apaga la VM** |

Las órdenes con `/` no pasan por el modelo. Selecciona la sesión de tu proyecto. Si no hay una, indica la raíz absoluta, por ejemplo `/compilar @"C:\Proyectos\Mi aplicación" full`. En los ejemplos, sustituye los campos entre `< >`; no pegues tokens, claves privadas ni conversaciones. [Referencia de órdenes](chat.md).

## 1. Obtener las dos plataformas de un commit publicado

Necesitas un repositorio privado, el [flujo manual y su controlador](validation.md) en la rama predeterminada protegida y una sesión autorizada de `gh`. **Una rama que solo existe en tu PC no está disponible en Actions**. No hay subida automática ni rama temporal. Si no puedes garantizar que la facturación está bloqueada, no confirmes. Revisa las [condiciones y el coste de Actions](actions.md).

1. **Proponer.** `/compilar full <SHA> en github` prepara el commit de 40 caracteres. Puedes omitir el SHA para un HEAD limpio. Si hay varias ramas que lo contienen, puedes [elegir una](source.md) añadiendo `desde <rama>`. Revisa repositorio, commit, control, cuota y plazo.
2. **Decidir.** Con tu permiso, `/compilar comprobar …` consulta la cuenta de GitHub, la visibilidad, la rama y el controlador sin lanzar nada. No comprueba la facturación. Solo si coinciden, usa la línea `/compilar confirmar …` de esa tarjeta antes del vencimiento. La huella identifica la petición, **no** es el SHA de Git. La cuenta y la condición de facturación deben ser tuyas. No confirmes una segunda vez si no llegó respuesta.
3. **Consultar.** `/compilar actualizar <id>` usa el mismo proveedor. Puedes cerrar Aether y volver con `/compilar`. Un estado incierto no indica rechazo ni finalización. Para detener, usa `/compilar cancelar <id> <huella>` y consulta hasta obtener evidencia del resultado.
4. **Recoger.** `/compilar recoger <id> <huella> todos` recupera lo disponible, aunque alguna prueba falle. Sin selector o con `todos`, comprueba y reutiliza las copias completas. `windows` y `linux` piden una copia nueva de esa plataforma. Repite después de un corte; no repitas la ejecución. No se abren ni instalan ejecutables.
5. **Comprobar.** `/compilar archivos <id>` vuelve a leer tamaños y SHA-256 sin red. `/compilar entrega <id>` exige [evidencia de ambas plataformas](delivery.md) para el HEAD limpio exacto. Añade `archivos` al final para exigir las diez copias locales y volver a comprobar sus huellas. No integra, no publica y no sustituye la autorización del responsable de `develop`.

**Si falla algo:** una descarga íntegra no implica pruebas correctas. Consulta el [diagnóstico](diagnosis.md) y la [evidencia](artifacts.md). Un informe truncado no prueba que el fallo sea del código. Una comparación con otra base puede necesitar otra ejecución aprobada. [Avisar al autor](author.md) exige una misión local identificada y otra confirmación.

## 2. Usar la VM Linux que tú preparaste

1. Separa las cuentas de sistema de **compilación** y **agente**. Comprueba la clave pública del host por otro canal. Registra cada cuenta con su alias; en Google usa `google`, no `own`. Sigue el [alta y la política](equipos.md), la [instalación manual](node-setup.md) y la [restricción de la clave](gate.md).
2. Revisa `/equipos preparar <alias> build` o `agent`. La vista previa requiere completar la política en el servidor. Confirma aparte la sonda de `/equipos probar <alias>` y el permiso por proyecto y rol. Una sonda no concede acceso. En Google [vincula un compromiso de apagado vigente](manual-setup.md#google-fijar-un-límite-antes-de-enviar-trabajo) antes de enviar trabajo.
3. El commit exacto debe estar en el nodo. Si no lo está, revisa [qué historial se transferiría](pack.md) y `/equipos enviar ayuda`. Una [instantánea](snapshot.md) incluye cambios sin confirmar **solo** después de revisarla. Crear, transferir y ejecutar son decisiones distintas.
4. `/compilar full <SHA> en <alias>` propone pruebas Linux; `/compilar release <SHA> en <alias>` propone sus cinco binarios. **Son dos solicitudes distintas**. [Comprobar la preparación](readiness.md) consulta la máquina sin enviar el código ni aprobar el trabajo. No certifica capacidad futura.
5. Tras confirmar, usa `actualizar` para el [progreso](progress.md). Para un `release` correcto usa `/compilar recoger <id> <huella> linux`. Si se corta, repite la misma [transferencia](transfers.md). Esta ruta no valida Windows.
6. Tras un recibo final, consulta [qué puede quedar allí](storage.md) con `/compilar espacio <id> <huella> <usuario> equipo`. El fin de la compilación no elimina la copia de trabajo ni detiene una VM.

Puedes [ensayar cuánto margen queda](google.md#ensayo-local-de-dos-cortes) con `/gasto manual margen …`. El corte declarado en Aether no sustituye al del proveedor. Comprueba en Google la VM, discos, IP y cargos pendientes, incluso si dejaste de ver el equipo en Aether. [Qué está preparado y qué no para Google](google.md).

## 3. Llevar una tarea, no una sesión

Usa `/llevar <alias> <agente> [SHA completo] -- <resumen>` para proponer una tarea a una cuenta de confianza que ya tenga su propia sesión. Por ejemplo:

```text
/llevar taller opencode -- Revisa el parser de fechas y señala qué casos no tienen pruebas.
```

Sustituye `taller` por el alias de la cuenta. Sin SHA, el repositorio debe estar limpio. No se copian credenciales ni la sesión del PC. Revisa quién recibe el resumen, el acceso del modelo al código y los límites antes de confirmar. La línea opcional `/llevar comprobar …` consulta el nodo sin enviar el resumen ni iniciar el agente. [Agentes compatibles y pasos de confirmación](continuity.md#preparar-y-confirmar).

- **Al regresar:** `/ausencia informe` no contacta al equipo. Usa `/llevar actualizar <id>` para el estado y `/llevar actividad <id> actualizar` para [sucesos](agent-events.md). Una desconexión no prueba que el trabajo haya terminado.
- **Con cuota agotada:** se avisa localmente y se espera. No se cambia de cuenta ni de máquina. Solo con una suspensión confirmada puedes pedir `/llevar parcial <id>`; no equivale a terminar bien.
- **Con resultado:** `/llevar resultado <id>` solicita el manifiesto. Revisa la oferta antes de `/llevar recoger …`. Examina `/llevar archivos <id>` y el [parche en cuarentena](results.md). No se aplica al proyecto. Continuar requiere revisar el árbol, un nuevo resumen y otra aprobación.

## Antes del primer uso real

Consulta [el alcance y los pilotos pendientes](pilots.md) y el [registro del piloto en Google](pilot-google.md). Ni una simulación ni las pruebas escritas demuestran que un proveedor, repositorio, imagen o VM concretos funcionen. [Política de validación externa del repositorio](../development.md#validación-en-otra-máquina).
