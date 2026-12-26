# Acta de experimentos · pendiente de ejecución externa

Completa una copia privada fuera del kit. No incluyas secretos, mensajes, razonamientos internos, identificadores de cuenta, rutas personales ni registros en bruto. Refiere la evidencia por alias; el operador contrasta los ID completos solo en el entorno autorizado.

- SHA completo de origen del kit:
- Fecha y ventana UTC, plataforma, instantánea y versiones (SO, PowerShell, Node):
- Alcance autorizado, aislamiento, plazo, cuota y límite de intentos:
- Pruebas sin red (comando, salida, cantidad de pruebas y código de salida):
- Motivo de cualquier omisión:

## 1 y 2 · Registro por sesión

Duplica este bloque por variante, caso y apertura. Distingue el ID de la solicitud del ID de sesión y del turno. No uses un PID como prueba de identidad.

- Ejecutor, versión, protocolo, alias del caso, alias de la sesión y apertura:
- Modelo/perfil/esfuerzo solicitados → observados, origen y alternativa usada:
- Inicio y fin UTC, límite, resultado, consumo medido o desconocido:
- ¿Coinciden las tres huellas del caso? ¿Hubo otros cambios?:
- Continuación: mismo ID y palabra recordada sin reenviarla:
- Bloqueo de decisión / permiso nativo: tipo, ausencia de respuesta y de efectos:
- Cancelación: solicitud, último estado observado de cada hijo y de la raíz, procesos supervivientes:
- Caída: punto exacto del corte, efectos, reconciliación por ID o causa de incertidumbre:
- Solo Gentle: superposición A/B, catálogo antes/después y auditoría de escrituras; identidad y configuración de cada hijo, eventos de actividad y aislamiento entre sesiones:
- Solo AGY: continuidad de cuenta, solicitud de acceso o desconocido:
- Evidencia mínima (tiempo relativo → tipo de evento → alias de sesión/turno → observación externa):
- Si se usó el observador, contadores y señales finales, código de cierre o pérdida de contacto (sin mensajes):
- Resultado y limitación que impide avanzar:

## 3 · Verificación y crítica

- 3A: referencia al [acta de Cloud](cloud/acta.md) por cada intento, discrepancias y estado final sin promoción:
- 3B: instantánea sin red, versiones de Playwright y Chromium, huellas del generador y concordancia entre series:
- 3B: prueba de independencia del crítico, alias del agente y modelo efectivo. No compartas la clave ni el acta antes del juicio.

| Imagen | Sesión y evidencia de lectura | Dictamen fijado antes de revelar | Etapa revelada / huella | ¿Coincide? |
| --- | --- | --- | --- | --- |
| A | pendiente | pendiente | pendiente | pendiente |
| B | pendiente | pendiente | pendiente | pendiente |
| C | pendiente | pendiente | pendiente | pendiente |

## Decisión por capacidad

**Observado** requiere evidencia directa para esa versión. **Fallo** indica contradicción o efecto indebido. **Incierto** incluye una operación sin acuse suficiente: conserva el caso y no la repitas. **Pendiente** indica que no se ejecutó. Un caso inconcluso no cuenta como observado.

| Capacidad | Estado | Evidencia y siguiente paso |
| --- | --- | --- |
| Gentle Shell, perfiles e hijos | Pendiente | |
| Claude stream-json | Pendiente | |
| Codex app-server | Pendiente | |
| Codex exec y resume | Pendiente | |
| AGY ACP | Pendiente | |
| Cloud, SHA y plataformas | Pendiente | |
| Captura y repetibilidad | Pendiente | |
| Crítica independiente de imágenes | Pendiente | |

Una ruta de Codex no acredita la otra. Se necesita al menos una ruta completa por cada uno de los cuatro ejecutores y ambos resultados del experimento 3 para recomendar avanzar. Sin cobertura no habilites la ejecución desatendida: documenta el bloqueo y conserva el modo manual. Este registro nunca concede permisos ni aprueba una integración.
