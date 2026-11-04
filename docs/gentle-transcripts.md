# Historial persistido de Gentle Shell

El servicio local busca sesiones por ID en las raíces configuradas; no acepta rutas de lectura del llamador. La fuente JSONL sigue siendo la autoridad y no se modifica. Los registros conservan sus identificadores y `parentId`: son ramas persistidas, no necesariamente una conversación activa lineal.

`list` devuelve la cabecera y la fecha de modificación; `read` devuelve texto JSON legible, `eof`, avisos y un cursor numérico para continuar. El tamaño de página se limita a 16.384 caracteres; los mensajes grandes se dividen entre páginas. El cursor comprueba el prefijo para detectar cambios previos; un añadido durante la paginación se puede leer. Tras llegar a EOF, comenzar otra lectura para detectar nuevos registros. Una línea final incompleta genera un aviso y no se publica. JSON malformado, sesiones duplicadas o archivos mayores de 16 MiB producen error; el escaneo se limita a 4.096 entradas y profundidad 3.

Se excluyen imágenes, firmas opacas y metadatos de transporte; los resultados de herramientas correlacionados con rutas sensibles conocidas se ocultan. Se aplica el filtro existente de secretos como mejor esfuerzo: el usuario aceptó el riesgo residual de que algún secreto no detectado pueda llegar al proveedor del modelo. No se inventa razonamiento oculto. No existe todavía integración con la interfaz ni observación en vivo.

La validación de enlaces y rutas es previa a la apertura; no garantiza seguridad frente a sustituciones concurrentes del sistema de archivos. La detección de archivos sensibles indirectos es incompleta. No tratar este servicio como frontera de seguridad frente a un atacante local capaz de modificar los directorios durante la lectura.
