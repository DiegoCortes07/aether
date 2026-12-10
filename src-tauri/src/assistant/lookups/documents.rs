//! Documents a read hands to the engines as text: PDF, Word (.docx) and spreadsheets (.xlsx, .xlsm, .xlsb, .xls, .ods).
//!
//! A read used to pass these files on as their bytes decoded as text: a PDF has no NUL in its first KiB, so it went
//! to the model as garbage. Here the file is recognized by its first bytes (a PDF) or its name and container (Office
//! formats), and its text is extracted in-process, under the limits of every other read:
//! * only files up to `DOCUMENT_BYTES` on disk are opened, and the text a document yields is cut to `TEXT_BYTES`;
//! * a compressed container (DOCX, XLSX, ODS) may not expand past `EXPANDED_BYTES`, whatever it declares;
//! * the extraction runs on its own thread for at most `EXTRACT_TIME`, and a parser that panics is a refusal, not a
//!   crash; its panic message is never printed over the terminal UI;
//! * what cannot be read says why: a PDF with a password, a PDF made of images (a scan needs OCR, which AETHER does
//!   not do), an Office file with a password, a legacy Word `.doc`, a damaged file.
//!
//! The result is plain text: the caller masks credentials, strips control characters and pages it exactly like a
//! text file (`super::page`), so access checks, audit and page sizes stay those of `read_file`.
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// The largest document file that is opened at all. Larger ones are refused by name, never half-parsed.
pub(crate) const DOCUMENT_BYTES: u64 = 32 * 1024 * 1024;
/// What a document may yield as text: the same 8 MiB a text file is read up to.
const TEXT_BYTES: usize = super::READ_BYTES as usize;
/// What the parts of a compressed container may add up to once expanded (guards against zip bombs).
const EXPANDED_BYTES: u64 = 256 * 1024 * 1024;
/// How long one extraction may run before the read gives up on it.
const EXTRACT_TIME: Duration = Duration::from_secs(20);
/// The name of the thread an extraction runs on: its panics are not printed.
const THREAD: &str = "aether-document";

/// What a file is, as far as a read is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Pdf,
    Word,
    /// Any workbook calamine reads: xlsx, xlsm, xlsb, xls, ods.
    Sheet,
    /// A Word 97-2003 `.doc`: recognized only to say it is not read.
    LegacyWord,
    /// An Office file (`.docx`, `.xlsx`...) stored as an encrypted OLE container: it has a password.
    ProtectedOffice,
}

impl Kind {
    /// The name the result's heading and refusals use.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Kind::Pdf => "PDF",
            Kind::Word | Kind::LegacyWord => "documento de Word",
            Kind::Sheet => "hoja de cálculo",
            Kind::ProtectedOffice => "documento de Office",
        }
    }
}

const PDF_MAGIC: &[u8] = b"%PDF-";
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";
const OLE_MAGIC: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// What `head` (the first bytes of the file, at least its first KiB when it is that long) and the file's name say it
/// is. `None`: not a document this module reads; the caller treats it as text or as binary, as before.
pub(crate) fn sniff(head: &[u8], path: &Path) -> Option<Kind> {
    let ext = extension(path);
    // A PDF starts with its header. PDF readers also accept it later in the first KiB (some files carry a few bytes
    // before it), but only a file named .pdf is taken that way: a text that merely mentions the header stays text.
    let header_later = || head[..head.len().min(1024)].windows(PDF_MAGIC.len()).any(|w| w == PDF_MAGIC);
    if head.starts_with(PDF_MAGIC) || (ext == "pdf" && header_later()) {
        return Some(Kind::Pdf);
    }
    let word = matches!(ext.as_str(), "docx" | "docm" | "dotx" | "dotm");
    let sheet = matches!(ext.as_str(), "xlsx" | "xlsm" | "xltx" | "xltm" | "xlsb" | "xlam" | "ods");
    if head.starts_with(ZIP_MAGIC) {
        return if word { Some(Kind::Word) } else if sheet { Some(Kind::Sheet) } else { None };
    }
    if head.starts_with(OLE_MAGIC) {
        return match ext.as_str() {
            "xls" | "xla" => Some(Kind::Sheet),
            "doc" | "dot" => Some(Kind::LegacyWord),
            _ if word || sheet => Some(Kind::ProtectedOffice),
            _ => None,
        };
    }
    None
}

/// The refusal for a document over `DOCUMENT_BYTES`.
pub(crate) fn too_large(kind: Kind, bytes: u64) -> String {
    format!("el {} pesa {} MiB y solo se leen documentos de hasta {} MiB", kind.label(), bytes.div_ceil(1024 * 1024), DOCUMENT_BYTES / 1024 / 1024)
}

