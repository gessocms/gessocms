//! Stage editor assets into OUT_DIR so rust-embed never needs Node.
//!
//! If `editor/dist` exists it is copied; otherwise a tiny placeholder is
//! written. `cargo build` therefore works on a fresh checkout.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("editor");
    // The names of the files change with what is in them. Those of the last build
    // would stay, and every build would make the program larger.
    match fs::remove_dir_all(&dest) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => panic!("empty OUT_DIR/editor: {err}"),
        _ => {}
    }
    fs::create_dir_all(&dest).expect("create OUT_DIR/editor");

    let dist = manifest.join("..").join("..").join("editor").join("dist");

    println!("cargo:rerun-if-changed=build.rs");
    // Cargo takes a path that is not there for one that changed, and compiles this
    // crate again with every command. So only the folder is named, with all that is
    // in it, and CI makes an empty one where it builds without the editor.
    println!("cargo:rerun-if-changed={}", dist.display());
    // The canvas says a few words itself, so each language has a script of its own.
    let languages = languages(&dist).expect("read editor/dist");
    let mut styles = Vec::new();
    let mut scripts = Vec::new();
    for folder in std::iter::once(&dist).chain(&languages) {
        let csp = folder.join("canvas-csp.json");
        if let Some((style, script)) = read_canvas_hashes(&csp) {
            styles.push(style);
            scripts.push(script);
        }
    }
    styles.dedup();
    scripts.dedup();
    if !scripts.is_empty() {
        println!(
            "cargo:rustc-env=GESSO_CANVAS_STYLE_HASH={}",
            styles.join(" ")
        );
        println!(
            "cargo:rustc-env=GESSO_CANVAS_SCRIPT_HASH={}",
            scripts.join(" ")
        );
    }

    if dist.join("index.html").is_file() {
        copy_dir(&dist, &dest).expect("copy editor/dist");
    } else {
        println!("cargo:warning=editor/dist not found; embedding the placeholder page");
        write_placeholder(&dest).expect("write editor placeholder");
    }
    compress_tree(&dest).expect("precompress editor assets");
    keep_compressed(&dest).expect("keep the compressed files");
    pack_templates(&manifest).expect("pack the starter templates");
}

/// The starters are 400 KB of JSON that somebody needs once in a while, and a
/// fifth of that packed. `templates.rs` unpacks them, and `words/` beside them,
/// which has what they say in other languages.
fn pack_templates(manifest: &Path) -> io::Result<()> {
    let from = manifest.join("..").join("..").join("templates");
    println!("cargo:rerun-if-changed={}", from.display());
    let to = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("templates");
    match fs::remove_dir_all(&to) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    for (from, to) in [(from.join("words"), to.join("words")), (from, to)] {
        fs::create_dir_all(&to)?;
        for entry in fs::read_dir(from)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "json") {
                let name = path.file_name().expect("a file has a name");
                fs::write(br_path(&to.join(name)), brotli_bytes(&fs::read(&path)?)?)?;
            }
        }
    }
    Ok(())
}

/// The editor in other languages: folders with a page of their own.
fn languages(dist: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    if dist.is_dir() {
        for entry in fs::read_dir(dist)? {
            let path = entry?.path();
            if path.join("index.html").is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// One copy of each file keeps the program small: the smallest one, which every
/// browser takes over https. `editor_assets.rs` makes the others when asked.
fn keep_compressed(root: &Path) -> io::Result<()> {
    let mut plain = Vec::new();
    collect_compressible(root, &mut plain)?;
    plain.iter().try_for_each(fs::remove_file)
}

/// `{"style":"sha256-...","script":"sha256-..."}` written by the editor build.
fn read_canvas_hashes(path: &Path) -> Option<(String, String)> {
    let text = fs::read_to_string(path).ok()?;
    let style = json_string(&text, "style")?;
    let script = json_string(&text, "script")?;
    if !is_csp_hash(&style) || !is_csp_hash(&script) {
        return None;
    }
    Some((style, script))
}

fn json_string(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let rest = text.get(text.find(&needle)? + needle.len()..)?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn is_csp_hash(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("sha256-") else {
        return false;
    };
    (43..=44).contains(&rest.len())
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        let dest = to.join(&name);
        if ft.is_dir() {
            fs::create_dir_all(&dest)?;
            copy_dir(&entry.path(), &dest)?;
        } else {
            fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

fn compress_tree(root: &Path) -> io::Result<()> {
    let mut files = Vec::new();
    collect_compressible(root, &mut files)?;
    for path in files {
        let data = fs::read(&path)?;
        fs::write(br_path(&path), brotli_bytes(&data)?)?;
    }
    Ok(())
}

fn collect_compressible(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            collect_compressible(&path, out)?;
            continue;
        }
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".gz") || name.ends_with(".br") {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if matches!(
            ext,
            "html" | "js" | "mjs" | "css" | "svg" | "json" | "map" | "txt" | "xml"
        ) {
            out.push(path);
        }
    }
    Ok(())
}

fn br_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".br");
    PathBuf::from(s)
}

fn brotli_bytes(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = brotli::CompressorWriter::new(&mut out, 4096, 11, 22);
        encoder.write_all(data)?;
        encoder.flush()?;
    }
    Ok(out)
}

fn write_placeholder(dest: &Path) -> io::Result<()> {
    fs::write(
        dest.join("index.html"),
        concat!(
            "<!doctype html>\n",
            "<html lang=\"en\">\n",
            "<head>\n",
            "<meta charset=\"utf-8\">\n",
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n",
            "<title>gesso.</title>\n",
            "<link rel=\"stylesheet\" href=\"/editor/placeholder.css\">\n",
            "</head>\n",
            "<body><div><b>gesso</b><i></i><p>It runs. The editor isn't here yet.</p></div></body>\n",
            "</html>\n",
        ),
    )?;
    fs::write(
        dest.join("placeholder.css"),
        concat!(
            "body{font:16px/1.5 system-ui,sans-serif;color:#141513;background:#fff;",
            "display:grid;place-items:center;min-height:100vh;margin:0}",
            "b{font-size:48px;letter-spacing:-0.02em}",
            "i{display:inline-block;width:12px;height:12px;border-radius:50%;background:#ff4823;margin-left:4px}\n",
        ),
    )?;
    Ok(())
}
