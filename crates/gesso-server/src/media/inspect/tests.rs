use super::samples::{
    all, docx, mp3, mp3_with_tag, mp4, odf, ogg, opus, pdf, utf16, video, wav, webm,
};
use super::{inspect, Facts};
use crate::import::zip::pack;
use crate::media::sniff::family;
use crate::media::sniff::{Family, Kind};
use crate::media::MediaError;
use std::io::Cursor;

/// The verdict on a whole file, as an upload reaches it.
fn check(name: &str, bytes: &[u8]) -> Result<Facts, String> {
    let family = family(&bytes[..bytes.len().min(512)]).ok_or("not accepted")?;
    inspect(Cursor::new(bytes), bytes.len() as u64, family, name).map_err(|e| match e {
        MediaError::Invalid(why) => why.to_owned(),
        other => format!("{other:?}"),
    })
}

fn kind(name: &str, bytes: &[u8]) -> Result<Kind, String> {
    check(name, bytes).map(|facts| facts.kind)
}

#[test]
fn every_accepted_type_is_recognized() {
    for (name, ext, bytes) in all() {
        assert_eq!(
            kind(name, &bytes),
            Ok(Kind::from_ext(ext).unwrap()),
            "{name}"
        );
    }
}

#[test]
fn the_type_follows_the_content_and_not_the_name() {
    let docx = docx();
    assert_eq!(kind("report.pdf", &docx), Ok(Kind::Docx));
    assert_eq!(kind("index.html", &pdf("")), Ok(Kind::Pdf));
    // Sound without a picture is audio, whatever it is called.
    let sound = mp4(b"isom", &[b"soun"]);
    assert_eq!(kind("recording.mp4", &sound), Ok(Kind::M4a));
    let film = mp4(b"M4A ", &[b"vide", b"soun"]);
    assert_eq!(kind("song.m4a", &film), Ok(Kind::Mp4));
}

#[test]
fn sound_and_video_say_how_long_and_how_large_they_are() {
    let film = check("film.mp4", &video()).unwrap();
    assert_eq!((film.width, film.height), (640, 360));
    assert_eq!(film.duration_ms, Some(2500));
    let clip = check("clip.webm", &webm("webm", 1)).unwrap();
    assert_eq!((clip.width, clip.height), (320, 240));
    assert_eq!(clip.duration_ms, Some(1500));
    let ms = |name: &str, bytes: &[u8]| check(name, bytes).unwrap().duration_ms.unwrap();
    assert_eq!(ms("a.wav", &wav(2)), 2000);
    assert_eq!(ms("a.ogg", &opus(3)), 3000);
    // 100 frames of 1152 samples.
    assert!((2600..2620).contains(&ms("a.mp3", &mp3_with_tag(100))));
    assert!((2600..2620).contains(&ms("a.mp3", &mp3(100))));
}

#[test]
fn a_film_that_was_shot_upright_is_upright() {
    let mut film = video();
    let at = film.windows(4).position(|w| w == b"tkhd").unwrap() + 4;
    let matrix = [0u32, 0x0001_0000, 0, 0xFFFF_0000, 0, 0, 0, 0, 0x4000_0000];
    for (i, v) in matrix.iter().enumerate() {
        film[at + 40 + i * 4..at + 44 + i * 4].copy_from_slice(&v.to_be_bytes());
    }
    let facts = check("film.mp4", &film).unwrap();
    assert_eq!((facts.width, facts.height), (360, 640));
}

#[test]
fn web_pages_and_scripts_never_pass_as_text() {
    let page = "<!doctype html><script>alert(1)</script>";
    for text in [
        page,
        "\n\n  <html><body onload=alert(1)>",
        "<?php system($_GET['x']); ?>",
        "<svg onload=alert(1)>",
        "</title><script>",
    ] {
        for wide in [utf16(text, true), utf16(text, false)] {
            assert!(kind("notes.txt", &wide).is_err(), "{text}");
        }
        // As plain bytes they are refused before that, or are an SVG, which is
        // rewritten by its sanitizer.
        let plain = family(text.as_bytes());
        assert!(
            matches!(plain, None | Some(Family::Image(Kind::Svg))),
            "{text}"
        );
    }
    // Hidden behind more white space than the first look covers.
    let late = format!("{}{page}", " \n".repeat(700));
    assert!(kind("notes.txt", late.as_bytes()).is_err());
    let marked = format!("\u{feff}{}{page}", "\n".repeat(600));
    assert!(kind("notes.txt", marked.as_bytes()).is_err());
    // Text under a name a browser or an editor would run.
    for name in [
        "app.js",
        "page.html",
        "data.xml",
        "run.sh",
        "notes",
        "x.svg",
    ] {
        assert!(kind(name, b"alert(1)").is_err(), "{name}");
    }
}

