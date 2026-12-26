//! Damaged and hostile files, made from the fixtures by a seeded generator.
//! Whatever comes out has to keep every promise a good file keeps, and memory
//! has to stay in proportion to the input.
//!
//! `GESSO_FUZZ=20000 cargo test -p gesso-server --release fuzz` looks longer.

use super::*;
use crate::media::memtest::thread_peak_of;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        match n {
            0 => 0,
            n => usize::try_from(self.next() % n as u64).unwrap_or(0),
        }
    }
}

fn rounds() -> u64 {
    let more = std::env::var("GESSO_FUZZ")
        .ok()
        .and_then(|n| n.parse().ok());
    more.unwrap_or(120)
}

const WORDS: &[&str] = &[
    "<",
    ">",
    "&",
    "\"",
    "'",
    "]]>",
    "<![CDATA[",
    "<!--",
    "-->",
    "&#0;",
    "&#xD800;",
    "&lt;",
    "<item>",
    "</item>",
    "<wp:postmeta>",
    "</channel>",
    "<!DOCTYPE x [<!ENTITY a \"b\">]>",
    "&a;",
    "[gallery ids=\"",
    "[/caption]",
    "[a b='",
    "<table><tr><td>",
    "</p>",
    "<li>",
    "<a href=\"",
    "<img src=\"data:image/png;base64,",
    "{",
    "}",
    "[",
    "]",
    "[[",
    "]]",
    "\\",
    "\\u0000",
    "\\ud800",
    ":",
    ",",
    ";",
    "null",
    "1e999",
    "-0",
    "\n",
    "\r\n",
    "\t",
    "---\n",
    "+++\n",
    "...",
    "{{< ",
    " >}}",
    "{% ",
    " %}",
    "```",
    "&&&&",
    "a:99999999:{",
    "s:5:\"",
    "O:8:\"x\"",
    "\u{feff}",
    "\u{0}",
    "\u{202e}",
    "\u{e9}",
    "\u{1f600}",
    "/../../",
    "//",
    "?p=1",
    "%00",
    "%2e%2e",
    "2024-13-45",
    "9999-12-31T23:59:59Z",
    "0000-00-00 00:00:00",
    "https://",
    "javascript:alert(1)",
    "../",
    "__GHOST_URL__",
];

/// Change a few places of `bytes`.
fn damaged(bytes: &[u8], r: &mut Random) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for _ in 0..1 + r.below(6) {
        let at = r.below(out.len() + 1);
        let longest = 1 << r.below(12);
        let len = r.below(longest).min(out.len() - at);
        match r.below(8) {
            0 => out.truncate(at),
            1 => {
                out.drain(at..at + len);
            }
            2 => {
                let copy = out[at..at + len].to_vec();
                let to = r.below(out.len() + 1);
                out.splice(to..to, copy);
            }
            3 => {
                let byte = r.next().to_le_bytes()[0];
                if let Some(b) = out.get_mut(at) {
                    *b = byte;
                }
            }
            4 => {
                let word = WORDS[r.below(WORDS.len())].repeat(1 + r.below(400));
                out.splice(at..at, word.bytes());
            }
            _ => {
                let word = WORDS[r.below(WORDS.len())];
                out.splice(at..at + len.min(word.len()), word.bytes());
            }
        }
    }
    out
}

/// Parse, check and plan. Refusing is fine, breaking is not.
fn survives(name: &str, bytes: &[u8], seed: u64) -> bool {
    survives_as(name, bytes, bytes.len(), seed)
}

