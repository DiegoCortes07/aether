# Lugar de inicio del agente

Al iniciar un agente desde la pantalla de elección, elige primero **Este PC** o **Máquina virtual**.

## Este PC

**Este PC** sigue el flujo existente: elige el agente, el modelo disponible localmente y, cuando corresponda, su esfuerzo o perfil. La selección local sigue siendo la opción inicial.

## Máquina virtual

**Máquina virtual** conserva el agente, la carpeta absoluta del proyecto y la tarea original. No ofrece modelos locales: el agente usa la configuración de la máquina virtual preparada. AETHER abre la tarjeta de confirmación tipada de `cloud_machine` y espera una respuesta explícita antes de iniciar el trabajo. Rechazar o cerrar esa tarjeta no inicia un agente local ni cambia la elección a otro agente.

La opción aparece solo cuando puede conservarse la solicitud completa: una tarea directa o una misión sin handoff ni imágenes compartidas. No se ofrece para delegaciones ligadas a un handoff local, imágenes adjuntas, encargos en cola o tareas que requieren una confirmación de riesgo adicional. En esos casos verás directamente el selector local con el motivo.

El trabajo en la máquina virtual es independiente del inicio local; el resultado se consulta y devuelve mediante el flujo de Compute. Esta opción no autoriza iniciar, compilar, transferir ni descargar trabajo sin las confirmaciones que ese flujo requiere.
