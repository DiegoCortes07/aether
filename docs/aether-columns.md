# Distribución de columnas en Riel

Riel · Órbita distribuye el terminal entre la navegación, la conversación y el inspector. El diseño [Órbita](aether-designs.md) usa las mismas columnas; Horizonte y Colonia no tienen columnas, y de estos atajos solo la concentración (**Alt+2** o **F7**) cambia su pantalla. Cambiar una disposición altera la vista, no la conversación ni las sesiones.

## Presets y atajos

| Control | Disposición | Uso |
|---|---|---|
| **Alt+1** | Conversación · 18/64/18 | Radar, chat e inspector equilibrados |
| **Alt+2** o **F7** | Concentración · 0/100/0 | Solo chat y compositor a pantalla completa; repetir restaura las columnas previas |
| **Alt+3** | Supervisión · 28/44/28 | Más espacio para radar e inspector |
| **Alt+4** | Lectura · 0/75/25 | Chat amplio con inspector visible |
| **Alt+5** | Desarrollo · 20/55/25 | Radar e inspector más amplios que en Conversación |
| **Alt+[** | Alternar columna izquierda | Oculta o restaura el radar |

Los porcentajes describen el reparto relativo del espacio disponible, no un número fijo de caracteres. En terminales estrechos los paneles se ajustan al ancho y las vistas pueden priorizar el contenido activo.

## Divisores y presets propios

Arrastra un separador para cambiar el ancho de sus columnas. Riel conserva las posiciones personalizadas y permite guardarlas como un preset con nombre; vuelve a uno de los atajos **Alt+1…5** para restaurar una distribución conocida. El modo clásico tiene su propio comportamiento y no hereda preferencias exclusivas de Riel.

### Si no encuentras el chat o un panel

1. Pulsa **Alt+2** o **F7** para concentrarte en la conversación; vuelve a pulsarlo para recuperar la distribución anterior.
2. Pulsa **Alt+1** para restablecer una vista equilibrada.
3. Si el inspector no está visible, usa **F4** para recorrer sus vistas; la distribución de columnas no cambia qué datos observó el inspector.

Ver también [las vistas del inspector](aether-orbit.md), [uso de la terminal](aether-tui.md) y [selector de interfaz](aether-tui-commands.md#apariencia-paneles-y-archivos).

## Código fuente

- [Atajos del layout Riel](../src-tauri/src/tui/keys.rs)
- [Interfaz Riel y distribución](../src-tauri/src/tui/interface.rs)

[Índice de documentación](README.md)
