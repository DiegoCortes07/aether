# Perfiles de recursos del coordinador

Los perfiles limitan cuántas tareas el coordinador admite a la vez según una muestra aproximada del equipo. Ayudan a evitar que las verificaciones compitan con el trabajo interactivo sin impedir que avance al menos una tarea; no limitan ni pausan procesos del sistema o verificaciones iniciadas fuera del coordinador.

## Uso

```text
aether-worktrees coordinate profile <nombre> [jobs cpu ram_mb disk_mb]
```

Los nombres válidos distinguen mayúsculas y acentos exactamente: `Silencioso`, `Equilibrado`, `Rendimiento`, `Nocturno` y `Personalizado`. `Personalizado` requiere los cuatro valores en el orden mostrado. Por ejemplo:

```text
aether-worktrees coordinate profile Equilibrado
aether-worktrees coordinate profile Personalizado 3 20 4096 8192
```

`jobs` es el máximo de tareas coordinadas simultáneas; `cpu` son puntos porcentuales libres reservados por tarea; `ram_mb` y `disk_mb` son presupuestos aproximados por tarea. El perfil es una política de admisión, no una cuota del sistema operativo.

## Presupuestos

| Perfil | Máximo de tareas | CPU libre por tarea | RAM por tarea | Disco libre por tarea |
|---|---:|---:|---:|---:|
| Silencioso | 1 | 50% | 2048 MiB | 4096 MiB |
| Equilibrado | 2 | 20% | 2048 MiB | 4096 MiB |
| Rendimiento | 8 | 15% | 1024 MiB | 2048 MiB |
| Nocturno | 4 | 20% | 2048 MiB | 4096 MiB |
| Personalizado | 1–64 | 1–100% | 128–1 048 576 MiB | 128–1 048 576 MiB |

Con margen, `Equilibrado` admite hasta dos tareas incluso si el sistema registra actividad reciente o no puede determinarla; su presupuesto de CPU conserva esa posibilidad. `Nocturno` eleva el techo a cuatro tareas para uso durante periodos de menor actividad, pero no detecta la hora ni programa tareas: la misma muestra de actividad conserva más margen cuando el usuario está ausente. La capacidad efectiva nunca excede `jobs`. Los perfiles fijos son valores iniciales explícitos, no aprendizaje automático.

## Cómo se estima la capacidad

La muestra consulta CPU ocupado (porcentaje del sistema), memoria disponible, espacio libre en el volumen de `<dir>` y actividad reciente. Cada métrica conocida reduce la capacidad según su presupuesto; la menor capacidad estimada prevalece. Cuando el usuario está activo, el cálculo reduce a la mitad el margen de CPU considerado libre y duplica los presupuestos de RAM y disco. Si no se conoce la actividad, se usa el margen conservador de equipo activo. Si una métrica no está disponible o resulta insuficiente para admitir varias tareas, la capacidad vuelve a una tarea: el coordinador permite progreso, pero evita inferir que hay margen para concurrencia.

| Sistema | CPU y memoria | Disco | Actividad |
|---|---|---|---|
| Linux de 64 bits | Contadores acumulados de `/proc/stat` en dos lecturas separadas por 80 ms; `MemAvailable` de `/proc/meminfo` | Espacio disponible del volumen de `<dir>` mediante `statvfs` | `mtime` reciente de `<dir>/activity` (hasta 120 s), escrito por la TUI |
| Linux de 32 bits | Los mismos contadores de CPU y memoria | Desconocido conservadoramente | `mtime` reciente de `<dir>/activity` (hasta 120 s), escrito por la TUI |
| Windows | Contadores del sistema `GetSystemTimes` en dos lecturas separadas por 80 ms; memoria física disponible de `GlobalMemoryStatusEx` | Bytes disponibles en el volumen de `<dir>` mediante `GetDiskFreeSpaceExW` | Última entrada del sistema mediante `GetLastInputInfo` (hasta 120 s) |

La captura de CPU bloquea brevemente durante su intervalo de 80 ms; no lanza procesos ni ejecuta comandos de shell. Cada lectura falla de forma independiente: un permiso insuficiente, archivo ausente, ruta no disponible o API que falla deja esa métrica como desconocida. La ruta Linux de disco usa un búfer nativo alineado y sobredimensionado, y solo lee los campos inicializados del prefijo documentado; en Linux de 32 bits la métrica se deja desconocida en vez de asumir un ABI. Linux necesita que la TUI actualice `<dir>/activity`; sin un marcador reciente, la actividad es desconocida y se aplica la reserva conservadora. Otros sistemas operativos quedan con métricas desconocidas y, por tanto, una sola tarea.

## Límites y cautelas

- La admisión solo cuenta trabajo que se registra en el coordinador. No controla ni mide en detalle las cargas ajenas, trabajos directos de agentes, memoria futura del proceso, escrituras temporales ni presión real de E/S.
- El porcentaje de CPU describe una ventana corta del equipo completo y puede cambiar inmediatamente después de la muestra. RAM y disco también cambian en paralelo; la reserva no es una garantía.
- `disk_free_mb` mide espacio disponible para el usuario en el volumen que contiene `<dir>`, no el tamaño estimado de la siguiente prueba.
- Un valor desconocido reduce concurrencia a uno, en vez de bloquear la cola. Si todas las métricas conocidas indican poco margen, una tarea aún puede avanzar; el coordinador no convierte la política aproximada en una garantía de seguridad del sistema.
- `Personalizado` acepta `jobs` de 1 a 64, `cpu` de 1 a 100 y RAM/disco de 128 a 1 048 576 MiB. Valores inválidos o perfiles con nombre incorrecto se rechazan.

## Si la capacidad parece menor de lo esperado

Consulta `aether-worktrees coordinate status` para ver el perfil, capacidad, métricas disponibles y trabajos en cola. En Linux, confirma que AETHER sigue escribiendo la marca local `<directorio-de-coordinación>/activity`; después de más de 120 segundos se considera desconocida. En Windows, la actividad usa el último ingreso del usuario. Si una métrica falta, el coordinador limita la concurrencia a una en vez de asumir margen. Cambia el perfil solo si quieres cambiar la admisión de solicitudes nuevas; no detiene tareas ya admitidas.

**Implementación:** `crates/aether-worktrees/src/resources.rs` y `crates/aether-worktrees/src/semaphore/coordinator/cli.rs`.
