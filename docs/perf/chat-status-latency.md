# Estado de los agentes: latencia del chat

En el [chat general sin selección](../assistant.md#consultar-el-estado-sin-esperar-al-modelo), «¿Qué agentes están activos y en qué proyectos?» pasó de **cinco lecturas y una llamada al modelo a cero de ambas**. El motor ya tenía la evidencia necesaria. No es una aceleración del modelo ni de todas las preguntas.

## Comparación con cuotas reales

El 16 de diciembre de 2026 se comparó la base `0768136` con `9e2ce28` en Windows. Una muestra por combinación de versión, pregunta y configuración; tiempos de inicio a fin de `Aether::say`, sin el pintado de la TUI. Las columnas de inventario miden la pregunta anterior. El control pide una explicación: «Según el último estado observado, ¿qué proyecto requiere mi permiso y por qué? Responde en una frase, sin usar herramientas.»

| Configuración | Inventario antes | Inventario después | Control antes | Control después |
|---|---:|---:|---:|---:|
| OpenCode · `opencode-go/deepseek-v4.1-flash` | 9,549 s | 5,69 ms | 9,106 s | 18,140 s |
| Codex · `gpt-6.3-astra` (high) | 8,576 s | 5,94 ms | 8,010 s | 7,045 s |
| Anthropic API · `claude-haiku-5-5` (medium) | 2,883 s | 5,38 ms | 1,423 s | 2,001 s |

**Qué se conservó.** Dos sesiones sintéticas de Gentle Shell, con trazas y proyectos separados. Antes, las tres respuestas identificaron los proyectos, la edición de `index.md` y la espera de permiso. Después, las tres configuraciones dieron la misma respuesta local:

> Sesiones principales · último estado observado en las últimas 2 h (2):
> - Gentle Shell (Claude) · Luna: esperando tu permiso (hace 8 s)
> - Gentle Shell (Codex) · Atlas: ejecutando Edit en index.md (hace 4 s)

Antes se registraron `agent_tree` y cuatro `session_read` (índice y tramo final de cada sesión). Para el inventario, Codex informó 46 463 tokens de entrada y Anthropic 24 343; OpenCode no informó el consumo. Después no salió ninguna solicitud al proveedor. Los tiempos locales no sirven para ordenar los modelos por velocidad.

**Control.** En ambas versiones se hizo una llamada real y ninguna lectura con herramientas. Las seis respuestas señalaron Luna y la autorización pendiente, aunque no todas respetaron la extensión pedida. OpenCode y Anthropic tardaron más en la segunda medición. La entrada fue del mismo tamaño en las dos versiones donde se pudo medir. Las llamadas no fueron simultáneas ni se igualaron cachés: una muestra no permite atribuir al cambio las diferencias de latencia remota.

## Comprobación repetida sin red

25 pares por pregunta, alternando el orden de las versiones y reiniciando los datos en cada turno. Milisegundos por turno; p50 y p90 por rango más próximo. El proveedor simulado valida y guarda la solicitud y devuelve un texto fijo, por lo que su tiempo incluye esa escritura cuando se usa.

| Pregunta | p50 antes → después | p90 antes → después |
|---|---:|---:|
| Agentes activos y proyectos | 31,70 → 4,78 | 50,44 → 6,12 |
| ¿Qué agentes esperan mi permiso? | 29,24 → 4,90 | 38,05 → 5,74 |
| ¿En qué proyectos están trabajando mis agentes? | 31,15 → 5,19 | 43,94 → 8,30 |
| Control con explicación | 26,46 → 23,53 | 31,11 → 31,75 |
| Hola | 23,37 → 23,42 | 28,74 → 31,12 |

Los 75 inventarios locales mostraron las sesiones esperadas sin modelo ni herramientas. Los 50 pares de control conservaron la respuesta simulada y el contenido enviado al proveedor, normalizando las fechas y el orden de los registros simultáneos.

## Alcance y comprobación local

Para aislar el motor se usó una prueba temporal en copias de ambas versiones, con memoria nueva, precarga habilitada, respuesta JSON y sin proveedor de respaldo. No se midió el transporte MCP nativo ni una máquina con sesiones reales. Hubo nueve llamadas reales en la tabla y dos controles adicionales en el piloto. El ensayo de cuotas no se ejecuta en la suite.

Para comprobar el comportamiento sin gastar cuota, desde `src-tauri` ejecuta `cargo test --lib -- aether::tests::status_brief:: first_provider_request_does_not_wait_for_host_discovery`. Las pruebas cubren también sesiones ocultas, datos del host vencidos y preguntas que necesitan el flujo habitual. No reproducen los tiempos de la tabla.
