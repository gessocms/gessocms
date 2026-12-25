//! `gesso addon`: one file from the folder of an add-on, for its author.
//!
//! ```text
//! opening-hours/
//!   addon.json          what it is; blocks without their html
//!   blocks/week.html    the template of the block "week"
//!   blocks/week.css     its styles, if it has any
//!   blocks/week.png     its picture, if it has one
//!   program.wasm        for an add-on with a program
//! ```

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use gesso_render::addon::Addon;
use serde_json::{Map, Value};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, clap::Args)]
pub struct PackArgs {
    /// The folder with `addon.json`, or a finished file to check.
    pub from: PathBuf,
    /// Where to write the file. By default `<id>-<version>.gesso-addon.json`
    /// here. A finished file is only written with this.
    #[arg(long, short)]
    pub out: Option<PathBuf>,
}

pub(crate) fn run_cli(args: &PackArgs) -> Result<(), Box<dyn std::error::Error>> {
    let is_folder = args.from.is_dir();
    let file = match is_folder {
        true => pack(&args.from)?,
        false => std::fs::read(&args.from).map_err(|e| unread(&args.from, &e))?,
    };
    let addon = Addon::read(&file).map_err(|problem| problem.to_string())?;
    super::program_of(&addon)?;
    let mut out = io::stdout().lock();
    writeln!(out, "{} {} by {}", addon.name, addon.version, addon.author)?;
    for block in &addon.blocks {
        writeln!(out, "  block {}/{}: {}", addon.id, block.id, block.about)?;
    }
    for what in addon.program.iter().flat_map(|program| &program.uses) {
        writeln!(out, "  program asks for {}", what.as_str())?;
    }
    let name = format!("{}-{}.gesso-addon.json", addon.id, addon.version);
    let to = args.out.clone().or(is_folder.then(|| name.into()));
    if let Some(to) = to {
        std::fs::write(&to, &file).map_err(|e| format!("{}: {e}", to.display()))?;
        writeln!(out, "{} ({} bytes)", to.display(), file.len())?;
    }
    writeln!(out, "SHA-256 {}", gesso_db::addons::hash(&file))?;
    Ok(())
}

fn unread(path: &Path, error: &io::Error) -> String {
    format!("{} could not be read: {error}", path.display())
}

/// What is in the file at `path`, or `None` without one.
fn maybe(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(unread(path, &e)),
    }
}

fn text(path: &Path) -> Result<Option<String>, String> {
    let bytes = maybe(path)?.map(String::from_utf8).transpose();
    bytes.map_err(|_| format!("{} is not a text", path.display()))
}

/// The same folder always makes the same file, so its SHA-256 can be checked
/// by whoever has the folder.
pub(super) fn pack(folder: &Path) -> Result<Vec<u8>, String> {
    let at = folder.join("addon.json");
    let addon = text(&at)?.ok_or_else(|| format!("There is no {}", at.display()))?;
    let mut addon: Map<String, Value> =
        serde_json::from_str(&addon).map_err(|e| format!("{}: {e}", at.display()))?;
    let blocks = addon.get_mut("blocks").and_then(Value::as_array_mut);
    for block in blocks.into_iter().flatten() {
        let Some(block) = block.as_object_mut() else {
            continue;
        };
        let id = block.get("id").and_then(Value::as_str).unwrap_or_default();
        // It becomes a part of a path.
        if !gesso_core::addons::is_id(id) {
            return Err(format!("\"{id}\" cannot be the id of a block"));
        }
        let at = |ending: &str| folder.join("blocks").join(format!("{id}.{ending}"));
        let mut found = Map::new();
        for ending in ["html", "css"] {
            if let Some(text) = text(&at(ending))? {
                found.insert(ending.into(), text.trim_end().into());
            }
        }
        for (ending, mime) in [("png", "png"), ("webp", "webp"), ("jpg", "jpeg")] {
            if let Some(picture) = maybe(&at(ending))? {
                let data = format!("data:image/{mime};base64,{}", STANDARD.encode(picture));
                found.insert("picture".into(), data.into());
            }
        }
        block.extend(found);
    }
    if let Some(program) = addon.get_mut("program").and_then(Value::as_object_mut) {
        let at = folder.join("program.wasm");
        let wasm = maybe(&at)?;
        let wasm = wasm.ok_or_else(|| format!("Build the program first: no {}", at.display()))?;
        program.insert("wasm".into(), STANDARD.encode(wasm).into());
    }
    let mut file = serde_json::to_vec_pretty(&addon).map_err(|e| e.to_string())?;
    file.push(b'\n');
    Ok(file)
}
