# Contrato de ejecución v1

`aether-run` valida recetas, permisos, aprobaciones y decisiones de ejecución sin guardar estado ni iniciar procesos. Es la frontera común para los futuros adaptadores; este crate no es un scheduler ni selecciona máquinas, proveedores o herramientas.

## Camino mínimo

1. Analizar JSON de receta con `Recipe::parse`; las claves desconocidas y valores inválidos fallan.
2. Construir y validar por separado un `Permit`; no sustituye ni amplía los límites de la receta.
3. Congelar los bytes de la petición en el llamador. Vincular la aprobación con esos mismos bytes y con `ApprovalBinding`.
4. Dar a `decide` una instantánea validada del `Run`. Aplicar `StartAttempt` en el dueño de estado; esta respuesta no despacha por sí misma.

## Reglas que fija el tipo

| Área | Contrato |
|---|---|
| Receta | Solo versión 1; `steps[].run` es argv, no texto de shell; `cwd` es relativo; nombre, pasos, límites, reintentos y salidas tienen topes. |
| Límites | `timeSecs` y `logMb` son obligatorios y positivos. `idleSecs` y `recheckSecs`, si aparecen, también son positivos. `recheck` junto a `effects: external` se rechaza. |
| Claves | Las estructuras JSON de receta, permiso, aprobación y ejecución rechazan claves desconocidas. Los cambios incompatibles requieren otra versión. |
| Aprobación | `Approval::bind` calcula SHA-256 sobre los bytes exactos que entrega el llamador. `matches` vuelve a exigir los bytes, compara proyecto, SHA completo de origen, destino exacto, huella de receta y límites, y rechaza al llegar a `expiresMs`. No normaliza ni reconstruye el documento. |
| Permiso | Es independiente de la receta. Ni la receta ni un intento pueden ampliar los efectos autorizados por el permiso; ambas capas limitan tiempo y reintentos. |
| Decisión | `decide` es pura. Una ejecución o intento incierto se queda en `Hold`; una incertidumbre no se interpreta como fin o fallo. Los efectos externos, agotamiento de tiempo o reintentos requieren intervención. No devuelve nombres de ejecutores ni órdenes. |
| Identificadores | Run: exactamente 32 hex minúsculas. Commit: exactamente 40 hex minúsculas. Intentos: consecutivos y empiezan en 1. El `epoch` inicial es 1 o mayor. |

## API pública

- Parseo y hash: `Recipe::parse(&str)`, `Recipe::validate()`, `sha256(&[u8]) -> String`.
- Datos validados: `Recipe`, `Step`, `Output`, `Limits`, `RetryBudget`, `Permit`, `ApprovalBinding`, `Approval`, `Run`, `Attempt`.
- Estado y resultado: `Run::new` (epoch 1), `RunState`, `Desired`, `AttemptState`, `FailureClass`, `DecisionInput`, `Decision`, `decide(&DecisionInput) -> Decision`.
- `Approval::bind(bytes, binding, expires_ms)` crea la huella. `Approval::matches(bytes, binding, now_ms)` verifica los mismos bytes y contexto.

Persistencia, control de concurrencia, transporte, despacho, recolección de resultados y políticas de usuario quedan fuera del contrato. El consumidor conserva `Run` y ejecuta una transición solo después de aplicar su propia coordinación durable.
