//! Serialisierung der PDF-Objekte (PDF 1.4): Katalog, Seitenbaum, Schriften,
//! Bilder (FlateDecode), Inhaltsströme, Dokumentinfo, Querverweistabelle.

use std::io::Write;

use flate2::{Compression, write::ZlibEncoder};

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// RGB, 8 bit
    pub rgb: Vec<u8>,
}

pub struct PageContent {
    pub ops: Vec<u8>,
    /// Indizes in `images`, die auf dieser Seite verwendet werden
    pub images: Vec<usize>,
}

pub struct Info<'a> {
    pub title: &'a str,
    pub author: &'a str,
    pub subject: &'a str,
    pub creator: &'a str,
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::new(6));
    e.write_all(data).expect("Speicher");
    e.finish().expect("Speicher")
}

/// PDF-Textstring: ASCII direkt, sonst UTF-16BE mit BOM (hex).
fn text_string(s: &str) -> String {
    if s.chars().all(|c| c.is_ascii() && !c.is_control()) {
        let esc = s.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        format!("({esc})")
    } else {
        let mut h = String::from("<FEFF");
        for u in s.encode_utf16() {
            h.push_str(&format!("{u:04X}"));
        }
        h.push('>');
        h
    }
}

pub fn write_pdf(pages: &[PageContent], images: &[Image], page_size: (f64, f64), info: &Info) -> Vec<u8> {
    // Objektnummern: 1 Katalog, 2 Seitenbaum, 3–5 Schriften, 6 Info,
    // danach Bilder, danach je Seite (Seite, Inhalt)
    let n_fixed = 6;
    let img_id = |i: usize| n_fixed + 1 + i;
    let page_id = |p: usize| n_fixed + 1 + images.len() + 2 * p;
    let total = n_fixed + images.len() + 2 * pages.len();

    let mut out: Vec<u8> = Vec::new();
    let mut offsets = vec![0usize; total + 1];
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut obj = |out: &mut Vec<u8>, id: usize, body: &[u8]| {
        offsets[id] = out.len();
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };

    obj(&mut out, 1, b"<< /Type /Catalog /Pages 2 0 R /PageMode /UseNone >>");
    let kids: Vec<String> = (0..pages.len()).map(|p| format!("{} 0 R", page_id(p))).collect();
    obj(
        &mut out,
        2,
        format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" ")).as_bytes(),
    );
    for (id, name) in [(3, "Helvetica"), (4, "Helvetica-Bold"), (5, "Helvetica-Oblique")] {
        obj(
            &mut out,
            id,
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").as_bytes(),
        );
    }
    let now = chrono::Local::now().format("D:%Y%m%d%H%M%S").to_string();
    obj(
        &mut out,
        6,
        format!(
            "<< /Title {} /Author {} /Subject {} /Creator {} /Producer {} /CreationDate ({now}) >>",
            text_string(info.title),
            text_string(info.author),
            text_string(info.subject),
            text_string(info.creator),
            text_string(info.creator)
        )
        .as_bytes(),
    );
    for (i, im) in images.iter().enumerate() {
        let data = deflate(&im.rgb);
        let mut body = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            im.width,
            im.height,
            data.len()
        )
        .into_bytes();
        body.extend_from_slice(&data);
        body.extend_from_slice(b"\nendstream");
        obj(&mut out, img_id(i), &body);
    }
    for (p, pg) in pages.iter().enumerate() {
        let xobj: Vec<String> = pg.images.iter().map(|i| format!("/Im{i} {} 0 R", img_id(*i))).collect();
        obj(
            &mut out,
            page_id(p),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> /XObject << {} >> >> /Contents {} 0 R >>",
                page_size.0,
                page_size.1,
                xobj.join(" "),
                page_id(p) + 1
            )
            .as_bytes(),
        );
        let data = deflate(&pg.ops);
        let mut body = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(&data);
        body.extend_from_slice(b"\nendstream");
        obj(&mut out, page_id(p) + 1, &body);
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", total + 1).as_bytes());
    for off in &offsets[1..] {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n", total + 1).as_bytes());
    out
}