/// Reads the rest of a document whose first bytes (`have`) were already read, up to `DOCUMENT_BYTES` in all.
pub(crate) fn read_rest(mut have: Vec<u8>, rest: &mut dyn Read) -> std::io::Result<Vec<u8>> {
    let room = DOCUMENT_BYTES.saturating_sub(have.len() as u64);
    rest.take(room).read_to_end(&mut have)?;
    Ok(have)
}

/// The readable text of a whole document, or why there is none. `bytes` is the whole file.
pub(crate) fn extract(kind: Kind, bytes: Vec<u8>) -> Result<String, String> {
    match kind {
        Kind::LegacyWord => return Err("es un documento de Word antiguo (.doc), que no se puede leer: guárdalo como .docx".into()),
        Kind::ProtectedOffice => return Err("es un documento de Office protegido con contraseña: no se puede leer sin ella".into()),
        Kind::Pdf | Kind::Word | Kind::Sheet => {}
    }
    quiet_panics();
    let (send, receive) = mpsc::channel();
    let spawned = std::thread::Builder::new().name(THREAD.into()).spawn(move || {
        let result = std::panic::catch_unwind(move || match kind {
            Kind::Pdf => pdf(&bytes),
            Kind::Word => word(&bytes),
            _ => sheet(&bytes),
        });
        let _ = send.send(result.unwrap_or_else(|_| Err(format!("el {} está dañado o usa algo que el lector no entiende: no se pudo extraer su texto", kind.label()))));
    });
    if spawned.is_err() { return Err("no se pudo leer el documento".into()); }
    // On a timeout the thread is left to finish on its own: its input is bounded, and nothing waits for it.
    let text = receive.recv_timeout(EXTRACT_TIME)
        .map_err(|_| format!("extraer el texto del {} tardó más de {} s: se abandonó", kind.label(), EXTRACT_TIME.as_secs()))??;
    Ok(cap(tidy(&text)))
}

/// Panics on an extraction thread are turned into a refusal by `extract`; the default hook would also print them on
/// stderr, over the terminal UI. Every other thread keeps the hook it had.
fn quiet_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().name() != Some(THREAD) { previous(info); }
        }));
    });
}

/// Trailing spaces gone and runs of blank lines kept to one, so the page shows text and not layout.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() { blank += 1; if blank > 1 { continue; } } else { blank = 0; }
        out.push_str(line);
        out.push('\n');
    }
    out.trim_start_matches('\n').to_owned()
}

/// At most `TEXT_BYTES`, cut on a character boundary, saying that it was cut.
fn cap(mut text: String) -> String {
    if text.len() <= TEXT_BYTES { return text; }
    let mut end = TEXT_BYTES;
    while !text.is_char_boundary(end) { end -= 1; }
    text.truncate(end);
    text.push_str(&format!("\n…[el texto del documento pasa de {} MiB: el resto no se extrajo]\n", TEXT_BYTES / 1024 / 1024));
    text
}

// ---- PDF ------------------------------------------------------------------------------------------------------------

fn pdf(bytes: &[u8]) -> Result<String, String> {
    use pdf_extract::{Document, PlainTextOutput};
    let doc = Document::load_mem(bytes).map_err(|e| match e {
        pdf_extract::Error::InvalidPassword | pdf_extract::Error::Decryption(_) => encrypted_pdf(),
        _ => "el PDF está dañado o no es un PDF válido: no se pudo abrir".to_owned(),
    })?;
    // lopdf opens a file whose password is empty (only printing or copying restricted) on its own; any other is
    // still encrypted here.
    if doc.is_encrypted() { return Err(encrypted_pdf()); }
    let pages = doc.get_pages();
    let total = pages.len();
    if total == 0 { return Err("el PDF no tiene páginas".into()); }
    let (mut out, mut empty, mut failed) = (String::new(), Vec::new(), Vec::new());
    for &number in pages.keys() {
        let mut text = String::new();
        let result = pdf_extract::output_doc_page(&doc, &mut PlainTextOutput::new(&mut text), number);
        let text = tidy(&text);
        out.push_str(&format!("--- página {number} de {total} ---\n"));
        if result.is_err() && text.trim().is_empty() {
            failed.push(number);
            out.push_str("(no se pudo extraer el texto de esta página)\n");
        } else if text.trim().is_empty() {
            empty.push(number);
            out.push_str("(sin texto extraíble: la página es una imagen o está vacía)\n");
        } else {
            out.push_str(&text);
        }
        if out.len() > TEXT_BYTES { break; }
    }
    if empty.len() + failed.len() == total {
        return Err(if failed.is_empty() {
            format!("el PDF ({total} página(s)) no tiene texto extraíble: parece escaneado o hecho de imágenes, y leerlo requiere OCR, que AETHER no hace")
        } else {
            format!("no se pudo extraer el texto de ninguna de las {total} página(s) del PDF: puede estar dañado o usar fuentes sin correspondencia de caracteres")
        });
    }
    let mut heading = format!("[PDF · {total} página(s) · texto extraído: el diseño (columnas, tablas, imágenes) no se conserva]\n");
    if !empty.is_empty() { heading.push_str(&format!("[páginas sin texto extraíble, quizá escaneadas: {}]\n", list(&empty))); }
    if !failed.is_empty() { heading.push_str(&format!("[páginas que no se pudieron leer: {}]\n", list(&failed))); }
    Ok(heading + &out)
}