/// `size` is how much `bytes` hold when they are unpacked.
fn survives_as(name: &str, bytes: &[u8], size: usize, seed: u64) -> bool {
    let start = std::time::Instant::now();
    let (result, peak) = thread_peak_of(|| read(name, bytes));
    // An item costs a kilobyte even when its row has two letters.
    let items = result.as_ref().map_or(0, |b| {
        b.pages.len() + b.collections.iter().map(|c| c.items.len()).sum::<usize>()
    });
    let allowed = 8 * 1024 * 1024 + 60 * size + 1024 * items;
    assert!(
        peak < allowed,
        "{name}, seed {seed}: {peak} bytes for {size}"
    );
    let Ok(bundle) = result else {
        return false;
    };
    check(&bundle).unwrap_or_else(|e| panic!("{name}, seed {seed}: {e}"));
    for site in [SiteSnapshot::default(), super::plan::site()] {
        super::plan::check_plan(&super::super::plan(&bundle, &site), &site);
    }
    let took = start.elapsed().as_secs();
    assert!(took < 10, "{name}, seed {seed}: {took} s");
    true
}

fn fuzz(name: &str, bytes: &[u8]) {
    let good = read_of_all(name, bytes);
    // Were everything refused, the test would look at nothing.
    assert!(good * 20 > rounds(), "{name}: only {good} files were read");
}

fn read_of_all(name: &str, bytes: &[u8]) -> u64 {
    let mut good = 0;
    for seed in 1..=rounds() {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        good += u64::from(survives(name, &damaged(bytes, &mut r), seed));
    }
    good
}

#[test]
fn damaged_wordpress_exports() {
    fuzz("wordpress.xml", &fixture("wordpress.xml"));
}

#[test]
fn damaged_pages_of_page_builders() {
    for name in [
        "gutenberg",
        "elementor",
        "divi",
        "wpbakery",
        "bricks",
        "acf",
    ] {
        let bytes = fixture(&format!("builders/{name}.xml"));
        assert!(read_of_all(&format!("{name}.xml"), &bytes) > 0);
    }
}

/// What a builder keeps is a text in a text. Damage it after it was read from
/// the file, so that what gets as far as the builder is really broken.
#[test]
fn damaged_settings_of_page_builders() {
    for (name, open, close) in [
        ("elementor", "<![CDATA[[{\"id\"", "]]>"),
        ("bricks", "<![CDATA[a:", "]]>"),
        ("wpbakery", "<![CDATA[[vc_row", "]]>"),
        ("divi", "<![CDATA[[et_pb_section", "]]>"),
        ("gutenberg", "<![CDATA[<!-- wp:", "]]>"),
    ] {
        let whole = String::from_utf8(fixture(&format!("builders/{name}.xml"))).unwrap();
        let at = whole.find(open).unwrap_or_else(|| panic!("{name}")) + "<![CDATA[".len();
        let end = at + whole[at..].find(close).unwrap();
        for seed in 1..=rounds() {
            let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let broken = damaged(&whole.as_bytes()[at..end], &mut r);
            let broken = String::from_utf8_lossy(&broken).replace("]]>", "");
            let broken: String = broken.chars().filter(|c| !c.is_control()).collect();
            let file = format!("{}{broken}{}", &whole[..at], &whole[end..]);
            assert!(survives(name, file.as_bytes(), seed), "{name}, seed {seed}");
        }
    }
}

/// A site as it is read at its address: one JSON value in each line.
const PUBLIC: &str = r##"{"gesso_site":1,"part":"site","name":"Harbour","description":"Boats","home":"https://harbour.example","language":"en","css":":root{--wp--preset--color--primary:#0a5c36;--wp--preset--font-size--big:3rem;}"}
{"part":"taxonomies","list":[{"rest_base":"categories","slug":"category"}]}
{"part":"terms","taxonomy":"category","list":[{"id":3,"slug":"news","name":"News","parent":0}]}
{"part":"users","list":[{"id":1,"slug":"mara","name":"Mara"}]}
{"part":"media","list":[{"id":9,"source_url":"https://harbour.example/wp-content/uploads/a.jpg","alt_text":"A boat","title":{"rendered":"a"}}]}
{"part":"posts","list":[{"id":7,"slug":"boats","link":"https://harbour.example/boats/","status":"publish","type":"page","title":{"rendered":"Boats"},"content":{"rendered":"<div class=\"wp-block-columns\"><div class=\"wp-block-column\"><h2 class=\"wp-block-heading has-primary-color\">Rowing</h2><p>From $10.</p></div></div><form class=\"wpcf7-form\"><label>Name <input type=\"text\"></label><input type=\"submit\" value=\"Send\"></form>"},"excerpt":{"rendered":""},"date_gmt":"2024-05-01T10:00:00","parent":0,"featured_media":9,"author":1},{"id":8,"slug":"spring","link":"https://harbour.example/spring/","status":"publish","type":"post","title":{"rendered":"Spring"},"content":{"rendered":"<p>Soon.</p>"},"categories":[3],"date_gmt":"2024-05-02T10:00:00","author":1}]}
"##;

