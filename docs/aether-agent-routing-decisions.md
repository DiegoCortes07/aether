# Cómo se recomienda un agente

El router produce una **recomendación**, no un lanzamiento automático ni un compromiso de disponibilidad. Clasifica las palabras de la tarea y busca el primer programa iniciable de su cadena. Antes de aceptar, comprueba agente, destino, modelo y perfil que aparecen en la tarjeta; la sesión no comienza hasta la confirmación correspondiente.

## Cadenas actuales

| Tarea detectada | Orden de búsqueda |
|---|---|
| Interfaz, frontend, UI o TUI | Claude Code → Gentle Shell → AGY → Codex → OpenCode |
| Backend o refactor | Gentle Shell → Claude Code → AGY → Codex → OpenCode |
| Documentación | Claude Code → Gentle Shell → AGY → Codex |
| Búsqueda | Claude Code → AGY |
| Revisión | Gentle Shell → Claude Code → AGY → Codex |
| General | Claude Code → Gentle Shell → AGY → Codex → OpenCode |

La clasificación cuenta coincidencias del texto; las menciones fuertes de interfaz y revisión pesan más, y un empate favorece interfaz, revisión, refactor y backend, en ese orden. Por ejemplo, «revisa el backend» puede resultar en una recomendación de revisión. La clasificación no interpreta el alcance como una persona: redacta el objetivo y restricciones claramente, y corrige la selección si la tarjeta no coincide.

El router usa las opciones disponibles del host y omite programas que no puede iniciar. Si ninguna opción de su cadena está disponible, puede recurrir a otro programa iniciable que conozca el host. «Alternativa» significa que la opción preferida no estaba disponible, no que el programa alternativo sea equivalente. AETHER no instala CLIs ni configura cuentas o permisos.

## Proveedor, modelo y esfuerzo

La elección del programa y el modelo son decisiones diferentes. Una selección del modelo debe estar dentro del catálogo expuesto por el programa, excepto OpenCode, cuyo catálogo depende de su propia configuración. El texto de modelo se valida antes de enviarlo al host. Los nombres no válidos o las opciones de esfuerzo no admitidas impiden el lanzamiento; usa el selector y los valores que muestra el proveedor.

Cuando la propuesta incluye varias alternativas, revisa cada pestaña del selector, la tarea común y los modelos concretos; modificar una elección retira la confirmación anterior y exige revisar la nueva propuesta. Una elección explícita del usuario tiene prioridad sobre la sugerencia del router, pero no omite los controles ni la tarjeta final. El aviso de la tarjeta distingue modelo seleccionado de modelo realmente observado después de iniciar.

## Gentle Shell y perfiles

Un perfil es una entrada guardada de Gentle Shell, no una receta universal de AETHER. El selector consulta los perfiles disponibles en el archivo de configuración actual; solo recomienda/acepta nombres presentes. Cuotas y perfiles visibles pueden cambiar cuando el usuario o Gentle Shell modifica ese archivo. Si la lista está vacía o el JSON no se puede leer, AETHER no inventa un perfil.

La recomendación de perfil considera el tipo de trabajo, los perfiles cargados y lecturas de cuotas que existan. Una cuota ausente no significa cuota disponible. Elige el perfil sugerido solo si aparece y coincide con tu presupuesto y el trabajo; también puedes elegir otro perfil existente o cancelar. Si el host rechaza la selección, revisa la razón y repite el selector después de corregir la configuración: no confundas la recomendación con un cambio ya aplicado.

Para reducir gasto explícitamente, pide que use un perfil económico disponible. No se activa un modo de bajo uso de forma silenciosa ni se garantiza que una cuota alcance para terminar. Los límites de cuota pertenecen al proveedor; revisa su estado fuera de AETHER cuando necesites datos actuales.

## Cuándo revisar una recomendación

- La tarea contiene términos de varias categorías: explica qué resultado priorizas.
- El programa propuesto muestra una alternativa o un modelo desconocido: selecciona una opción visible y confirma su proveedor.
- No aparece la CLi o el perfil: consulta `/setup`, `/profile` o el host; no compartas claves en el encargo.
- Para dos agentes, usa una solicitud de comparación, que les asigna una tarea compartida y requiere revisar ambas opciones por separado.

## Fuentes

- [Recomendación y cadenas](../src-tauri/src/aether/dispatch/router.rs), [catálogos de modelos y cuotas](../src-tauri/src/aether/dispatch/models.rs), [perfiles cargados](../src-tauri/src/terminal/gentle_profiles.rs)
- [Lanzamiento de agentes](aether-dispatch.md) · [perfiles](aether-gentle-shell-profiles.md) · [proveedores](aether-providers.md)

[Índice de documentación](README.md)
