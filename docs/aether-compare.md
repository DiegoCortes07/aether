# Comparar respuestas ya capturadas

Si tienes dos respuestas a la misma pregunta, puedes medirlas localmente sin arrancar un agente ni llamar a un proveedor. Para encargar el trabajo a dos agentes en ramas separadas usa, en cambio, la [comparación de misiones](aether-comparison.md).

## Un par reproducible

Guarda estas dos líneas ficticias en un archivo UTF-8 llamado `respuestas.jsonl`. Mantén la pregunta, el modelo y los criterios iguales en las dos condiciones. No incluyas credenciales ni conversaciones privadas.

```jsonl
{"question":"¿Qué es una variable?","model":"demo-model","condition":"aether","answer":"Una variable nombra un valor que un programa puede consultar.","durationMs":1200,"expected":["valor","programa"],"score":4}
{"question":"¿Qué es una variable?","model":"demo-model","condition":"baseline","answer":"Es un nombre asociado a un valor.","durationMs":900,"expected":["valor","programa"],"score":3}
```

Desde la raíz del repositorio, reemplaza la ruta si guardaste el archivo en otra carpeta:

```sh
node scripts/aether-compare.mjs respuestas.jsonl
node scripts/aether-compare.mjs respuestas.jsonl --json
```

El ejemplo genera **un par**. La respuesta de AETHER tarda 300 ms más y contiene los dos términos; la de referencia contiene uno. Eso no demuestra que una sea más correcta. `score` es una valoración humana, no una nota generada por el script.

## Interpretar el informe

- El lector acepta uno o más archivos JSONL o matrices JSON. Requiere `question`, `model`, `condition` (`aether` o `baseline`) y `answer`. La pregunta se normaliza por espacios y mayúsculas; el modelo identifica el otro eje del par.
- Puedes indicar `durationMs` o marcas `startedAt` y `endedAt`. Sin duración utilizable no hay comparación de tiempo para ese registro. `source` permite anotar procedencia.
- `expected` es una lista de cadenas. Se usa la unión de ambos registros y se busca cada fragmento sin distinguir mayúsculas. Sin lista no se calcula cobertura. Las medidas de palabras, líneas, listas, código o referencias describen la forma, no la veracidad.
- Examina `issues` antes de usar medianas o sacar conclusiones. Una fila inválida, duplicada o sin pareja puede generar una incidencia **con código de salida 0**. Sin archivos o ante un archivo ilegible, la utilidad termina con código 2.

## Otro formato: `compare-responses.mjs`

El [comparador sencillo](../scripts/compare-responses.mjs) recibe un único JSON con `questions`. Cada pregunta lleva `withAether` y `withoutAether`, ambos con `response` y `durationMs`. No acepta el JSONL anterior como sustituto.

```json
{"questions":[{"question":"¿Cuánto es 2 + 2?","withAether":{"response":"Cuatro.","durationMs":800},"withoutAether":{"response":"4","durationMs":600}}]}
```

Ejecuta `node scripts/compare-responses.mjs ejemplo.json` para obtener una tabla de extensión y rapidez. Para más métricas o condiciones por modelo, usa [`aether-compare.mjs`](../scripts/aether-compare.mjs).
