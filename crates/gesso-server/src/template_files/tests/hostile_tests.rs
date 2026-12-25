//! A template file from somebody who means harm.

use super::*;

/// These blocks are refused, with a sentence that says why.
#[track_caller]
fn refused(blocks: Value, why: &str) {
    let answer = taken(&file_of(&with_blocks(blocks.clone())));
    let sentence = answer.expect_err(&blocks.to_string());
    assert!(sentence.contains(why), "{sentence}");
}

#[test]
fn what_no_edit_could_store_is_refused() {
    refused(
        json!([{ "id": "a", "kind": "script" }]),
        "no block “script”",
    );
    refused(json!([{ "id": "a", "kind": "iframe" }]), "no block");
    refused(
        json!([{ "id": "a", "kind": "text", "props": { "text": "x", "onclick": "alert(1)" } }]),
        "no setting “onclick”",
    );
    refused(
        json!([{ "id": "a", "kind": "text", "text": "x" }, { "id": "a", "kind": "text", "text": "y" }]),
        "same id",
    );
    refused(
        json!([{ "id": "a", "kind": "heading", "props": { "text": "x", "level": 9 } }]),
        "cannot be used",
    );
    for (key, css) in [
        ("background-image", "url(https://spy.example/x.png)"),
        ("color", "red;} body{display:none"),
        ("color", "expression(alert(1))"),
        ("behavior", "url(x.htc)"),
        ("-moz-binding", "url(x)"),
        ("color", "var(--site-c-nowhere)"),
        ("width", "calc(1px + url(x))"),
    ] {
        refused(
            json!([{ "id": "a", "kind": "text", "text": "x", "style": { key: css } }]),
            "cannot be used",
        );
    }
}

#[test]
fn a_tree_that_is_too_deep_or_too_large_is_refused() {
    let mut deep = json!({ "id": "x", "kind": "container" });
    for i in 0..40 {
        deep = json!({ "id": format!("d{i}"), "kind": "container", "children": [deep] });
    }
    refused(json!([deep]), "too deep");
    let many = |n: usize| -> Vec<Value> {
        let all = 0..n;
        all.map(|i| json!({ "id": format!("n{i}"), "kind": "text", "text": "x" }))
            .collect()
    };
    refused(many(600).into(), "too many children");
    let groups: Vec<Value> = (0..10)
        .map(|g| {
            let mut children = many(500);
            for child in &mut children {
                child["id"] = format!("{g}-{}", child["id"].as_str().unwrap()).into();
            }
            json!({ "id": format!("g{g}"), "kind": "container", "children": children })
        })
        .collect();
    refused(groups.into(), "node limit");
    let long = "x".repeat(40 * 1024);
    refused(
        json!([{ "id": "a", "kind": "text", "text": long }]),
        "exceeds size limit",
    );
    // Deeper than any parser follows.
    let nested = format!(
        r#"{{"gesso":1,"template":{{"name":"x"}},"pages":{}{}}}"#,
        "[".repeat(5000),
        "]".repeat(5000)
    );
    let answer = taken(&zipped(&[("template.json", nested.as_bytes())]));
    assert!(answer.unwrap_err().contains("cannot be read"));
}

