//! Domain model and rules for GessoCMS.
//!
//! No I/O lives here: no HTTP, no SQL, no filesystem. Storage is in `gesso-db`,
//! transport is in `gesso-server`. See `docs/ARCHITECTURE.md`.

#![forbid(unsafe_code)]

pub mod addons;
pub mod blocks;
pub mod brush;
pub mod changes;
pub mod content;
pub mod css;
pub mod design;
pub mod find;
pub mod guard;
pub mod hours;
pub mod icons;
pub mod languages;
pub mod local;
pub mod merge;
pub mod mirror;
pub mod names;
pub mod paragraphs;
pub mod parts;
pub mod pick;
pub mod places;
pub mod reach;
pub mod repeat;
pub mod roles;
pub mod scopes;
pub mod sections;
pub mod suggest;
pub mod terms;
pub mod values;
pub mod zone;

/// Crate version, from Cargo.toml.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// The files with which a program or a library of this repository begins.
    fn roots(of: &Path) -> Vec<PathBuf> {
        let src = of.join("src");
        let programs = fs::read_dir(src.join("bin")).into_iter().flatten();
        ["lib.rs", "main.rs"]
            .map(|name| src.join(name))
            .into_iter()
            .chain(programs.map(|file| file.unwrap().path()))
            .filter(|file| file.is_file())
            .collect()
    }

    /// security.md promises it, and a new crate is made without the line.
    #[test]
    fn every_crate_forbids_unsafe_code() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let list = fs::read_to_string(repository.join("Cargo.toml")).unwrap();
        let members = list.split_once("members = [").unwrap().1;
        let members: Vec<&str> = members
            .split_once(']')
            .unwrap()
            .0
            .split('"')
            .skip(1)
            .step_by(2)
            .collect();
        assert_eq!(
            members.len(),
            fs::read_dir(repository.join("crates"))
                .unwrap()
                .filter(|one| one.as_ref().unwrap().path().join("Cargo.toml").is_file())
                .count(),
            "a folder of crates/ is not in Cargo.toml"
        );
        for member in members {
            let roots = roots(&repository.join(member));
            assert!(!roots.is_empty(), "{member} has no src/lib.rs or main.rs");
            for root in roots {
                let text = fs::read_to_string(&root).unwrap();
                // Tests may count what is allocated. What people run may not.
                let forbids = text.lines().any(|line| {
                    line == "#![forbid(unsafe_code)]"
                        || line == "#![cfg_attr(not(test), forbid(unsafe_code))]"
                });
                assert!(forbids, "{} lacks #![forbid(unsafe_code)]", root.display());
            }
        }
    }
}
