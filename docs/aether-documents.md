# Reading documents: PDF, Word and spreadsheets

AETHER's engines read files with `read_file` (and the project assistant's `read_file` lookup). Until this change a PDF,
a `.docx` or an `.xlsx` reached the model as its raw bytes decoded as text, or was refused as "no es un archivo de
texto": an offer letter in PDF came back as binary garbage. Now `read_file` extracts the text of these documents in
process and hands it over like any text file. Code: `src-tauri/src/assistant/lookups/documents.rs`.

## Formats

| Format | Recognized by | What the engine gets |
|---|---|---|
| PDF | `%PDF-` at the first byte, whatever the name (or within the first KiB of a file named `.pdf`) | `[PDF · N página(s) …]`, then `--- página i de N ---` and the page's text |
| Word `.docx` `.docm` `.dotx` `.dotm` | ZIP container + name | Paragraphs one per line, tabs and breaks kept, table cells joined by ` \| `, then headers, footers, footnotes and endnotes |
| Spreadsheets `.xlsx` `.xlsm` `.xltx` `.xltm` `.xlsb` `.xlam` `.ods` `.xls` | ZIP or OLE container + name | One block per sheet `--- hoja i de N: «Nombre» (A1:D20, …) ---`, then `fila N: a \| b \| c` with the calculated values; empty rows are skipped |

Dates in spreadsheets come as `YYYY-MM-DD` (with the time when it is not midnight). Deleted revisions and field codes
of a Word file are not text and are left out.

## Same controls as any read

Extraction sits behind the existing checks; nothing about access changed:

- The path is resolved and validated exactly as before (known roots, secret names and folders, symlinks, network
  paths). A document named like a secret (`my_secrets.pdf`) is refused before it is opened.
- Reads outside a project keep their audit row (`read_outside_project`); reads inside keep the `lookup` row.
- The extracted text goes through the credential masker, the control-character filter and the same page size as a
  text file: a long document is paged with `offset`, and `line` reads around a line of the extracted text.
- A ranged read (`startLine`/`endLine`/`cursor`) of a document answers `{"state":"refused","reason":"document"}`: the
  model reads it with a plain `read_file` instead.
- `search` does not open documents (extracting every PDF of a folder would be slow). It names them instead:
  "N archivo(s) PDF, Word u hoja de cálculo, que la búsqueda no abre (léelos con read_file)".

## Limits

| Limit | Value | When it is reached |
|---|---|---|
| Size on disk | 32 MiB | `el PDF pesa 40 MiB y solo se leen documentos de hasta 32 MiB` |
| Extracted text | 8 MiB (the read limit of a text file) | The text ends with `…[el texto del documento pasa de 8 MiB: el resto no se extrajo]` |
| Expanded ZIP parts | 256 MiB by the central directory, and each part is read only up to that | `… se expande a más de 256 MiB al descomprimirlo: no se lee` (zip bombs) |
| Cells of one sheet | calamine's own cap | The sheet says `(no se pudo leer esta hoja)` |
| Time | 20 s per document | `extraer el texto del PDF tardó más de 20 s: se abandonó` |

The extraction runs on its own thread. A thread that passes the time limit is abandoned, not stopped: it finishes on its
own, bounded by the file size. A sheet whose cells sit far apart (A1 and XFD2000) is laid out densely by calamine up
to its cap of 100 million cells, so such a crafted workbook can take seconds and a lot of memory before it is read or
refused. A parser that panics on a malformed file becomes a refusal ("está dañado o usa
algo que el lector no entiende"), and its panic message is not printed over the terminal UI.

## What cannot be read, and what the engine is told

| Case | Message |
|---|---|
| PDF made of images (a scan) | `el PDF (N página(s)) no tiene texto extraíble: parece escaneado o hecho de imágenes, y leerlo requiere OCR, que AETHER no hace` |
| Some pages without text | The text is read; its heading names them: `[páginas sin texto extraíble, quizá escaneadas: 3, 4]` |
| PDF with an open password | `es un PDF protegido con contraseña: no se puede leer sin ella` (a PDF that only restricts printing or copying opens) |
| Office file with a password | `es un documento de Office protegido con contraseña: no se puede leer sin ella` |
| Word 97-2003 `.doc` | `es un documento de Word antiguo (.doc), que no se puede leer: guárdalo como .docx` |
| Damaged file | `el PDF está dañado o no es un PDF válido: no se pudo abrir`, and the like for Word and spreadsheets |

Not covered: OCR of scanned pages, images inside documents, PowerPoint, RTF and OpenDocument text (`.odt`), the
formulas behind spreadsheet values, and the visual layout of a PDF (columns and tables come out as lines of text).

## Libraries

| Need | Library | Why |
|---|---|---|
| PDF text | `pdf-extract` 0.12 on `lopdf` 0.42 (default features off: no rayon) | The established pure-Rust extractor: fonts, encodings and ToUnicode maps; opens PDFs whose password is empty |
| Spreadsheets | `calamine` 0.40 | The standard pure-Rust reader for xlsx, xlsb, xls and ods, with a cap on the cells of a sheet |
| DOCX | `zip` 9 + `quick-xml` 0.42 | Already brought in by calamine; reading `word/document.xml` directly keeps full control of limits |

Considered and not used: `pdf_oxide` (young, with a very large feature surface) and `pdfium-render` (needs the native
PDFium library shipped next to AETHER). All the libraries used are MIT-licensed and need no system library.