#[test]
fn nothing_is_loaded_from_another_host() {
    let document = with_blocks(json!([
        { "id": "a", "kind": "image", "props": { "src": "https://spy.example/pixel.gif", "alt": "A" } },
        { "id": "b", "kind": "image", "props": { "src": "data:image/svg+xml,<svg onload=alert(1)>", "alt": "B" } },
        { "id": "c", "kind": "image", "props": { "src": "/media/0000.png", "alt": "C" } },
        { "id": "d", "kind": "image", "props": { "src": "picture:gone", "alt": "D" } },
        { "id": "e", "kind": "embed", "props": { "href": "https://spy.example/frame" } },
        { "id": "f", "kind": "text", "props": { "rich": true, "text":
            "<p onclick=\"x()\">Hi <img src=\"https://spy.example/2.gif\"><img src='/media/1.png'>\
             <script>alert(1)</script><a href=\"javascript:alert(1)\">go</a>\
             <a href=\"https://shop.example/a\">shop</a><iframe src=\"https://spy.example\"></iframe></p>" } },
        { "id": "g", "kind": "button", "props": { "label": "Go", "href": "https://pay.example/?x=1" } },
    ]));
    let (stored, notes) = taken(&file_of(&document)).unwrap();
    for word in [
        "spy.example",
        "onload",
        "onclick",
        "script",
        "iframe",
        "/media/",
        "data:",
        "picture:",
    ] {
        assert!(!stored.contains(word), "{word} in {stored}");
    }
    // Where its links lead is said before anybody uses it.
    assert!(
        stored.contains(r#""hosts":["pay.example","shop.example"]"#),
        "{stored}"
    );
    let notes = notes.join("\n");
    assert!(
        notes.contains(r#""picture_elsewhere" spy.example 1"#),
        "{notes}"
    );
    assert!(
        notes.contains(r#""embed" https://spy.example/frame 1"#),
        "{notes}"
    );
    assert!(notes.contains(r#""picture_missing" gone 1"#), "{notes}");
}

#[test]
fn a_link_that_runs_something_is_left_out() {
    for href in [
        "javascript:alert(1)",
        " JaVaScRiPt:alert(1)",
        "data:text/html,<script>",
        "vbscript:x",
        "file:///etc/passwd",
        "//evil.example",
        "\\\\evil.example",
        "/media/secret.pdf",
    ] {
        let block =
            json!([{ "id": "a", "kind": "button", "props": { "label": "Go", "href": href } }]);
        let (stored, notes) = taken(&file_of(&with_blocks(block))).unwrap();
        assert!(!stored.contains("href"), "{href}: {stored}");
        assert_eq!(notes.len(), 1, "{href}");
    }
}

#[test]
fn names_turn_no_text_and_unknown_keys_are_refused() {
    let mut document = with_blocks(json!([]));
    document["template"]["name"] = "Shop\u{202E}gnp".into();
    document["pages"][0]["title"] = "\u{202E}Offer\u{0}".into();
    let (stored, _) = taken(&file_of(&document)).unwrap();
    assert!(stored.contains(r#""title":"Offer""#), "{stored}");
    for (at, key) in [
        ("", "head_html"),
        ("/pages/0", "published"),
        ("/template", "url"),
    ] {
        let mut document = with_blocks(json!([]));
        document.pointer_mut(at).unwrap()[key] = "<script>".into();
        let answer = taken(&file_of(&document));
        assert!(answer.unwrap_err().contains("cannot be read"), "{key}");
    }
    let mut later = with_blocks(json!([]));
    later["gesso"] = 2.into();
    later["something"] = "new".into();
    assert!(taken(&file_of(&later))
        .unwrap_err()
        .contains("newer version"));
}

/// Settings that would send visitors or search engines elsewhere stay behind.
#[test]
fn a_page_brings_only_its_texts_for_search() {
    let mut document = with_blocks(json!([]));
    document["pages"][0]["seo"] = json!({
        "title": "Offers", "canonical": "https://evil.example/", "noindex": true,
        "social_image": "https://spy.example/x.png", "gesso_redirects": ["/"],
        "import": { "nodes": { "x": { "href": "javascript:alert(1)" } } },
    });
    let (stored, _) = taken(&file_of(&document)).unwrap();
    assert!(stored.contains(r#""seo":{"title":"Offers"}"#), "{stored}");
}

#[test]
fn archives_that_attack_the_reader_are_refused() {
    let document = with_blocks(json!([])).to_string();
    let document = document.as_bytes();
    // A zip of nothing but spaces.
    let bomb = vec![b' '; 3 * 1024 * 1024];
    for how in [
        zip::CompressionMethod::Deflated,
        zip::CompressionMethod::Stored,
    ] {
        let answer = taken(&packed(&[("template.json", &bomb)], how));
        assert!(answer.unwrap_err().contains("too large"));
    }
    let bomb: &[(&str, &[u8])] = &[("template.json", document), ("pictures/a.png", &bomb)];
    let answer = taken(&packed(bomb, zip::CompressionMethod::Deflated));
    assert!(answer.unwrap_err().contains("too large"));
    for path in ["../template.json", "/etc/passwd", "a/../../b"] {
        let answer = taken(&zipped(&[("template.json", document), (path, b"x")]));
        assert!(answer.unwrap_err().contains("not allowed"), "{path}");
    }
    let names: Vec<String> = (0..200).map(|i| format!("pictures/{i}.png")).collect();
    let mut files: Vec<(&str, &[u8])> = vec![("template.json", document)];
    files.extend(names.iter().map(|name| (name.as_str(), &b"x"[..])));
    assert!(taken(&zipped(&files))
        .unwrap_err()
        .contains("too many files"));
    let twice = zipped(&[("template.json", document), ("TEMPLATE.JSON", document)]);
    assert!(taken(&twice).is_err());
    assert!(taken(&vec![0; 100]).is_err());
    assert!(taken(&vec![0; MAX_FILE + 1])
        .unwrap_err()
        .contains("too large"));
    assert!(taken(b"").is_err());
}

/// One pixel more than allowed is not decoded to find out.
#[test]
fn a_picture_is_a_picture() {
    let mut document = with_blocks(json!([
        { "id": "a", "kind": "image", "props": { "src": "picture:a", "alt": "" } },
        { "id": "b", "kind": "image", "props": { "src": "picture:b", "alt": "" } },
        { "id": "c", "kind": "image", "props": { "src": "picture:c", "alt": "" } },
        { "id": "d", "kind": "image", "props": { "src": "picture:d", "alt": "" } },
    ]));
    let all = ["a", "b", "c", "d"];
    document["pictures"] = all
        .iter()
        .map(|name| json!({ "name": name, "file": format!("{name}.png") }))
        .collect();
    // A PNG whose head says that it is 60000 pixels wide and high.
    let mut huge = png(1);
    huge[16..24].copy_from_slice(&[0, 0, 0xEA, 0x60, 0, 0, 0xEA, 0x60]);
    let good = png(2);
    let file = zipped(&[
        ("template.json", document.to_string().as_bytes()),
        ("pictures/a.png", b"<html><script>alert(1)</script>"),
        ("pictures/b.png", &huge),
        ("pictures/c.png", &good),
        ("pictures/d.png", b"%PDF-1.7"),
        ("run.sh", b"rm -rf"),
    ]);
    let (stored, notes) = taken(&file).unwrap();
    let hash = crate::media::content_hash(&good);
    assert_eq!(stored.matches("/media/").count(), 1);
    assert!(stored.contains(&format!("/media/{hash}.png")));
    let notes = notes.join("\n");
    for note in [
        "picture_missing\" a ",
        "picture_missing\" b ",
        "picture_missing\" d ",
    ] {
        assert!(notes.contains(note), "{notes}");
    }
    assert!(notes.contains("extra\" run.sh"), "{notes}");
}

/// A name of a part, a form or a style has to be in the file.
#[test]
fn what_points_nowhere_is_left_out() {
    let mut document = with_blocks(json!([
        { "id": "a", "kind": "part", "props": { "part": "part:gone" } },
        { "id": "b", "kind": "part", "props": { "part": "part:banner",
            "own": { "banner/t": { "text": "Mine", "onclick": "x" }, "banner/no": { "text": "?" } } } },
        { "id": "c", "kind": "form", "props": { "form": "form:gone" } },
        { "id": "d", "kind": "text", "props": { "text": "x", "look": "gone" } },
    ]));
    document["parts"] = json!([
        { "id": "banner", "title": "Banner", "tree": { "id": "s", "kind": "section", "children": [
            { "id": "t", "kind": "text", "text": "Theirs" },
            { "id": "p", "kind": "part", "props": { "part": "part:banner" } },
        ] } },
    ]);
    let (stored, notes) = taken(&file_of(&document)).unwrap();
    assert!(stored.contains("Mine") && !stored.contains("onclick") && !stored.contains("gone"));
    assert_eq!(stored.matches(r#""kind":"part""#).count(), 1, "{stored}");
    assert_eq!(notes.len(), 4, "{notes:?}");
}

/// Whatever is changed in a good file, it is taken or refused and nothing else.
#[test]
fn a_damaged_file_never_stops_the_server() {
    let mut document = with_blocks(json!([
        { "id": "a", "kind": "heading", "props": { "text": "Hi", "level": 1 } },
        { "id": "b", "kind": "image", "props": { "src": "picture:a", "alt": "A" } },
    ]));
    document["pictures"] = json!([{ "name": "a", "file": "a.png" }]);
    let text = document.to_string();
    let good = zipped(&[
        ("template.json", text.as_bytes()),
        ("pictures/a.png", &png(3)),
    ]);
    assert!(taken(&good).is_ok());
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % below as u64).unwrap()
    };
    for round in 0..3000 {
        let mut bytes = if round % 2 == 0 {
            good.clone()
        } else {
            text.clone().into_bytes()
        };
        for _ in 0..=next(4) {
            let at = next(bytes.len());
            bytes[at] = u8::try_from(next(256)).unwrap();
        }
        if round % 5 == 0 {
            let at = next(bytes.len());
            bytes.truncate(at);
        }
        let _ = match round % 2 {
            0 => taken(&bytes),
            _ => taken(&zipped(&[("template.json", &bytes)])),
        };
    }
}
