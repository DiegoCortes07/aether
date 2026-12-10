//! Every fixture is built here, in memory, from synthetic text: no real document is read or kept in the repository.
use super::*;
use pdf_extract::{content::{Content, Operation}, Dictionary, Document, Object, Stream, StringFormat};
use std::io::Write;

fn name(n: &str) -> Object { Object::Name(n.as_bytes().to_vec()) }
/// Latin-1 bytes, which WinAnsiEncoding shares for these characters.
fn latin1(text: &str) -> Vec<u8> { text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect() }

/// A PDF with one page per entry: the entry's lines in Helvetica, or, for an empty entry, only a filled rectangle (a
/// page with no text, like a scan). `encrypt` adds a standard security handler with an unknown user password.
pub(crate) fn pdf(pages: &[&str], encrypt: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut font = Dictionary::new();
    font.set("Type", name("Font"));
    font.set("Subtype", name("Type1"));
    font.set("BaseFont", name("Helvetica"));
    font.set("Encoding", name("WinAnsiEncoding"));
    let font_id = doc.add_object(font);
    let mut fonts = Dictionary::new();
    fonts.set("F1", Object::Reference(font_id));
    let mut resources = Dictionary::new();
    resources.set("Font", Object::Dictionary(fonts));
    let resources_id = doc.add_object(resources);
    let mut kids = Vec::new();
    for text in pages {
        let mut ops = Vec::new();
        if text.is_empty() {
            ops.push(Operation::new("re", vec![72.into(), 72.into(), 400.into(), 600.into()]));
            ops.push(Operation::new("f", vec![]));
        } else {
            ops.push(Operation::new("BT", vec![]));
            ops.push(Operation::new("Tf", vec![name("F1"), 14.into()]));
            ops.push(Operation::new("TL", vec![20.into()]));
            ops.push(Operation::new("Td", vec![72.into(), 760.into()]));
            for line in text.lines() {
                ops.push(Operation::new("Tj", vec![Object::String(latin1(line), StringFormat::Literal)]));
                ops.push(Operation::new("T*", vec![]));
            }
            ops.push(Operation::new("ET", vec![]));
        }
        let content_id = doc.add_object(Stream::new(Dictionary::new(), Content { operations: ops }.encode().unwrap()));
        let mut page = Dictionary::new();
        page.set("Type", name("Page"));
        page.set("Parent", Object::Reference(pages_id));
        page.set("Contents", Object::Reference(content_id));
        page.set("Resources", Object::Reference(resources_id));
        page.set("MediaBox", Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()]));
        kids.push(Object::Reference(doc.add_object(page)));
    }
    let mut root_pages = Dictionary::new();
    root_pages.set("Type", name("Pages"));
    root_pages.set("Count", Object::Integer(kids.len() as i64));
    root_pages.set("Kids", Object::Array(kids));
    doc.objects.insert(pages_id, Object::Dictionary(root_pages));
    let mut catalog = Dictionary::new();
    catalog.set("Type", name("Catalog"));
    catalog.set("Pages", Object::Reference(pages_id));
    let catalog_id = doc.add_object(catalog);
    doc.trailer.set("Root", Object::Reference(catalog_id));
    if encrypt {
        let mut handler = Dictionary::new();
        handler.set("Filter", name("Standard"));
        handler.set("V", Object::Integer(1));
        handler.set("R", Object::Integer(2));
        handler.set("Length", Object::Integer(40));
        handler.set("O", Object::String(vec![0x5a; 32], StringFormat::Hexadecimal));
        handler.set("U", Object::String(vec![0xa5; 32], StringFormat::Hexadecimal));
        handler.set("P", Object::Integer(-44));
        let handler_id = doc.add_object(handler);
        doc.trailer.set("Encrypt", Object::Reference(handler_id));
        let id = Object::String(vec![7; 16], StringFormat::Hexadecimal);
        doc.trailer.set("ID", Object::Array(vec![id.clone(), id]));
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

/// A ZIP container holding `parts` (name, content), deflated like Office writes them.
pub(crate) fn zip_of(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in parts {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

/// A DOCX whose body is `body` (WordprocessingML inside `w:body`), with an optional header part.
pub(crate) fn docx(body: &str, header: Option<&str>) -> Vec<u8> {
    let document = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W}><w:body>{body}</w:body></w:document>"#);
    let mut parts = vec![("[Content_Types].xml", "<Types/>".to_owned()), ("word/document.xml", document)];
    if let Some(header) = header { parts.push(("word/header1.xml", format!(r#"<w:hdr {W}>{header}</w:hdr>"#))); }
    let parts: Vec<(&str, &str)> = parts.iter().map(|(n, c)| (*n, c.as_str())).collect();
    zip_of(&parts)
}

pub(crate) fn para(text: &str) -> String { format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>") }

/// An XLSX with one sheet per entry (name, rows of cells); a cell that parses as a number is stored as one.
pub(crate) fn xlsx(sheets: &[(&str, &[&[&str]])]) -> Vec<u8> {
    let ns = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
    let mut parts = vec![
        ("[Content_Types].xml".to_owned(), r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#.to_owned()),
        ("_rels/.rels".to_owned(), r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_owned()),
    ];
    let (mut listed, mut rels) = (String::new(), String::new());
    for (i, (sheet, rows)) in sheets.iter().enumerate() {
        let n = i + 1;
        listed.push_str(&format!(r#"<sheet name="{sheet}" sheetId="{n}" r:id="rId{n}"/>"#));
        rels.push_str(&format!(r#"<Relationship Id="rId{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{n}.xml"/>"#));
        let mut data = String::new();
        for (r, row) in rows.iter().enumerate() {
            data.push_str(&format!(r#"<row r="{}">"#, r + 1));
            for (c, cell) in row.iter().enumerate() {
                if cell.is_empty() { continue; }
                let at = format!("{}{}", column(c as u32), r + 1);
                if cell.parse::<f64>().is_ok() { data.push_str(&format!(r#"<c r="{at}"><v>{cell}</v></c>"#)); }
                else { data.push_str(&format!(r#"<c r="{at}" t="inlineStr"><is><t>{cell}</t></is></c>"#)); }
            }
            data.push_str("</row>");
        }
        parts.push((format!("xl/worksheets/sheet{n}.xml"), format!(r#"<?xml version="1.0" encoding="UTF-8"?><worksheet {ns}><sheetData>{data}</sheetData></worksheet>"#)));
    }
    parts.push(("xl/workbook.xml".to_owned(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><workbook {ns}><sheets>{listed}</sheets></workbook>"#)));
    parts.push(("xl/_rels/workbook.xml.rels".to_owned(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#)));
    let parts: Vec<(&str, &str)> = parts.iter().map(|(n, c)| (n.as_str(), c.as_str())).collect();
    zip_of(&parts)
}

fn read(kind: Kind, bytes: Vec<u8>) -> Result<String, String> { extract(kind, bytes) }

#[test]
fn a_pdf_with_text_is_read_page_by_page_and_not_as_its_bytes() {
    let bytes = pdf(&["Carta de oferta\nCargo: Analista de datos\nRenta bruta mensual: 1.850.000", "Inicio: 2 de enero\nFirma: Empresa Ficticia S.A. - Señorita año"], false);
    assert_eq!(sniff(&bytes, Path::new("oferta.pdf")), Some(Kind::Pdf));
    assert_eq!(sniff(&bytes, Path::new("sin-extension")), Some(Kind::Pdf), "a PDF is known by its first bytes");
    let text = read(Kind::Pdf, bytes).unwrap();
    assert!(text.starts_with("[PDF · 2 página(s)"), "{text}");
    for wanted in ["--- página 1 de 2 ---", "Carta de oferta", "Analista de datos", "1.850.000", "--- página 2 de 2 ---", "Empresa Ficticia", "Señorita año"] {
        assert!(text.contains(wanted), "missing {wanted:?} in {text}");
    }
    assert!(!text.contains("%PDF") && !text.contains("endobj") && !text.contains("FlateDecode"), "{text}");
}

#[test]
fn a_pdf_without_text_is_called_scanned_and_one_with_some_blank_pages_names_them() {
    let scanned = read(Kind::Pdf, pdf(&["", ""], false)).unwrap_err();
    assert!(scanned.contains("no tiene texto extraíble") && scanned.contains("escaneado") && scanned.contains("OCR"), "{scanned}");
    let mixed = read(Kind::Pdf, pdf(&["Texto real", ""], false)).unwrap();
    assert!(mixed.contains("[páginas sin texto extraíble, quizá escaneadas: 2]") && mixed.contains("Texto real"), "{mixed}");
    assert!(mixed.contains("--- página 2 de 2 ---\n(sin texto extraíble"), "{mixed}");
}

#[test]
fn a_pdf_with_a_password_and_a_damaged_pdf_say_so() {
    let locked = read(Kind::Pdf, pdf(&["Secreto"], true)).unwrap_err();
    assert_eq!(locked, "es un PDF protegido con contraseña: no se puede leer sin ella");
    let mut cut = pdf(&["Hola"], false);
    cut.truncate(40);
    let damaged = read(Kind::Pdf, cut).unwrap_err();
    assert!(damaged.contains("dañado"), "{damaged}");
}

#[test]
fn a_docx_gives_paragraphs_tables_tabs_entities_and_headers_but_not_deleted_text() {
    let table = "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Concepto</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Monto</w:t></w:r></w:p></w:tc></w:tr>\
        <w:tr><w:tc><w:p><w:r><w:t>Bono</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>300.000</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
    let body = format!("{}{}<w:p><w:r><w:t>A</w:t><w:tab/><w:t>B</w:t><w:br/><w:t>C &amp; D &#233;</w:t></w:r></w:p>{table}<w:p><w:del><w:r><w:delText>BORRADO</w:delText></w:r></w:del></w:p>",
        para("Estimada Persona Ficticia:"), para("Le ofrecemos el cargo de Analista."));
    let bytes = docx(&body, Some(&para("Empresa Ficticia S.A. · Recursos Humanos")));
    assert_eq!(sniff(&bytes, Path::new("Oferta.DOCX")), Some(Kind::Word));
    assert_eq!(sniff(&bytes, Path::new("oferta.zip")), None, "a ZIP that is not named as Office is not a document");
    let text = read(Kind::Word, bytes).unwrap();
    assert!(text.starts_with("[documento de Word"), "{text}");
    assert!(text.contains("Estimada Persona Ficticia:\nLe ofrecemos el cargo de Analista.\n"), "{text}");
    assert!(text.contains("A\tB\nC & D é\n"), "{text}");
    assert!(text.contains("Concepto | Monto\nBono | 300.000\n"), "{text}");
    assert!(text.contains("--- encabezados, pies de página y notas ---\nEmpresa Ficticia S.A. · Recursos Humanos"), "{text}");
    assert!(!text.contains("BORRADO"), "{text}");
}

#[test]
fn a_zip_named_docx_without_a_body_and_a_legacy_or_protected_office_file_are_refused_by_name() {
    let empty = read(Kind::Word, zip_of(&[("hola.txt", "x")])).unwrap_err();
    assert!(empty.contains("no es un documento de Word válido"), "{empty}");
    let ole = [OLE_MAGIC, &[0u8; 504]].concat();
    assert_eq!(sniff(&ole, Path::new("carta.doc")), Some(Kind::LegacyWord));
    assert_eq!(sniff(&ole, Path::new("carta.docx")), Some(Kind::ProtectedOffice));
    assert_eq!(sniff(&ole, Path::new("datos.xlsx")), Some(Kind::ProtectedOffice));
    assert_eq!(sniff(&ole, Path::new("datos.xls")), Some(Kind::Sheet));
    assert_eq!(sniff(&ole, Path::new("algo.msi")), None);
    assert!(read(Kind::LegacyWord, ole.clone()).unwrap_err().contains("Word antiguo (.doc)"));
    assert!(read(Kind::ProtectedOffice, ole).unwrap_err().contains("protegido con contraseña"));
}

#[test]
fn a_workbook_gives_every_sheet_with_its_rows_and_skips_empty_rows() {
    let bytes = xlsx(&[
        ("Resumen", &[&["Concepto", "Monto"], &["Sueldo", "1850000"], &[], &["Bono", "300000.5"]]),
        ("Notas", &[&["", "solo B1"]]),
    ]);
    assert_eq!(sniff(&bytes, Path::new("plan.xlsx")), Some(Kind::Sheet));
    let text = read(Kind::Sheet, bytes).unwrap();
    assert!(text.starts_with("[hoja de cálculo · 2 hoja(s)"), "{text}");
    assert!(text.contains("--- hoja 1 de 2: «Resumen» (A1:B4, 4 fila(s) × 2 columna(s)) ---\nfila 1: Concepto | Monto\nfila 2: Sueldo | 1850000\nfila 4: Bono | 300000.5\n"), "{text}");
    assert!(text.contains("--- hoja 2 de 2: «Notas» (B1:B1, 1 fila(s) × 1 columna(s)) ---\nfila 1: solo B1\n"), "{text}");
    assert!(!text.contains("fila 3"), "{text}");
}

#[test]
fn a_damaged_workbook_is_refused_and_columns_are_named_as_in_excel() {
    let broken = read(Kind::Sheet, zip_of(&[("xl/workbook.xml", "<no")])).unwrap_err();
    assert!(broken.contains("hoja de cálculo") && broken.contains("no se pudo abrir"), "{broken}");
    assert_eq!([column(0), column(25), column(26), column(701), column(702)], ["A", "Z", "AA", "ZZ", "AAA"]);
}

#[test]
fn a_container_that_expands_past_its_limit_is_refused_before_it_is_parsed() {
    let big = "x".repeat(4096);
    let bytes = zip_of(&[("word/document.xml", big.as_str())]);
    let refused = container_within(&bytes, Kind::Word, 1024).map(|_| ()).unwrap_err();
    assert!(refused.starts_with("el documento de Word se expande a más de") && refused.ends_with("al descomprimirlo: no se lee"), "{refused}");
    assert!(container_within(&bytes, Kind::Word, 8192).is_ok());
}

#[test]
fn extracted_text_is_tidied_and_capped_with_a_notice() {
    assert_eq!(tidy("\n\na  \n\n\n\nb\t \n"), "a\n\nb\n");
    let long = cap("é".repeat(TEXT_BYTES));
    assert!(long.len() < TEXT_BYTES + 200 && long.ends_with("el resto no se extrajo]\n"), "{}", &long[long.len() - 80..]);
    assert_eq!(cap("corto".into()), "corto");
}

#[test]
fn a_parser_panic_is_a_refusal_and_prints_nothing() {
    quiet_panics();
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new().name(THREAD.into()).spawn(move || {
        let caught = std::panic::catch_unwind(|| -> u8 { panic!("parser bug") });
        send.send(caught.is_err()).unwrap();
    }).unwrap();
    assert!(receive.recv_timeout(Duration::from_secs(5)).unwrap());
}

#[test]
fn a_document_over_the_size_limit_is_named_with_its_size() {
    assert_eq!(too_large(Kind::Pdf, 40 * 1024 * 1024), "el PDF pesa 40 MiB y solo se leen documentos de hasta 32 MiB");
}

#[test]
fn a_text_file_that_mentions_the_pdf_header_is_not_a_pdf() {
    assert_eq!(sniff(b"# Notes\nA PDF starts with %PDF-1.7\n", Path::new("notes.md")), None);
    assert_eq!(sniff(b"garbage before\n%PDF-1.4\n", Path::new("scan.pdf")), Some(Kind::Pdf), "a named PDF may carry bytes before its header");
    assert_eq!(sniff(b"%PDF-1.4\n", Path::new("no-name")), Some(Kind::Pdf), "a header at the first byte is a PDF whatever the name");
}
