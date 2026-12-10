//! Stage editor assets into OUT_DIR so rust-embed never needs Node.
//!
//! If `editor/dist` exists it is copied; otherwise a tiny placeholder is
//! written. `cargo build` therefore works on a fresh checkout.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("editor");
    fs::create_dir_all(&dest).expect("create OUT_DIR/editor");

    let dist = manifest.join("..").join("..").join("editor").join("dist");
    let placeholder = manifest.join("src").join("placeholder.html");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", dist.display());
    println!("cargo:rerun-if-changed={}", placeholder.display());

    if dist.join("index.html").is_file() {
        copy_dir(&dist, &dest).expect("copy editor/dist");
        rewrite_root_paths(&dest).expect("rewrite editor asset paths");
    } else {
        write_placeholder(&dest).expect("write editor placeholder");
    }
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

/// Vite's default `base` is `/`. Serve the embed under `/editor`.
fn rewrite_root_paths(root: &Path) -> io::Result<()> {
    rewrite_walk(root)
}

fn rewrite_walk(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            rewrite_walk(&path)?;
            continue;
        }
        if ft.is_symlink() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !matches!(ext, "html" | "js" | "css" | "svg" | "json" | "map") {
            continue;
        }
        let Ok(src) = fs::read_to_string(&path) else {
            continue;
        };
        let next = src
            .replace("\"/assets/", "\"/editor/assets/")
            .replace("'/assets/", "'/editor/assets/")
            .replace("\"/icon.svg", "\"/editor/icon.svg")
            .replace("'/icon.svg", "'/editor/icon.svg");
        if next != src {
            fs::write(path, next)?;
        }
    }
    Ok(())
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
            "body{font:16px/1.5 system-ui,sans-serif;color:#0A0A0B;background:#fff;",
            "display:grid;place-items:center;min-height:100vh;margin:0}",
            "b{font-size:48px;letter-spacing:-0.02em}",
            "i{display:inline-block;width:12px;height:12px;background:#7C6CFF;margin-left:4px}\n",
        ),
    )?;
    Ok(())
}
