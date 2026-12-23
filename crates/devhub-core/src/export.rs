//! Minimal .xlsx and .zip writers (no dependency besides deflate), same output as the old
//! TypeScript writer: inline strings + numbers, first row of each sheet bold.

use std::io::Write;

use flate2::write::DeflateEncoder;
use flate2::Compression;

pub enum Cell {
    Str(String),
    Num(f64),
}

impl From<&str> for Cell {
    fn from(s: &str) -> Self {
        Cell::Str(s.to_string())
    }
}
impl From<String> for Cell {
    fn from(s: String) -> Self {
        Cell::Str(s)
    }
}
impl From<f64> for Cell {
    fn from(n: f64) -> Self {
        Cell::Num(n)
    }
}
impl From<i64> for Cell {
    fn from(n: i64) -> Self {
        Cell::Num(n as f64)
    }
}

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<Cell>>,
}

fn crc32(buf: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, t) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    let mut c = 0xffff_ffffu32;
    for b in buf {
        c = table[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xffff_ffff
}

/// A zip archive (deflate, UTF-8 names).
pub fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).expect("deflate");
        let body = enc.finish().expect("deflate");
        let crc = crc32(data);
        let n = name.as_bytes();
        let le16 = |v: u16| v.to_le_bytes();
        let le32 = |v: u32| v.to_le_bytes();
        // Local header.
        out.extend(le32(0x0403_4b50));
        out.extend(le16(20));
        out.extend(le16(0x0800));
        out.extend(le16(8));
        out.extend(le16(0));
        out.extend(le16(0x21));
        out.extend(le32(crc));
        out.extend(le32(body.len() as u32));
        out.extend(le32(data.len() as u32));
        out.extend(le16(n.len() as u16));
        out.extend(le16(0));
        out.extend(n);
        out.extend(&body);
        // Central directory entry.
        central.extend(le32(0x0201_4b50));
        central.extend(le16(20));
        central.extend(le16(20));
        central.extend(le16(0x0800));
        central.extend(le16(8));
        central.extend(le16(0));
        central.extend(le16(0x21));
        central.extend(le32(crc));
        central.extend(le32(body.len() as u32));
        central.extend(le32(data.len() as u32));
        central.extend(le16(n.len() as u16));
        central.extend([0u8; 12]); // extra, comment, disk, internal attrs, external attrs
        central.extend(le32(offset));
        central.extend(n);
    }
    let cd_offset = out.len() as u32;
    let cd_len = central.len() as u32;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend(cd_len.to_le_bytes());
    out.extend(cd_offset.to_le_bytes());
    out.extend([0u8; 2]);
    out
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' => {}
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

fn col(i: usize) -> String {
    let mut s = Vec::new();
    let mut n = i + 1;
    while n > 0 {
        s.push((b'A' + ((n - 1) % 26) as u8) as char);
        n = (n - 1) / 26;
    }
    s.iter().rev().collect()
}

/// Like JS `String(n)` for the numbers we write.
pub fn js_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn sheet_xml(rows: &[Vec<Cell>]) -> String {
    let mut body = String::new();
    for (ri, r) in rows.iter().enumerate() {
        body.push_str(&format!("<row r=\"{}\">", ri + 1));
        for (ci, v) in r.iter().enumerate() {
            let rf = format!("{}{}", col(ci), ri + 1);
            let style = if ri == 0 { " s=\"1\"" } else { "" };
            match v {
                Cell::Num(n) if n.is_finite() => {
                    body.push_str(&format!("<c r=\"{rf}\"{style}><v>{}</v></c>", js_num(*n)))
                }
                Cell::Num(n) => body.push_str(&format!(
                    "<c r=\"{rf}\" t=\"inlineStr\"{style}><is><t xml:space=\"preserve\">{}</t></is></c>",
                    js_num(*n)
                )),
                Cell::Str(s) => body.push_str(&format!(
                    "<c r=\"{rf}\" t=\"inlineStr\"{style}><is><t xml:space=\"preserve\">{}</t></is></c>",
                    esc(s)
                )),
            }
        }
        body.push_str("</row>");
    }
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{body}</sheetData></worksheet>")
}

pub fn xlsx(sheets: &[Sheet]) -> Vec<u8> {
    const X: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let overrides: String = (1..=sheets.len())
        .map(|i| format!("<Override PartName=\"/xl/worksheets/sheet{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"))
        .collect();
    let sheet_list: String = sheets
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let name: String = s.name.chars().take(31).collect();
            format!("<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>", esc(&name), i + 1, i + 1)
        })
        .collect();
    let rels: String = (1..=sheets.len())
        .map(|i| format!("<Relationship Id=\"rId{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{i}.xml\"/>"))
        .collect();
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), format!("{X}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>{overrides}</Types>").into_bytes()),
        ("_rels/.rels".into(), format!("{X}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>").into_bytes()),
        ("xl/workbook.xml".into(), format!("{X}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{sheet_list}</sheets></workbook>").into_bytes()),
        ("xl/_rels/workbook.xml.rels".into(), format!("{X}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>", sheets.len() + 1).into_bytes()),
        ("xl/styles.xml".into(), format!("{X}<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border/></borders><cellStyleXfs count=\"1\"><xf/></cellStyleXfs><cellXfs count=\"2\"><xf fontId=\"0\"/><xf fontId=\"1\" applyFont=\"1\"/></cellXfs></styleSheet>").into_bytes()),
    ];
    for (i, s) in sheets.iter().enumerate() {
        files.push((format!("xl/worksheets/sheet{}.xml", i + 1), sheet_xml(&s.rows).into_bytes()));
    }
    zip(&files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_columns() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(col(0), "A");
        assert_eq!(col(25), "Z");
        assert_eq!(col(26), "AA");
        assert_eq!(js_num(8.0), "8");
        assert_eq!(js_num(0.5), "0.5");
    }

    #[test]
    fn zip_opens_with_unzip() {
        let z = xlsx(&[Sheet { name: "A&B".into(), rows: vec![vec!["x<y".into(), 1.5.into()]] }]);
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("t.xlsx");
        std::fs::write(&f, &z).unwrap();
        let out = std::process::Command::new("unzip").arg("-p").arg(&f).arg("xl/worksheets/sheet1.xml").output().unwrap();
        let xml = String::from_utf8_lossy(&out.stdout);
        assert!(xml.contains("x&lt;y") && xml.contains("<v>1.5</v>"), "{xml}");
    }
}