#[test]
fn damaged_answers_of_a_public_site() {
    let good = read("site.json", PUBLIC.as_bytes()).unwrap();
    assert_eq!(good.pages[0].title, "Boats");
    assert!(good.pages[0].layout.is_some(), "{:?}", good.pages[0]);
    let is_cut = |b: &ImportBundle| b.notes.iter().any(|n| n.name == "large site");
    let cut = format!("{PUBLIC}{{\"part\":\"cut\"}}\n");
    assert!(!is_cut(&good) && is_cut(&read("site.json", cut.as_bytes()).unwrap()));
    for seed in 1..=rounds() {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let lines: Vec<String> = PUBLIC
            .lines()
            .map(|line| {
                let mut value: serde_json::Value = serde_json::from_str(line).unwrap();
                // The first line says what the file is.
                if value.get("gesso_site").is_none() {
                    break_value(&mut value, &mut r);
                }
                value.to_string()
            })
            .collect();
        let first = PUBLIC.lines().next().unwrap();
        let file = format!("{first}\n{}", lines[1..].join("\n"));
        survives("site.json", file.as_bytes(), seed);
        survives("site.json", &damaged(PUBLIC.as_bytes(), &mut r), seed);
    }
}

#[test]
fn damaged_files_beside_an_export() {
    let export = fixture("builders/gutenberg.xml");
    let theme = br##"{"version":2,"settings":{"color":{"palette":[{"slug":"rye","color":"#e8d9c3","name":"Rye"}]},"typography":{"fontSizes":[{"slug":"big","size":"3rem","name":"Big"}]}},"styles":{"color":{"background":"#fff","text":"var(--wp--preset--color--rye)"}}}"##;
    let gravity = br#"{"0":{"title":"Order","fields":[{"type":"text","label":"Name","isRequired":true},{"type":"select","label":"Which","choices":[{"text":"Rye","value":"r"}]}]},"version":"2.8"}"#;
    let leads = b"source,target,regex,code\n/old,/new/,0,301\n^/a(.*)$,/b$1,1,301\n";
    for seed in 1..=rounds() {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut files = [theme.to_vec(), gravity.to_vec(), leads.to_vec()];
        for file in &mut files[..2] {
            if let Ok(mut value) = serde_json::from_slice(file) {
                break_value(&mut value, &mut r);
                *file = value.to_string().into_bytes();
            }
        }
        files[2] = damaged(&files[2], &mut r);
        let size = export.len() + files.iter().map(Vec::len).sum::<usize>();
        let [theme, gravity, leads] = &files;
        let bytes = zip(&[
            ("site.xml", &export),
            ("theme.json", theme),
            ("forms.json", gravity),
            ("redirects.csv", leads),
        ]);
        // Whatever is wrong beside it, the export itself is read.
        assert!(survives_as("site.zip", &bytes, size, seed), "seed {seed}");
    }
}

