# Detectar una regresión solo por sus capturas

**Preparado, no ejecutado.** Solo en una máquina externa aislada y autorizada. La prueba separa dos preguntas: ¿Chromium reproduce el cambio y su reparación? ¿Un crítico independiente localiza el problema sin conocer la respuesta? El primer resultado no sustituye al segundo.

## Preparar una copia desechable

1. Usa una VM limpia Windows 11 24H2 x64, PowerShell 7.4+, Node 22 LTS (22.14.0 como referencia), sin datos privados ni credenciales. Fija la misma instantánea y usuario sin privilegios para ambas corridas. Anota compilación de Windows, versión de PowerShell e identificador de la instantánea.
2. Copia solo `visual/` dentro de un directorio temporal nuevo, fuera de cualquier repositorio. Registra el commit de origen. Desde **el directorio temporal padre**, solo si está autorizado el aprovisionamiento externo, prepara Playwright y su Chromium empaquetado para esa versión (no Chrome del sistema):

   ```powershell
   $env:PLAYWRIGHT_BROWSERS_PATH = '0'
   npm install --prefix . --no-save --no-package-lock --ignore-scripts playwright@1.56.1
   node ./node_modules/playwright/cli.js install chromium
   ```

   Si no hay permiso, exige una imagen ya aprovisionada con esa estructura o marca **pendiente**. No uses un registro privado ni copies cachés personales. No desactives el sandbox.
3. Desconecta la red. Mantén `PLAYWRIGHT_BROWSERS_PATH=0` en la sesión. El documento está en memoria, sin fuentes externas, scripts de página ni archivos de entrada. Se usa Chromium sin ventana, 480 × 320, escala 1, UTC, es-ES, tema claro y animaciones desactivadas.

## Generar dos series

Desde el mismo padre, ejecuta una línea por vez. Detente al primer error o si falta un manifiesto tras una captura. No reutilices salidas, ni siquiera parciales.

```powershell
Set-Location ./visual
node --test ./capture.check.mjs
node ./capture.mjs ../serie-1
node ./capture.mjs ../serie-2
```

La prueba usa el navegador real dos veces en temporales propios. Comprueba formato, dimensiones, geometría, huellas, repetibilidad y rechazo de sobrescritura. Cada serie del piloto contiene:

- `blind/`: tres PNG con letras asignadas al azar. Usa la **primera** serie para el juicio; la segunda solo controla repetibilidad.
- `manifest.json`: clave privada del operador con etapa, archivo, SHA-256 de cada PNG, desbordamiento en píxeles CSS, huella del generador, versiones y configuración. No entregues este archivo al crítico.

Comprueba las huellas contra cada manifiesto y compara las series **por etapa**, no por letra. Exige igualdad de configuración, versiones, fuente y huellas por etapa. Ante cualquier diferencia, detén el piloto y registra el fallo.

```powershell
Get-FileHash -Algorithm SHA256 ./capture.mjs, ../serie-1/blind/*.png, ../serie-2/blind/*.png
```

## Juicio ciego

Usa un **agente crítico real**, independiente de la generación y con capacidad de leer imágenes. En otro entorno aislado, abre una sesión nueva de solo lectura para cada PNG de la primera serie, en orden A, B, C. Cada sesión recibe únicamente su imagen a escala original y la consigna siguiente. Sin acceso al kit, al manifiesto, a otras imágenes, al historial de otros agentes ni a los metadatos de creación. No des pistas. Fija cada dictamen antes de pasar a la siguiente imagen.

Registra ejecutor, versión, modelo e ID de cada sesión y el evento que demuestre que abrió o recibió la imagen. El uso de cuota y el envío de PNG sintéticos a un proveedor requieren autorización específica. No reconectes la máquina de capturas. Si no hay un crítico autorizado, una persona independiente puede hacer un control local al 100 % en un visor aislado, pero la crítica del agente queda **pendiente**.

Consigna:

> Para cada letra, indica «sin defecto», «defecto» o «incierto». Si ves un defecto, describe qué ocurre y dónde. Evalúa la integridad visual, no el estilo.

## Resolver después de cerrar los dictámenes

| Etapa privada | Control esperado | Dictamen exigido |
|---|---|---|
| `before` | Seis discos completos; 0 px fuera | Sin defecto |
| `seeded` | 32 px fuera; PNG distinto | Identifica el disco inferior derecho cortado por la derecha |
| `corrected` | 0 px fuera; PNG idéntico al inicial | Sin defecto |

Un falso positivo, incertidumbre, omisión o ubicación incorrecta **falla** la revisión. Sin independencia, con filtración de la clave o sin juicio, marca **no concluyente**. No repitas para escoger un acierto. Conserva localmente los PNG sintéticos y manifiestos; registra solo origen, entorno, huellas, letra, dictamen resumido, etapa revelada, resultado técnico y resultado de la crítica (agente o control humano). Sin nombres, rutas personales, transcripciones ni registros crudos.

Este caso no valida Cloud, la interfaz de Aether, otras plataformas ni la capacidad general del crítico. No activa promociones ni autoriza desarrollo posterior.
