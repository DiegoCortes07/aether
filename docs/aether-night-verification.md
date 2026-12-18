# AETHER: verificación nocturna del 18 de diciembre de 2026

Punto de partida: `e54e33b6`. Entorno: Windows, rama local `aether/mejora-nocturna-aether-f558f8`. Se probaron conversaciones sintéticas, servidores de memoria privados y repositorios nuevos sin remotos. Las integraciones de este informe corresponden **solo a esos repositorios de prueba**. No se integró ni publicó AETHER.

**Para retomar el trabajo:** `/missions` muestra las misiones de la ejecución actual. Tras reiniciar, usa `/diff <misión>` con el nombre o el ID antes de repetir un encargo. Comprueba el commit y el estado del árbol antes de confiar en una verificación. Un registro histórico no autoriza a intervenir.

## Del chat a dos ramas

1. **Cambiar de modelo.** Sol leyó una marca de un archivo de prueba. Tras quitar el archivo, Astra y OpenCode/DeepSeek la recuperaron del mismo chat. Después de una corrección y al volver a los modelos anteriores, apareció el valor nuevo: 6 respuestas, 12 mensajes almacenados. En otras pruebas se cerró el proceso entre turnos, alternando OpenAI y OpenCode/GLM.
2. **Elegir qué entregar.** Con «mis últimos 2 mensajes», el encargo incluía las dos instrucciones del usuario en orden, no las respuestas intercaladas, una instrucción anterior ni datos de otro chat. La vista previa coincidió con el archivo guardado. Las exclusiones se probaron por separado, sin aprobar las propuestas: no apareció historial ni se creó una misión.
3. **Seguir un encargo.** Un turno de Sol solicitó una sola misión. OpenCode cambió únicamente `tint.txt` de azul a violeta e hizo un commit. Se comprobó el proyecto de prueba con `--full`. Astra → Sol → Astra consultaron la misma misión: recibo del commit limpio, resultado no observado con un cambio local y el mismo recibo al restaurar el archivo. Tres preguntas, tres lecturas. Un recibo válido no equivale a aceptación.
4. **Vigilar dos agentes.** Dos terminales OpenCode simultáneas, dos identificadores y dos worktrees. Una misión cambió `sea.txt` y la otra `sun.txt`. Ambas pasaron de envío a cambios sin commit y después a commit. Al ensuciar cada árbol por separado, solo desapareció su recibo. La prueba cerró los procesos después de verificar: el código de salida de ese cierre no es una declaración de éxito del agente.
5. **Integrar solo lo comprobado.** La selección explícita de esas dos ramas produjo dos integraciones consecutivas. Se comprobaron los padres, los archivos, la ascendencia de ambos commits, `PALETTE_OK turquesa ambar`, el árbol limpio y la ausencia de remotos. En Windows quedaron directorios vacíos, señalados por la CLI y sin registro en Git.

## Cambios y pruebas observadas

Las cifras son de grupos focalizados que se solapan; no deben sumarse. Los hashes son commits de AETHER, no de las pruebas.

