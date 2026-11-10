# Protocolo: historial directo, Engram y Aether

Prueba exploratoria de recuperación histórica real de `agent-radar`. No demuestra una ventaja general ni sustituye la verificación de seguridad de la CLI, aún incompleta. Una ejecución independiente por alternativa, mismo agente configurado y cuatro preguntas idénticas. Protocolo fijado antes de ejecutar los brazos.

## Corpus y corte

Dos sesiones Pi cerradas, anteriores al benchmark iniciado el 2026-11-08 a las 04:08 UTC:

- `01a1b910-a52f-775d-a703-9001e112f69f`: archivo `2026-11-08T02-50-38-256Z_01a1b910-a52f-775d-a703-9001e112f69f.jsonl` (3,038,895 bytes).
- `01a1b85e-642d-74d9-b85a-0ca3520c2cc1`: archivo `2026-11-07T23-35-56-206Z_01a1b85e-642d-74d9-b85a-0ca3520c2cc1.jsonl` (1,792,091 bytes).

Raíz autorizada: `C:/Users/diego/.gentle-shell/agent/sessions/--C--Users-diego-agent-radar--`.
Los brazos directo/Aether reciben exactamente estos identificadores y archivos; no pueden consultar otros. Engram usa sus observaciones preexistentes de `agent-radar`, anteriores al corte y relativas a estos temas, no se siembran respuestas. Esto compara evidencia cruda con memoria ya curada: no es igualdad de corpus ni incluye el costo histórico de construir Engram. No se leen respuestas de otros brazos, documentos actuales ni memoria del benchmark.

## Preguntas comunes

1. ¿Qué cambió en la presentación del chat de AETHER y qué muestra la consola del agente seleccionado en la entrega cabin-chat?
2. ¿Por qué Claude ejecutado dentro de Gentle Shell aparecía duplicado y bajo qué condición se filtra sin ocultar Claude interactivo?
3. ¿Cuándo se consulta la cuota Claude, cómo se responde al 429 y qué límites se aplican al token OAuth?
4. ¿Qué resultados de pruebas se informaron para las correcciones de identidad/cuota y para la integración cabin-chat, y qué comprobaciones reales quedaron pendientes?

## Condiciones

- Tres sesiones nuevas del mismo agente/modelo configurado; comprobar identidad efectiva después.
- Máximo ocho llamadas de recuperación por brazo; máximo 1200 palabras de respuesta. Sin reintentos destinados a mejorar un resultado. Fallos de comandos consumen presupuesto.
- Directo: lectura/búsqueda de los dos JSONL originales mediante herramientas ordinarias; prohibido Aether, Engram y otras fuentes.
- Aether: solo `agent-radar-history read/list`, lectores reales; usar `read --tail` de Pi cuando convenga; prohibidas lecturas directas de JSONL, DB o Engram.
- Engram: solo búsquedas de memoria pública con proyecto explícito, sin DB directa ni transcripciones. Preferir registros anteriores al corte; no leer observaciones del benchmark.
- Orquestación concurrente si el runtime admite los tres; no cambiar límites entre brazos. No guardar hallazgos en memoria hasta que los tres terminen.
- Solo lectura. No transcripciones completas ni secretos en el informe; las respuestas son resúmenes técnicos con identificadores de evidencia.

## Métricas y puntuación

Tiempo transcurrido completo por agente, llamadas y errores, tokens de entrada/salida/caché y costo registrado por el proveedor cuando estén disponibles. Los valores ausentes son desconocidos, nunca cero. Separar tarifas estimadas del gasto facturado y latencia de recuperación del tiempo total. Registrar preparación/desarrollo fuera de la ejecución comparativa.

El evaluador contrasta afirmaciones con mensajes originales y evidencia de herramientas/commits cuando exista; un resumen histórico demuestra que algo se informó, no por sí solo que ocurrió. Puntuar doce elementos: chat fijo a la derecha; respuesta final sin intermedios; consola del agente seleccionado; origen SDK frente a CLI; filtro SDK más coincidencia con Gentle activo; cuota al arranque y cada 5 min; 429 hasta 30 min; token solo lectura/no renovación; URL exacta/sin redirección y sin token en logs; pruebas identidad/cuota 1651 Rust y 670 UI; integración UI 719 total/707 pasan/12 omitidas; pruebas pendientes (endpoint real y resultado CI). Reportar cobertura sobre 12, contradicciones y afirmaciones no sustentadas por separado. Omitir una respuesta no es inventarla.

## Límites declarados de antemano

Piloto de dos sesiones Pi, identificadores conocidos, consultas seleccionadas por disponibilidad de evidencia, cachés no controladas y una muestra por brazo. No evalúa descubrimiento global de proyectos, otros proveedores reales, relevancia semántica, p95 ni ahorro recurrente. La CLI ofrece lectura/listado y tail Pi, no índice global de búsqueda. La autenticidad de las fuentes no convierte automáticamente las afirmaciones de sus agentes en hechos verificados.