#[test]
fn damaged_networks() {
    let names = ["main", "austin", "denver", "seattle"];
    let sites = names.map(|name| fixture(&format!("network/{name}.xml")));
    // What is worked out once for the whole server does not count.
    let named = names.map(|name| format!("{name}.xml"));
    let good = named.iter().map(String::as_str);
    let good: Vec<(&str, &[u8])> = good.zip(sites.iter().map(|s| &s[..])).collect();
    read("network.zip", &zip(&good)).unwrap();
    for seed in 1..=rounds() / 2 {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut files: Vec<(&str, Vec<u8>)> = names.into_iter().zip(sites.clone()).collect();
        let hit = r.below(files.len());
        files[hit].1 = damaged(&files[hit].1, &mut r);
        let files: Vec<(String, Vec<u8>)> = files
            .into_iter()
            .map(|(name, bytes)| (format!("{name}.xml"), bytes))
            .collect();
        let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), &b[..])).collect();
        let size = files.iter().map(|(_, bytes)| bytes.len()).sum();
        survives_as("network.zip", &zip(&files), size, seed);
    }
}

#[test]
fn damaged_ghost_exports() {
    // One character too many ends a JSON file, so damage the texts in it.
    let good: serde_json::Value = serde_json::from_slice(&fixture("ghost.json")).unwrap();
    let mut read = 0;
    for seed in 1..=rounds() {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut value = good.clone();
        for _ in 0..1 + r.below(8) {
            break_value(&mut value, &mut r);
        }
        read += u64::from(survives("ghost.json", value.to_string().as_bytes(), seed));
    }
    assert!(read * 4 > rounds(), "only {read} files were read");
    let bytes = fixture("ghost.json");
    for seed in 1..=rounds() {
        let mut r = Random(seed);
        survives("ghost.json", &damaged(&bytes, &mut r), seed);
    }
}

/// Go down a random way and change what is there.
fn break_value(value: &mut serde_json::Value, r: &mut Random) {
    use serde_json::Value as V;
    let len = match value {
        V::Array(list) => list.len(),
        V::Object(map) => map.len(),
        _ => 0,
    };
    if len == 0 || r.below(12) == 0 {
        *value = match (r.below(6), &value) {
            (0, _) => V::Null,
            (1, _) => V::Bool(true),
            (2, _) => serde_json::json!(-1.5e300),
            (3, _) => serde_json::json!([[], {}]),
            (_, V::String(s)) => String::from_utf8_lossy(&damaged(s.as_bytes(), r))
                .into_owned()
                .into(),
            _ => V::String(WORDS[r.below(WORDS.len())].into()),
        };
        return;
    }
    let at = r.below(len);
    let next = match value {
        V::Array(list) => list.get_mut(at),
        V::Object(map) => map.values_mut().nth(at),
        _ => None,
    };
    if let Some(next) = next {
        break_value(next, r);
    }
}

#[test]
fn damaged_tables() {
    fuzz("products.csv", &fixture("products.csv"));
    let posts = "webflow/Harbour Oak - Blog Posts - 65f0c1a2b3d4e5f6a7b8c9d0.csv";
    fuzz(posts, &fixture(posts));
    let good: serde_json::Value = serde_json::from_slice(&fixture("content.json")).unwrap();
    for seed in 1..=rounds() {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut value = good.clone();
        for _ in 0..1 + r.below(8) {
            break_value(&mut value, &mut r);
        }
        survives("content.json", value.to_string().as_bytes(), seed);
        survives(
            "content.json",
            &damaged(&fixture("content.json"), &mut r),
            seed,
        );
    }
}

#[test]
fn damaged_feeds() {
    fuzz("feed.xml", &fixture("feed.rss"));
    fuzz("atom.xml", &fixture("feed.atom"));
}

