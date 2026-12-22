//! The documents the tests attach to a message, made here: no file of anyone's.

use std::io::Write as _;

/// What a page that says `words` draws.
fn said(words: &str) -> String {
    format!("BT /F1 24 Tf 72 700 Td ({words}) Tj ET")
}

/// What a scanned page draws here: a shape and no text.
const SCANNED: &str = "72 72 400 600 re f";

/// A one-page PDF that says `words`.
pub fn pdf(words: &str) -> Vec<u8> {
    pages(&[said(words)], "")
}

/// A PDF of `count` pages that hold a drawing and no text, as a scan has none.
pub fn scan(count: usize) -> Vec<u8> {
    pages(&vec![SCANNED.to_owned(); count], "")
}

/// A typed letter that says `words`, then `annexes` scanned pages, then a last page of text.
pub fn letter_with_annexes(words: &str, annexes: usize) -> Vec<u8> {
    let mut all = vec![said(words)];
    all.extend(vec![SCANNED.to_owned(); annexes]);
    all.push(said("Signed in June"));
    pages(&all, "")
}

/// A PDF behind a password: what opens it is the handler's, which nothing here satisfies.
pub fn locked_pdf() -> Vec<u8> {
    let entry = "28bf4e5e4e758a4164004e56fffa01082e2e00b6d0683e802f0ca9fe6453697a";
    pages(
        &[said("Not to be read")],
        &format!(
            " /ID [<00112233445566778899aabbccddeeff> <00112233445566778899aabbccddeeff>] \
             /Encrypt << /Filter /Standard /V 2 /R 3 /Length 128 /P -3904 /O <{entry}> /U <{entry}> >>"
        ),
    )
}

/// A PDF of a page for each of `streams`, `trailer` added to the trailer's entries.
fn pages(streams: &[String], trailer: &str) -> Vec<u8> {
    let count = streams.len();
    let kids: Vec<String> = (0..count).map(|n| format!("{} 0 R", 4 + 2 * n)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {count} >>",
            kids.join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for (n, stream) in streams.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R \
             /Resources << /Font << /F1 3 0 R >> >> >>",
            5 + 2 * n
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ));
    }
    let mut out = "%PDF-1.4\n".to_owned();
    let mut offsets = Vec::new();
    for (n, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", n + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R{trailer} >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// A Word document that says `words`: a zip of its three parts, stored.
pub fn docx(words: &str) -> Vec<u8> {
    zipped(words, false)
}

/// A Word document of a few hundred kilobytes whose text is `mib` MiB once inflated.
pub fn docx_bomb(mib: usize) -> Vec<u8> {
    zipped(&"a".repeat(mib * 1024 * 1024), true)
}

/// The three parts of a Word document that says `words`, deflated or stored.
fn zipped(words: &str, deflate: bool) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                "{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                 <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
            ),
        ),
        (
            "word/document.xml",
            format!(
                "{head}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                 <w:body><w:p><w:r><w:t>{words}</w:t></w:r></w:p></w:body></w:document>"
            ),
        ),
    ];
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, part) in &parts {
        let mut crc = flate2::Crc::new();
        crc.update(part.as_bytes());
        let data = match deflate {
            true => {
                let mut encoder =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
                encoder.write_all(part.as_bytes()).unwrap();
                encoder.finish().unwrap()
            }
            false => part.as_bytes().to_vec(),
        };
        let mut common = Vec::new();
        for field in [20u16, 0, if deflate { 8 } else { 0 }, 0, 0x21] {
            common.extend(field.to_le_bytes());
        }
        for field in [crc.sum(), data.len() as u32, part.len() as u32] {
            common.extend(field.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());
        let offset = out.len() as u32;
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(&data);
        directory.extend(0x0201_4b50u32.to_le_bytes());
        directory.extend(20u16.to_le_bytes());
        directory.extend(&common);
        // No comment, the first disk, no attributes.
        directory.extend([0u8; 10]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend(&directory);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend([parts.len() as u16; 2].map(u16::to_le_bytes).concat());
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}
