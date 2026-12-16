# Leer PDF, documentos de Word y hojas de cálculo

Escribe la ruta del documento y pide la lectura explícitamente. Por ejemplo: «Lee `C:\proyectos\tienda\informe.pdf` y dime en qué página del texto se menciona el IVA». Para una hoja: «En `/home/ana/tienda/ventas.xlsx`, ¿qué valores figuran en la hoja Enero?». Usa rutas que existan en tu equipo y estén dentro del ámbito de lectura permitido.

El selector `/adjuntar` es para [imágenes](aether-images.md). En cambio, `read_file` reconoce un documento y extrae **texto local** antes de aplicar los mismos controles de acceso, filtrado, paginación y auditoría de otras lecturas. Buscar archivos por nombre no equivale a consultar todas sus páginas. El texto leído puede terminar en el contexto del [motor de chat](aether-providers.md): comprueba el contenido y el destino antes de pedir el análisis.

## Qué se puede leer

| Formato | Resultado y límites |
|---|---|
| PDF con texto | Se extrae la capa de texto. La cabecera se busca entre los primeros 1024 bytes. No se hace OCR de escaneos. |
| Word `.docx`, `.docm`, `.dotx`, `.dotm` | Párrafos, saltos, tabulaciones y texto de tablas. El resultado no reproduce la maquetación. |
| Excel `.xlsx`, `.xlsm`, `.xltx`, `.xltm`, `.xlsb`, `.xlam`; OpenDocument `.ods` | Hojas y valores no vacíos por filas y celdas. Puede aparecer el valor guardado de una fórmula; no se recalcula ni se exporta la fórmula original. |
| Excel binario `.xls` y `.xla` | Se reconocen los contenedores OLE compatibles. |
| Word antiguo `.doc` y `.dot` | No se admite. Guarda una copia en `.docx` antes de pedir la lectura. |

Renombrar la extensión no convierte el contenido. El lector combina la firma y el tipo de contenedor con el nombre cuando corresponde. Los archivos cifrados, dañados o protegidos por contraseña pueden rechazarse; no envíes la contraseña al chat.

## Si falta texto o falla la extracción

- **Tamaño:** hasta 32 MiB en disco y 256 MiB de expansión de un contenedor comprimido. Divide un archivo mayor antes de leerlo.
- **Texto:** el extractor recorta la salida a 8 MiB. La herramienta entrega páginas más pequeñas. Pide continuar desde donde se interrumpió y distingue una página parcial de una extracción truncada.
- **Tiempo:** la extracción se ejecuta en un hilo separado, con espera de hasta 20 segundos. Un fallo del analizador produce un rechazo.
- **Escaneo:** si el PDF son imágenes, prepara una copia con OCR o extrae la página pertinente como imagen y revisa el destinatario de `/vision`.

Código: [formatos y extracción](../src-tauri/src/assistant/lookups/documents.rs), [límites y paginación](../src-tauri/src/assistant/lookups.rs), [lectura local](../src-tauri/src/assistant/lookups/local.rs) y [casos de prueba](../src-tauri/src/assistant/lookups/documents_tests.rs).
