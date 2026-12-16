# Cuota de AGY en Windows: opciones seguras

Aether **no sondea `agy usage` en segundo plano por defecto**. El programa puede abrir una ventana de terminal propia y el resultado de una ejecución de prueba no basta para declarar seguro cualquier lanzamiento futuro. Si solo quieres ver la cuota cuando usas AGY, conserva el comportamiento predeterminado. Si quieres integrarla, elige conscientemente una opción de las [instrucciones de configuración](aether-setup.md); no hay que tocar código ni volver a ejecutar una sonda manual como paso de instalación.

## Elegir cómo obtener la lectura

| Opción | Cuándo usarla | Comportamiento y cautela |
|---|---|---|
| Sin integración (predeterminada) | No quieres ventanas ni sondeos adicionales. | Aether muestra `sin datos` para la cuota AGY. No es cero ni significa que la cuenta no tenga cuota. |
| Línea de estado de AGY | Quieres que la lectura aparezca mientras AGY está abierto. | La integración opcional modifica solo `statusLine` en `~/.gemini/antigravity-cli/settings.json`. `aether agy-quota install` muestra el cambio y pregunta antes de escribir; crea un respaldo y conserva/encadena tu línea de estado propia. `uninstall` restaura el valor anterior. |
| Actualización bajo demanda | Necesitas una lectura ocasional fuera de la línea de estado. | `aether agy-quota refresh` solicita `agy usage --json` una vez cuando no hay una lectura reciente. Esta ruta requiere habilitación explícita mediante `AETHER_AGY_USAGE_ON_DEMAND=1`; no activa un sondeo permanente. El comando puede iniciar una terminal de AGY, así que úsalo solo cuando aceptes ese posible efecto visible. |

El sondeo periódico interno permanece apagado (`agy_usage::ENABLED = false`): la integración bajo demanda y la línea de estado son alternativas explícitas, no una excepción que active la vigilancia automática. En la [matriz](adapters.md), la cuota aparece como `sin datos` mientras no exista una lectura; cuando el camino `usage_cmd` está habilitado y aporta datos, no se deben confundir las cifras con una lectura de `agy` garantizada en todo momento.

## Qué se comprobó y qué no

Una comprobación manual realizada en una instalación de Windows mostró que el comando autenticado de uso podía terminar con JSON correcto, y que una de cinco ejecuciones de una forma de lanzamiento GUI observó una ventana nueva de Windows Terminal. Las otras ejecuciones fueron silenciosas; esa diferencia **no prueba ausencia universal** de ventanas ni determina causalidad del proceso. Fue una prueba acotada y no el camino de producción completo de Aether: usó el ejecutable nativo con `usage --json`, salida a archivos temporales y un lanzador diagnóstico, mientras el código de producción deshabilitado usa otra forma de invocación.

Consecuencia operativa: no concluyas «es invisible» porque una lectura funcionó o porque varias ejecuciones no mostraron ventana. No automatices `agy usage` repetidamente para averiguar si podría abrir una ventana. La decisión segura por defecto es mantener el sondeo apagado y usar la línea de estado o la actualización manual solo cuando aceptes su efecto.

No se reproducen valores de cuota, información de cuenta, títulos de ventana ni rutas locales. La observación de un indicador visible y las limitaciones de una ejecución puntual no constituyen una prueba de compatibilidad para otras versiones de Windows, AGY, cuentas o configuraciones.

## Uso y restauración

1. Comprueba en Aether que el estado actual es `sin datos` o revisa la antigüedad de la lectura; no interpretes una ausencia como límite disponible.
2. Si quieres la línea de estado, usa el instalador/desinstalador de `aether agy-quota` desde una consola normal y lee cada confirmación. Antes de aceptar, revisa qué archivo de configuración modificará.
3. Para una lectura puntual, define `AETHER_AGY_USAGE_ON_DEMAND=1` solo en el entorno donde ejecutarás `aether agy-quota refresh`; revisa la ventana y el resultado. Quita la variable cuando ya no la necesites.
4. Si quieres retirar la línea de estado, ejecuta `aether agy-quota uninstall`. El comando conserva/restaura el valor previo en vez de dejar una configuración inventada; no borres manualmente el respaldo.
5. Si AGY no está instalado, no está autenticado o devuelve un error, deja la lectura como no disponible. No vuelvas a instalar/configurar credenciales para reparar un panel de solo lectura.

La actualización bajo demanda reutiliza una lectura reciente si tiene menos de cinco minutos; un resultado antiguo no equivale a una lectura en tiempo real. La propia ayuda `aether agy-quota --help` y el mensaje de confirmación de la versión instalada prevalecen si el comando cambia.

## Si algo no funciona

- **No aparece cuota:** revisa si instalaste y activaste la línea de estado, o si permitiste la variable de entorno para la actualización bajo demanda. Consulta fuente y antigüedad; nunca reemplaces `sin datos` por 0 %.
- **Aparece una ventana:** puede ser efecto del CLI de AGY; cierra o conserva la ventana según lo que muestre, y desactiva futuras actualizaciones bajo demanda. No asumas que la TUI la lanzó o que una lectura posterior será invisible.
- **El instalador pregunta por configuración existente:** no aceptes una sustitución que no entiendas. El proceso debe respaldar y restaurar la configuración original al desinstalar.
- **El JSON es erróneo o está vacío:** verifica que el CLI está instalado y autenticado; no compartas stdout/stderr sin revisar posibles datos identificativos.
- **Quieres eliminar toda configuración de AGY:** Aether solo administra la integración de cuota. Usa el desinstalador de Aether para su línea de estado, y los mecanismos propios de AGY para otras preferencias.

Referencias: `src-tauri/src/agy_usage.rs` (sondeo periódico deshabilitado y reintentos), `src-tauri/src/setup/agy.rs` y `src-tauri/src/tui/commands/setup_console.rs` (instalar/desinstalar/actualizar y respaldo), [capacidad de cuotas](adapters.md) y [configuración](aether-setup.md). Esta guía omite datos de máquina, procesos, cuentas y resultados crudos.
