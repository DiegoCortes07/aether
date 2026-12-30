# Lugar de inicio del agente

Al iniciar un agente desde la pantalla de elección, elige primero **Este PC** o **Máquina virtual**.

La ventana muestra los dos lugares, uno debajo del otro, y el agente aparece dentro del que tienes elegido. `↑` y `↓` cambian de lugar, `←` y `→` cambian de agente sin perder el lugar, y un clic sobre un lugar lo elige. La línea **Dónde** dice en cada momento dónde trabajaría el agente, y el borde inferior, qué hace `Enter` en ese lugar. En una terminal baja o estrecha los dibujos dejan paso a dos filas con las mismas opciones. El [prototipo](../prototipos/lugar-de-inicio.html) enseña ambas formas con cada agente.

## Este PC

**Este PC** sigue el flujo existente: elige el agente, el modelo disponible localmente y, cuando corresponda, su esfuerzo o perfil. La selección local sigue siendo la opción inicial.

## Máquina virtual

**Máquina virtual** conserva el agente, la carpeta absoluta del proyecto y la tarea original. No ofrece modelos locales: el agente usa la configuración de la máquina virtual preparada. AETHER abre la tarjeta de confirmación tipada de `cloud_machine` y espera una respuesta explícita antes de iniciar el trabajo. Rechazar o cerrar esa tarjeta no inicia un agente local ni cambia la elección a otro agente.

Una misión con handoff lo lleva completo, [adaptado al lugar donde se va a leer](../aether-handoffs.md#en-la-máquina-virtual). La tarjeta muestra el texto exacto que recibirá el agente. En este PC no se crea ninguna rama, carpeta ni archivo de handoff para esa misión.

La opción aparece solo cuando puede conservarse la solicitud completa. No se ofrece, y verás directamente el selector local con el motivo, si:

- hay imágenes compartidas o adjuntas;
- hay encargos en cola que empezarían con la misma elección;
- la tarea requiere una confirmación de riesgo adicional;
- el proyecto no tiene Git o ningún commit;
- el encargo depende de un cambio de AETHER que no está en un commit;
- el handoff pasa de 64 KB.

La máquina necesita un programa de Aether que reciba handoffs. Si es anterior, no se envía nada y se indica que ejecutes de nuevo el [instalador](vm-installer.md). Tampoco se envía si la carpeta cambió de commit desde que se propuso la misión: pídela otra vez.

El trabajo en la máquina virtual es independiente del inicio local; el resultado se consulta y devuelve mediante el flujo de Compute. Esta opción no autoriza iniciar, compilar, transferir ni descargar trabajo sin las confirmaciones que ese flujo requiere.