fn encrypted_pdf() -> String { "es un PDF protegido con contraseña: no se puede leer sin ella".into() }

fn list(numbers: &[u32]) -> String {
    let shown: Vec<String> = numbers.iter().take(20).map(u32::to_string).collect();
    format!("{}{}", shown.join(", "), if numbers.len() > 20 { format!(" y {} más", numbers.len() - 20) } else { String::new() })
}

// ---- Office containers ---------------------------------------------------------------------------------------------

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

/// Opens a ZIP container whose parts, expanded, stay under `EXPANDED_BYTES` by what its central directory declares.
fn container(bytes: &[u8], kind: Kind) -> Result<Zip<'_>, String> { container_within(bytes, kind, EXPANDED_BYTES) }

fn container_within(bytes: &[u8], kind: Kind, limit: u64) -> Result<Zip<'_>, String> {
    let damaged = || format!("el {} está dañado: no se pudo abrir", kind.label());
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| damaged())?;
    let mut expanded = 0u64;
    for i in 0..zip.len() {
        expanded = expanded.saturating_add(zip.by_index_raw(i).map_err(|_| damaged())?.size());
    }
    if expanded > limit { return Err(expanded_too_much(kind)); }
    Ok(zip)
}

fn expanded_too_much(kind: Kind) -> String {
    format!("el {} se expande a más de {} MiB al descomprimirlo: no se lee", kind.label(), EXPANDED_BYTES / 1024 / 1024)
}

/// One part of the container, read up to `EXPANDED_BYTES` whatever its header claims. `None` when it is not there.
fn part(zip: &mut Zip<'_>, name: &str, kind: Kind) -> Result<Option<Vec<u8>>, String> {
    let mut file = match zip.by_name(name) {
        Ok(file) => file,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(_) => return Err(format!("el {} está dañado: no se pudo leer {name}", kind.label())),
    };
    let mut data = Vec::new();
    (&mut file).take(EXPANDED_BYTES + 1).read_to_end(&mut data).map_err(|_| format!("el {} está dañado: no se pudo leer {name}", kind.label()))?;
    if data.len() as u64 > EXPANDED_BYTES { return Err(expanded_too_much(kind)); }
    Ok(Some(data))
}

// ---- Word ---------------------------------------------------------------------------------------------------------

fn word(bytes: &[u8]) -> Result<String, String> {
    let mut zip = container(bytes, Kind::Word)?;
    let body = part(&mut zip, "word/document.xml", Kind::Word)?
        .ok_or("el archivo no es un documento de Word válido: no tiene word/document.xml")?;
    let mut out = String::from("[documento de Word · texto extraído: párrafos en líneas, celdas de tabla separadas por « | »; sin imágenes ni formato]\n");
    out.push_str(&word_xml(&body)?);
    // Headers and footers often carry who sends a letter and when: they follow the body, named as such.
    let mut names: Vec<String> = zip.file_names().filter_map(Result::ok).map(|n| n.into_owned()).filter(|n| {
        n.starts_with("word/") && (n.contains("/header") || n.contains("/footer") || n == "word/footnotes.xml" || n == "word/endnotes.xml") && n.ends_with(".xml")
    }).collect();
    names.sort();
    let mut extra = String::new();
    for name in names {
        if let Some(xml) = part(&mut zip, &name, Kind::Word)? {
            let text = word_xml(&xml)?;
            if !text.trim().is_empty() { extra.push_str(&text); extra.push('\n'); }
        }
        if extra.len() > TEXT_BYTES { break; }
    }
    if !extra.trim().is_empty() { out.push_str("\n--- encabezados, pies de página y notas ---\n"); out.push_str(&extra); }
    Ok(out)
}

