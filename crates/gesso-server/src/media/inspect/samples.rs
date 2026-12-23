//! Small files of every accepted type, built by hand.

use crate::import::zip::pack;

pub fn pdf(script: &str) -> Vec<u8> {
    let objects = [
        format!("<</Type/Catalog/Pages 2 0 R/OpenAction<</S/JavaScript/JS({script})>>>>"),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>".to_owned(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut at = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        at.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str("xref\n0 4\n0000000000 65535 f \n");
    for offset in at {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer<</Size 4/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n"
    ));
    out.into_bytes()
}

const TYPES: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#;

pub fn office(main: &str) -> Vec<u8> {
    pack(&[
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", b"<Relationships/>"),
        (main, b"<document/>"),
    ])
}

pub fn docx() -> Vec<u8> {
    office("word/document.xml")
}

pub fn odf(mime: &str) -> Vec<u8> {
    pack(&[
        ("mimetype", mime.as_bytes()),
        ("META-INF/manifest.xml", b"<manifest/>"),
        ("content.xml", b"<office/>"),
    ])
}

/// `frames` frames of 128 kbit/s at 44.1 kHz.
pub fn mp3(frames: usize) -> Vec<u8> {
    let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
    frame.resize(417, 0);
    frame.repeat(frames)
}

pub fn mp3_with_tag(frames: usize) -> Vec<u8> {
    let mut out = b"ID3\x04\0\0\0\0\x02\0".to_vec();
    out.resize(10 + 256, 0);
    out.extend(mp3(frames));
    out
}

pub fn wav(seconds: u32) -> Vec<u8> {
    let rate = 8000u32;
    let data = rate * seconds;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(rate.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend([1, 0, 8, 0]);
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    out.resize(out.len() + data as usize, 128);
    out
}

/// One page that starts a stream and one that ends it.
pub fn ogg(first_packet: &[u8], granule: u64) -> Vec<u8> {
    let page = |flags: u8, granule: u64, body: &[u8]| {
        let mut out = b"OggS\0".to_vec();
        out.push(flags);
        out.extend(granule.to_le_bytes());
        out.extend([0; 12]);
        out.push(1);
        out.push(body.len() as u8);
        out.extend(body);
        out
    };
    let mut out = page(2, 0, first_packet);
    out.extend(page(4, granule, &[0; 20]));
    out
}

pub fn opus(seconds: u64) -> Vec<u8> {
    ogg(b"OpusHead\x01\x02\0\0\x80\xBB\0\0\0\0\0", seconds * 48_000)
}

fn mp4_box(name: &[u8; 4], body: &[&[u8]]) -> Vec<u8> {
    let body = body.concat();
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(name);
    out.extend(body);
    out
}

/// `tracks` are `vide` or `soun`. 640 by 360, 2.5 seconds.
pub fn mp4(brand: &[u8; 4], tracks: &[&[u8; 4]]) -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", &[brand, &[0; 4], brand]);
    let mut header = vec![0; 12];
    header.extend(1000u32.to_be_bytes());
    header.extend(2500u32.to_be_bytes());
    header.resize(100, 0);
    let mut parts = mp4_box(b"mvhd", &[&header]);
    for track in tracks {
        let mut tkhd = vec![0u8; 84];
        tkhd[40..44].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        tkhd[56..60].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        if *track == b"vide" {
            tkhd[76..80].copy_from_slice(&(640u32 << 16).to_be_bytes());
            tkhd[80..84].copy_from_slice(&(360u32 << 16).to_be_bytes());
        }
        let hdlr = mp4_box(b"hdlr", &[&[0; 8], *track, &[0; 13]]);
        let mdia = mp4_box(b"mdia", &[&hdlr]);
        parts.extend(mp4_box(b"trak", &[&mp4_box(b"tkhd", &[&tkhd]), &mdia]));
    }
    let moov = mp4_box(b"moov", &[&parts]);
    [ftyp, moov, mp4_box(b"mdat", &[&[0; 64]])].concat()
}

pub fn video() -> Vec<u8> {
    mp4(b"isom", &[b"vide", b"soun"])
}

fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x40 | (body.len() >> 8) as u8);
    out.push(body.len() as u8);
    out.extend(body);
    out
}

/// 320 by 240 and 1.5 seconds. `track` is 1 for video, 2 for audio.
pub fn webm(doc_type: &str, track: u8) -> Vec<u8> {
    let head = element(&[0x42, 0x82], doc_type.as_bytes());
    let info = element(&[0x44, 0x89], &1500f32.to_be_bytes());
    let size = [
        element(&[0xB0], &320u16.to_be_bytes()),
        element(&[0xBA], &240u16.to_be_bytes()),
    ];
    let entry = [element(&[0x83], &[track]), element(&[0xE0], &size.concat())];
    let segment = [
        element(&[0x15, 0x49, 0xA9, 0x66], &info),
        element(
            &[0x16, 0x54, 0xAE, 0x6B],
            &element(&[0xAE], &entry.concat()),
        ),
        element(&[0x1F, 0x43, 0xB6, 0x75], &[0; 32]),
    ];
    let mut out = element(&[0x1A, 0x45, 0xDF, 0xA3], &head);
    out.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment.concat()));
    out
}

pub fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mark = if little { [0xFF, 0xFE] } else { [0xFE, 0xFF] };
    let units = text.encode_utf16().flat_map(|unit| {
        if little {
            unit.to_le_bytes()
        } else {
            unit.to_be_bytes()
        }
    });
    mark.into_iter().chain(units).collect()
}

/// A name and content for every type that is not an image.
pub fn all() -> Vec<(&'static str, &'static str, Vec<u8>)> {
    let ods = "application/vnd.oasis.opendocument.spreadsheet";
    let odt = "application/vnd.oasis.opendocument.text";
    vec![
        ("Menu.pdf", "pdf", pdf("app.alert(1)")),
        (
            "notes.txt",
            "txt",
            b"Tea at four.\nCake at five.\n".to_vec(),
        ),
        ("prices.csv", "csv", b"name;price\nTea;4\n".to_vec()),
        ("Offer.docx", "docx", docx()),
        ("Budget.xlsx", "xlsx", office("xl/workbook.xml")),
        ("Talk.pptx", "pptx", office("ppt/presentation.xml")),
        ("Letter.odt", "odt", odf(odt)),
        ("Table.ods", "ods", odf(ods)),
        (
            "en.vtt",
            "vtt",
            b"WEBVTT\n\n00:00.000 --> 00:01.000\nHi\n".to_vec(),
        ),
        ("song.mp3", "mp3", mp3_with_tag(100)),
        ("talk.m4a", "m4a", mp4(b"M4A ", &[b"soun"])),
        ("birds.ogg", "ogg", opus(3)),
        ("bell.wav", "wav", wav(2)),
        ("film.mp4", "mp4", video()),
        ("clip.webm", "webm", webm("webm", 1)),
    ]
}
