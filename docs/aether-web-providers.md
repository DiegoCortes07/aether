# Proveedores de búsqueda web

Aether guarda las preferencias en su carpeta de datos privada (`web-search/web-search.json`). El archivo conserva solo el modo, el proveedor preferido y, si se configura, la ruta a un archivo de clave. **La clave nunca se pega en el chat ni se copia a esta configuración.**

## Opciones

| Ajuste | Valores | Comportamiento |
|---|---|---|
| Modo | `ask`, `always`, `local` | Preguntar antes de buscar, permitir búsquedas solicitadas o bloquear la salida web. El modo `local` y `AETHER_OFFLINE=1` bloquean también la prueba de conexión. |
| Proveedor | `auto`, `exa`, `tavily` | `auto` prefiere la búsqueda nativa. Si no existe, usa Tavily con la ruta guardada, `TAVILY_API_KEY_FILE` o `TAVILY_API_KEY` (en ese orden); sin clave usa Exa. Con «siempre», un error transitorio agotado permite probar una alternativa y se informa del cambio. |
| Clave Tavily | Ruta a archivo local | Debe ser absoluta; en Unix el archivo no puede ser legible por grupo u otros usuarios. No se admiten rutas UNC. |

Las instalaciones anteriores pueden seguir usando `TAVILY_API_KEY_FILE` o `TAVILY_API_KEY` cuando no se eligió una ruta en los ajustes. Una ruta guardada en Aether tiene precedencia; seleccionar Exa explícitamente ignora las variables heredadas.

## Estado y prueba

El estado comunica el proveedor y el modo sin mostrar rutas, claves ni diagnósticos crudos. «Probar conexión» es una acción explícita: manda una consulta pública de prueba al proveedor seleccionado, sin historial ni contenido local, y confirma éxito solo si recibe fuentes verificables. No se ejecuta al preguntar si hay internet.

Las fallas de red, HTTP 408/429 y 5xx permiten hasta tres intentos en el mismo proveedor, con plazos cortos y un presupuesto total inferior a 20 segundos. Solo un error transitorio tipado puede habilitar una alternativa; una clave ausente o inválida, una respuesta permanente o una respuesta sin fuentes no debe activar un cambio silencioso.

## Seguridad de consultas

La validación es previa al transporte: rechaza secretos reconocibles, rutas, credenciales, direcciones IPv4/IPv6 y destinos locales. Las preguntas naturales y dominios públicos como `fly.io` son válidos. Las fuentes se aceptan únicamente desde registros estructurados HTTP(S); el transporte no sigue redirecciones ni abre páginas.