| Commit | Cambio | Evidencia |
| --- | --- | --- |
| `3cc9cdcf` | Si una página de Engram supera 64 KiB, se reduce la búsqueda de 5 a 3 y después a 1, sin cambiar de proyecto ni levantar el límite. | 77 pruebas locales y 4 comprobaciones con el servicio real. Los errores de otro tipo no activan esta ruta. |
| `0352c029` | Se reconocen los marcos vacíos emparejados que Codex 0.178.0 añade alrededor de llamadas MCP tipadas, no herramientas arbitrarias. | 33 pruebas locales, dos recorridos reales del puente y el cambio de modelo del paso 1. |
| `4c014e97` | Se distinguen entrega, terminal y evidencia de trabajo; la pantalla actual prevalece sobre el historial de la terminal. | 16 pruebas. Una respuesta que antes ocupaba 2.668 caracteres con límite 1.200 pasó a ser JSON válido dentro del límite. |
| `f569d437` | La aparición del editor de Codex durante el arranque ya no basta para enviar la primera tarea. | 29 pruebas. Tres diálogos reales de confianza: un aviso por ejecución, cero escrituras. También se comprobó el envío normal y su registro. |
| `cee8925e` | La prueba de contrato cubre páginas reales de memoria que no caben en una respuesta. | 6/6 en tres perfiles. Caso ancho: 164.790 → 82.626 → 462 bytes. Guardado explícito una vez, rechazo y voz sin escritura, recuperación tras reinicio, mismo ID no disponible en otro proyecto. |
| `122db462` | «Mis mensajes» cuenta turnos del usuario, no intervenciones del asistente. | Tres consultas reales, en dos idiomas y tras 62 intervenciones intercaladas. Sin marcas de otra conversación. |
| `4e9225c1` | El encargo indica que el texto literal procede del turno actual; no lo presenta como todo el objetivo anterior. | 6/6. Se conserva la frase «y el otro paso? mira, ahi ya tienes un error» sin inventar el paso ausente ni añadir permisos. |
| `6c77f13b` | Al adaptar un encargo a una carpeta sin Git, solo se sustituye el cierre generado, no una cita idéntica del historial. | 113 pruebas locales y cuatro comprobaciones específicas de carpeta, Git, citas y documentación. |
| `5f067ada` | La prueba de latencia espera una confirmación accionable, no solo una tarjeta visible. | Se reprodujo la carrera con 480 ms de demora. Las dos pruebas de latencia pasaron sin modificar la interacción de producción. |
| `22fb9115` | La integración fija el commit comprobado y vuelve a verificar el estado de los árboles antes de integrar y limpiar. | 62 pruebas del grupo previo al ajuste final del mensaje, una de regresión del mensaje, 11 comparaciones de salida y 23 escenarios de integración. Véase también la matriz de tres ramas. |
| `df1df1ac` | La prueba de inyección mide las rutas tal como se enmascaran y recortan realmente. | U6/U7: 10/10. Raíces de 50, 64, 68 y 121 caracteres dieron las mismas mediciones (64.198 y 65.819). No se amplió el límite ni se eliminaron controles. |
| `42c2eb9e` | «Sin pasarle todo el historial» no se interpreta como una solicitud de adjuntarlo. | 72 pruebas. Dos propuestas reales rechazadas: cero marcas privadas en las tarjetas y ningún lanzamiento. |
| `bf736a4f` | «Añade después el hash del recibo» ya no abre un segundo paso para el mismo dato. | 38 pruebas y tres lecturas reales sin repetición; antes había cuatro llamadas para tres preguntas. |
| `d7ec3189` | Se preservan negaciones con saltos de línea y exclusiones; una selección positiva más estrecha puede seguir siendo válida. | 88 pruebas. Dos propuestas reales adicionales, sin historial no pedido, ramas ni misiones. |
| `7ebada2b` | Solo se ofrece `/deliver` para la única terminal original que siga activa. | 46 pruebas. Tras cerrar un diálogo real sin responder: `not_delivered`, sin espera, ningún envío ni consejo obsoleto. |
| `094b1bd2` | Antes de la llamada de prueba se compara el texto permitido con la conversación de SQLite y la pregunta, sin reenviar la copia ni reintentar. | 40 pruebas locales. Dos secuencias de 10 procesos y 8 consultas de control: 28/28 entradas exactas y respuestas correctas. Otros 8 controles en la base. |
| `479f102c` | En consultas de varias misiones, se resumen sus estados antes de omitir las antiguas. La consulta individual no cambia. | 16 pruebas. Con dos agentes reales, antes cabían 1/1/1/2 misiones y ahora 2/2/2/2 con 1.200/2.000/4.000/12.000 caracteres. En 378 consultas individuales no cambió ni un byte. |
| `0a9b50c4` | `/missions` y `/diff` distinguen terminal, envío, espera y verificación. Un registro histórico no demuestra una rama actual, una carpeta no tiene rama aislada y una rama descartada no sigue activa. | 5 pruebas fallaron antes de la corrección. 142 pruebas del repositorio y 6 recorridos de pantalla pasaron después. Se acortó la ayuda de `/deliver` para que cupiera a 110 columnas y se eliminó la repetición del código de salida. |
| `13a94c5f` | Tras reiniciar, `/missions` explica cómo consultar un registro con `/diff` antes de repetir un encargo. Se mantiene el aviso independiente de vista parcial. | Dos fallos reproducidos antes del cambio; después pasaron 162 pruebas del repositorio y 7 recorridos de pantalla. Las 12 capturas previas se mantuvieron idénticas. |

### Teclado y pantalla

Se probó el chat compilado con el terminal en memoria de Ratatui y respuestas controladas. Se usó JSON de las dos misiones reales para `/missions` y `/diff`, además de casos de carpeta, historial, `/memory` y `/context`. Se comprobaron los argumentos y 12 pantallas de 120 o 190 columnas, sin llamadas al modelo. No se abrió el perfil interactivo de Windows: la aplicación normal se conecta al observador del usuario.

### Integrar desde el chat

`/merge` sigue un camino distinto de `aether-worktrees integrate`. Primero pasaron tres pruebas de Git con respuestas de revisión controladas. Después se lanzaron otras dos misiones reales de OpenCode/DeepSeek, con respuestas simuladas a las tarjetas de confirmación dentro del proyecto de prueba. La CLI de OpenAI hizo tres revisiones independientes; cada una recibió el criterio de aceptación y el cambio de una sola misión, con su rango exacto. El chat mostró el resultado como información, no como autorización.

- Responder «no» dejó la rama base intacta y no generó una entrada de integración.
- Crear `draft.txt` después de la revisión impidió integrar incluso al contestar «sí». Se conservó el borrador.
- Confirmar la otra rama integró solo `sun.txt`: `57f36db0`, padres `7093f30f` y `9a75f131`, `PALETTE_OK azul ambar`. Una entrada de auditoría y ambos worktrees conservados. Repetir la integración se rechazó sin una cuarta llamada.

### Cerrar y volver a abrir