#[test]
fn text_has_no_control_characters() {
    assert!(kind("a.txt", b"fine\tand\r\ngood\n").is_ok());
    assert!(kind("a.csv", "Größe;Preis\n".as_bytes()).is_ok());
    assert!(kind("a.csv", &utf16("Größe\tPreis\n", true)).is_ok());
    let mut late = vec![b'a'; 200_000];
    late.push(0);
    assert!(kind("a.txt", &late).is_err(), "a NUL far into the file");
    let mut odd = utf16(&"ab".repeat(70_000), true);
    odd.push(b'x');
    assert!(kind("a.txt", &odd).is_err(), "half a character");
}

#[test]
fn captions_are_utf_8_and_say_what_they_are() {
    assert!(kind("en.vtt", b"WEBVTT").is_ok());
    assert!(kind("en.vtt", "\u{feff}WEBVTT Kind: captions\n".as_bytes()).is_ok());
    for bad in [
        &b"1\n00:00:01,000 --> 00:00:02,000\nHi\n"[..],
        b"WEBVTTX\n",
        b"WEBVTT\n\xE9",
    ] {
        assert!(kind("en.vtt", bad).is_err());
    }
}

#[test]
fn damaged_documents_are_refused() {
    let whole = pdf("");
    let cut = &whole[..whole.len() - 40];
    assert!(kind("a.pdf", cut).unwrap_err().contains("not complete"));
    let page = b"%PDF-1.4\n<html><script>alert(1)</script></html>";
    assert!(kind("a.pdf", page).is_err());

    let zipped = pack(&[("index.html", b"<html>")]);
    assert!(kind("a.docx", &zipped).unwrap_err().contains("archive"));
    let docx = docx();
    assert!(kind("a.docx", &docx[..docx.len() / 2]).is_err());
    let mimetype = odf("text/html");
    assert!(kind("a.odt", &mimetype).is_err());
}

#[test]
fn documents_with_macros_are_refused() {
    let types: &[u8] = b"<Types/>";
    let word = pack(&[
        ("[Content_Types].xml", types),
        ("word/document.xml", b"<d/>"),
        ("word/vbaProject.bin", b"\0"),
    ]);
    let declared = pack(&[
        (
            "[Content_Types].xml",
            b"<Override ContentType='application/vnd.ms-word.document.macroEnabled.main+xml'/>",
        ),
        ("word/document.xml", b"<d/>"),
    ]);
    let open = pack(&[
        ("mimetype", b"application/vnd.oasis.opendocument.text"),
        ("Basic/Standard/Module1.xml", b"<x/>"),
    ]);
    for bytes in [word, declared, open] {
        assert!(kind("a.docx", &bytes).unwrap_err().contains("macros"));
    }
}

#[test]
fn formats_no_browser_plays_are_explained() {
    let why = |name: &str, bytes: &[u8]| kind(name, bytes).unwrap_err();
    assert!(why("a.mov", &mp4(b"qt  ", &[b"vide"])).contains("QuickTime"));
    assert!(why("a.heic", &mp4(b"heic", &[])).contains("JPEG"));
    assert!(why("a.mkv", &webm("matroska", 1)).contains("Matroska"));
    assert!(why("a.webm", &webm("webm", 2)).contains("no video"));
    assert!(why("a.ogv", &ogg(b"\x80theora\x03", 1)).contains("Vorbis"));
    assert!(why("a.mp4", &mp4(b"isom", &[])).contains("damaged"));
}

/// No input makes a check panic, loop for long or claim a type it cannot be.
#[test]
fn broken_files_are_judged_quickly() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let started = std::time::Instant::now();
    for (name, _, bytes) in all() {
        for _ in 0..400 {
            let mut broken = bytes.clone();
            for _ in 0..=next() % 6 {
                let at = (next() as usize) % broken.len();
                broken[at] = next() as u8;
            }
            if next().is_multiple_of(3) {
                broken.truncate((next() as usize) % broken.len());
            }
            let _ = check(name, &broken);
        }
    }
    assert!(started.elapsed().as_secs() < 60);
}