/// The text of one WordprocessingML part: runs of `w:t`, tabs and breaks; a paragraph per line; table cells on one
/// line joined by « | ». Deleted revisions (`w:delText`) and field codes (`w:instrText`) are not text.
fn word_xml(xml: &[u8]) -> Result<String, String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_reader(xml);
    let (mut buf, mut out) = (Vec::new(), String::new());
    let (mut in_text, mut cell_depth, mut first_in_row) = (false, 0usize, true);
    loop {
        match reader.read_event_into(&mut buf) {
            Err(_) => return Err("el documento de Word está dañado: su XML no se pudo leer".into()),
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                "t" => in_text = true,
                "tc" => { if !first_in_row { out.push_str(" | "); } first_in_row = false; cell_depth += 1; }
                "tr" => first_in_row = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                "tab" | "ptab" => out.push('\t'),
                "br" | "cr" => out.push(if cell_depth > 0 { ' ' } else { '\n' }),
                "tc" => { if !first_in_row { out.push_str(" | "); } first_in_row = false; }
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                "t" => in_text = false,
                "p" => out.push(if cell_depth > 0 { ' ' } else { '\n' }),
                "tc" => { cell_depth = cell_depth.saturating_sub(1); trim_end_spaces(&mut out); }
                "tr" => { trim_end_spaces(&mut out); out.push('\n'); }
                _ => {}
            },
            Ok(Event::Text(t)) if in_text => out.push_str(&t.xml10_content()),
            Ok(Event::CData(t)) if in_text => out.push_str(&t.xml10_content()),
            Ok(Event::GeneralRef(r)) if in_text => out.push_str(&entity(&r)),
            Ok(_) => {}
        }
        buf.clear();
        if out.len() > TEXT_BYTES { break; }
    }
    Ok(out)
}

fn trim_end_spaces(out: &mut String) { while out.ends_with(' ') { out.pop(); } }

/// `&amp;`, `&#233;`... as the character they name; an unknown entity stays as written.
fn entity(r: &quick_xml::events::BytesRef<'_>) -> String {
    if let Ok(Some(c)) = r.resolve_char_ref() { return c.to_string(); }
    match r.as_ref() {
        "amp" => "&".into(), "lt" => "<".into(), "gt" => ">".into(), "quot" => "\"".into(), "apos" => "'".into(),
        other => format!("&{other};"),
    }
}

// ---- Spreadsheets -------------------------------------------------------------------------------------------------

fn sheet(bytes: &[u8]) -> Result<String, String> {
    use calamine::{Data, Reader};
    if bytes.starts_with(ZIP_MAGIC) { drop(container(bytes, Kind::Sheet)?); }
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|e| {
        let text = e.to_string().to_lowercase();
        if text.contains("password") { "es una hoja de cálculo protegida con contraseña: no se puede leer sin ella".to_owned() }
        else { "la hoja de cálculo está dañada o su formato no se reconoce: no se pudo abrir".to_owned() }
    })?;
    let names = book.sheet_names();
    let total = names.len();
    let mut out = format!("[hoja de cálculo · {total} hoja(s) · valores calculados (sin fórmulas ni formato), una fila por línea, celdas separadas por « | »]\n");
    for (i, name) in names.iter().enumerate() {
        let range = match book.worksheet_range(name) {
            Ok(range) => range,
            Err(_) => { out.push_str(&format!("--- hoja {} de {total}: «{name}» ---\n(no se pudo leer esta hoja)\n", i + 1)); continue; }
        };
        let (Some((row0, col0)), Some((row1, col1))) = (range.start(), range.end()) else {
            out.push_str(&format!("--- hoja {} de {total}: «{name}» (vacía) ---\n", i + 1));
            continue;
        };
        out.push_str(&format!("--- hoja {} de {total}: «{name}» ({}{}:{}{}, {} fila(s) × {} columna(s)) ---\n",
            i + 1, column(col0), row0 + 1, column(col1), row1 + 1, range.height(), range.width()));
        for (r, row) in range.rows().enumerate() {
            let cells: Vec<String> = row.iter().map(|cell| match cell {
                Data::DateTime(d) if d.is_datetime() => {
                    let (y, mo, da, h, mi, s, _) = d.to_ymd_hms_milli();
                    if (h, mi, s) == (0, 0, 0) { format!("{y:04}-{mo:02}-{da:02}") } else { format!("{y:04}-{mo:02}-{da:02} {h:02}:{mi:02}:{s:02}") }
                }
                other => other.to_string().replace(['\r', '\n'], " "),
            }).collect();
            let used = cells.iter().rposition(|c| !c.is_empty()).map_or(0, |at| at + 1);
            if used == 0 { continue; }
            out.push_str(&format!("fila {}: {}\n", row0 as usize + r + 1, cells[..used].join(" | ")));
            if out.len() > TEXT_BYTES { return Ok(out); }
        }
    }
    Ok(out)
}

/// A 0-based column as its letters: 0 → A, 26 → AA.
fn column(mut index: u32) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push(b'A' + (index % 26) as u8);
        if index < 26 { break; }
        index = index / 26 - 1;
    }
    letters.reverse();
    String::from_utf8(letters).unwrap_or_default()
}

#[cfg(test)]
#[path = "documents_tests.rs"]
pub(crate) mod tests;