Se despacharon dos misiones reales en un chat nuevo con una base SQLite privada y se cerró el proceso. Al abrirla desde dos procesos nuevos —primero con los árboles limpios y luego con un archivo sin seguimiento— se recuperaron la conversación activa y sus ocho mensajes. Había dos registros guardados y **cero misiones activas en esa ejecución**.

- Los cuatro resultados por nombre e ID coincidieron byte por byte en ambas aperturas. No se atribuyó a los registros un recibo, terminal o diff actual.
- Se rechazaron los 24 intentos de reenviar, integrar o descartar desde esos registros. Se conservaron archivos, commits, auditoría y mensajes. Abrir un chat nuevo y retomar el anterior recuperó exactamente la conversación.
- La lista vacía solo sugería despachar de nuevo. Ahora muestra cómo buscar el registro sin cargar encargos anteriores automáticamente. Las nueve pantallas nuevas cubren lista vacía, nombre e ID a 110, 120 y 190 columnas. La primera comprobación a 110 confundió un salto de línea con texto ausente: se comprobó la pantalla y se corrigió solo la lectura del marco de prueba.

## Qué se detuvo y por qué

- En una ejecución previa, GLM contestó con el valor anterior una vez. La base conservaba las dos correcciones en orden y al reanudar respondió bien. No se registraba entonces la entrada exacta del adaptador; **no hay prueba retrospectiva de la causa**. La comprobación de `094b1bd2` distingue en adelante proyección y respuesta, sin cambiar la pregunta ni hacer reintentos.
- Un arranque sin señales de disponibilidad agotó el plazo sin escribir. Los controles posteriores en carpetas nuevas sí entregaron una vez la tarea. Ante preguntas reales de confianza no se respondió. Una propuesta de laboratorio que mencionaba credenciales se detuvo antes de la confirmación y no creó rama.
- En tres ramas A/B/C, la base original llegó a integrar las tres pese a cambios durante la verificación de B. Con el cambio, 14/14 escenarios de merge y rebase: editar, generar un archivo, crear otro commit, fallar la prueba o entrar en conflicto detuvo la serie tras A. B se conservó y C no se intentó. Las versiones limpias llegaron a C; los archivos privados ignorados se conservaron.
- La comprobación independiente encontró fallos de preparación en una copia sin el contexto del repositorio: nueve también en la base y una prueba nueva con la misma preparación. Los diez casos exactos pasaron desde el checkout aislado. Para el cambio final de las listas de misiones, otra comprobación independiente confirmó 96 salidas múltiples idénticas y 156 con más misiones visibles, sin pérdidas de cobertura. Ni los controles de la copia ni las pruebas con proveedores sustituyen la verificación del proyecto.

## Cómo reproducir las comprobaciones

En la raíz de la rama, con la CLI compilada desde esta versión y sin cambios locales:

```text
aether-worktrees verify --quick
aether-worktrees verify --full
```

Cada nivel usa el paso correspondiente en [la configuración del proyecto](../.aether/project.json). La CLI instalada al principio de la noche no reconocía la clave `build`; se usó el binario de esta rama sin cambiar la instalación. En Windows, el grupo Node de la comprobación rápida pasó 138 casos y omitió 3 exclusivos de POSIX (reparación y asignación de bits de ejecución, y enlaces). La última ejecución de `--quick` en `13a94c5f` terminó en 80,72 s, con el árbol limpio y sin fallos.

El recibo de cierre se genera **después** de este documento: `git rev-parse --git-path aether-last-verify.json`. Contrastar su `commit` con `git rev-parse HEAD`, `level: full`, `completeRun: true`, `passed: true`, `dirty: false` y `failedTests: []`.

Para aislar una regresión sin lanzar proveedores, se pueden usar estos filtros en vez de repetir la verificación completa:

```text
cargo test --manifest-path src-tauri/Cargo.toml --lib mission_status
cargo test --manifest-path src-tauri/Cargo.toml --lib synthetic_reopen
cargo test --manifest-path src-tauri/Cargo.toml --lib handoff
cargo test --manifest-path src-tauri/Cargo.toml --lib memory_tests
cargo test --manifest-path src-tauri/Cargo.toml --lib tui::commands::direct::tests::
cargo test --manifest-path crates/aether-worktrees/Cargo.toml --test integrate
```

Las pruebas con servicios y agentes reales se ejecutaron aparte y solo sobre datos de laboratorio. Los filtros anteriores no ejecutan las pruebas opcionales con proveedores ni los programas temporales de la sesión. Para repetir el recorrido, crea un repositorio sin remotos, configura una prueba local para cada variante válida y asigna un archivo diferente a cada misión. Compara `mission_status` con y sin ID, verifica cada commit, ejecuta primero `aether-worktrees integrate --dry-run --only <rama-a> --only <rama-b> --verify full` y limita cualquier `--apply` al repositorio de prueba. No lo ejecutes sobre esta rama de AETHER.

Referencias: [memoria](verifiable-memory.md), [continuidad del chat](portable-conversation.md), [encargos](aether-handoffs.md), [estado de misiones](aether-dispatch.md) e [integración](aether-worktrees.md).
