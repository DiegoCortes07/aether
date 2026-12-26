# Selector de modelo antes de confirmar un agente

En el chat, las propuestas de inicio abren el selector de modelo y esfuerzo antes de mostrar la tarjeta de confirmación. El modelo solicitado —si lo hay— o el recomendado aparece preseleccionado; Enter acepta esa opción y el usuario también puede elegir otra. La selección solo prepara la propuesta: el inicio sigue esperando la confirmación explícita de la tarjeta.

Esta secuencia también se aplica cuando la propuesta ya trae un modelo recomendado. Aether no convierte esa recomendación en una elección silenciosa ni salta directamente a la confirmación. La tarjeta conserva la acción «cambiar modelo» para volver al selector. Los lanzamientos escritos directamente por el usuario conservan su flujo y sus protecciones vigentes.

Esc cancela el selector pendiente. El selector valida el modelo y, cuando corresponda, el esfuerzo contra el catálogo antes de producir una confirmación; no inicia el agente ni autoriza cambios por sí mismo.