#[test]
fn damaged_folders() {
    for name in ["hugo", "jekyll", "astro"] {
        let good = folder(name);
        let files = {
            let mut index = Index::open(Cursor::new(&good), Limits::default().archive()).unwrap();
            let names: Vec<String> = index.entries().iter().map(|e| e.path.clone()).collect();
            let mut files = Vec::new();
            for (i, name) in names.into_iter().enumerate() {
                files.push((name, index.read(i, 1 << 20).unwrap()));
            }
            files
        };
        let mut read = 0;
        for seed in 1..=rounds() {
            let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            // Texts inside a sound archive, and the archive itself.
            let mut files = files.clone();
            for _ in 0..1 + r.below(4) {
                let at = r.below(files.len());
                files[at].1 = damaged(&files[at].1, &mut r);
            }
            let list: Vec<(&str, &[u8])> =
                files.iter().map(|(n, b)| (n.as_str(), &b[..])).collect();
            read += u64::from(survives("site.zip", &zip(&list), seed));
            survives("site.zip", &damaged(&good, &mut r), seed);
        }
        assert!(read * 2 > rounds(), "{name}: only {read} folders were read");
    }
}

#[test]
fn noise_is_refused() {
    let names = [
        "a.xml", "a.json", "a.csv", "a.md", "a.zip", "a.rss", "a.txt", "a",
    ];
    let starts: &[&[u8]] = &[
        b"",
        b"<rss>",
        b"<?xml version=\"1.0\"?><rss xmlns:wp=\"http://wordpress.org/export/1.2/\"><channel>",
        b"<feed xmlns=\"http://www.w3.org/2005/Atom\">",
        b"{\"db\":[{\"meta\":{\"exported_on\":1},\"data\":{\"posts\":[",
        b"[",
        b"a,b\n",
        b"---\n",
        b"PK\x03\x04",
        b"\xff\xfe",
        b"\xfe\xff",
    ];
    for seed in 1..=rounds() * 4 {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut bytes = starts[r.below(starts.len())].to_vec();
        for _ in 0..r.below(300) {
            match r.below(3) {
                0 => bytes.extend(r.next().to_le_bytes()),
                _ => bytes.extend(WORDS[r.below(WORDS.len())].bytes()),
            }
        }
        survives(names[r.below(names.len())], &bytes, seed);
    }
}

/// One thing repeated without end is what makes parsers slow or hungry.
#[test]
fn endless_repetition_is_cut_short() {
    let wxr = |body: &str| {
        format!(
            "<rss xmlns:wp=\"http://wordpress.org/export/1.2/\"><channel><wp:wxr_version>1.2</wp:wxr_version>{body}</channel></rss>"
        )
    };
    let n = 200_000;
    let files = [
        ("a.xml", wxr(&"<a>".repeat(n))),
        ("a.xml", wxr(&"<item>".repeat(n))),
        ("a.xml", wxr(&"<item></item>".repeat(20_000))),
        ("a.xml", wxr(&format!("<item><wp:postmeta><wp:meta_key>a</wp:meta_key><wp:meta_value>{}</wp:meta_value></wp:postmeta></item>", "a:1:{i:0;".repeat(n)))),
        ("a.xml", format!("<rss xmlns:wp=\"http://wordpress.org/export/1.2/\" {}>", "a=\"b\" ".repeat(n))),
        ("a.json", "[".repeat(n)),
        ("a.json", "{\"a\":".repeat(n)),
        ("a.json", format!("[{}]", "{},".repeat(n).trim_end_matches(','))),
        ("a.json", format!("[{{{}}}]", (0..20_000).map(|i| format!("\"k{i}\":1")).collect::<Vec<_>>().join(","))),
        ("a.csv", ",".repeat(n)),
        ("a.csv", format!("a,b\n{}", "\"".repeat(n + 1))),
        ("a.csv", "a\n".repeat(n)),
        ("a.csv", format!("a,b\n{}", "x,\n".repeat(40_000))),
        ("a.md", "> ".repeat(n)),
        ("a.md", format!("---\n{}\n---\n", "a: [".repeat(20_000))),
        ("a.md", "<div>".repeat(n)),
        ("a.md", "#".repeat(n)),
        ("a.xml", format!("<rss><channel><item><description>{}</description></item></channel></rss>", "&lt;b&gt;".repeat(n))),
    ];
    for (i, (name, text)) in files.iter().enumerate() {
        survives(name, text.as_bytes(), i as u64);
    }
}
