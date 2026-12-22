//! Addresses: slugs from titles, and old addresses as page paths.

use gesso_core::content::address::{self, numbered, MAX_PATH_SEGMENTS};
use gesso_core::content::validate_path;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

pub use gesso_core::content::address::{slugify, MAX_PATH_LEN};

/// Names already given out in one collection.
#[derive(Debug, Default)]
pub struct Taken {
    names: BTreeSet<String>,
    /// Where to go on counting, so ten thousand equal titles stay cheap.
    next: BTreeMap<String, u32>,
}

impl Taken {
    /// Mark a name as used. False when it already was.
    pub fn reserve(&mut self, name: &str) -> bool {
        self.names.insert(name.to_owned())
    }

    /// `base`, or `base-2`, `base-3`, … when it is taken. The result is used
    /// from then on.
    pub fn unique(&mut self, base: &str) -> String {
        if self.reserve(base) {
            return base.to_owned();
        }
        let next = self.next.entry(base.to_owned()).or_insert(2);
        loop {
            let name = numbered(base, *next);
            *next += 1;
            if self.names.insert(name.clone()) {
                return name;
            }
        }
    }
}

/// Whether `path` can be a page address: one to six slugs joined by `/`.
pub fn is_path(path: &str) -> bool {
    validate_path(path, false).is_ok()
}

/// Why an old address cannot be served by the new site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressProblem {
    /// `/?p=12`: the page is named by a query, not a path.
    Query,
    /// More than six parts or 200 bytes.
    TooLong,
    /// Capital letters, dots, underscores or letters outside `a-z0-9-`.
    Characters,
}

/// The path of an old address in the form pages use (`a/b/c`, `""` for home).
pub fn old_path(address: &str) -> Result<String, AddressProblem> {
    let address = address.split('#').next().unwrap_or("");
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let path = percent_decode(path);
    let path = path.trim_matches('/');
    let path = match path.strip_suffix("index.html") {
        Some(dir) if dir.is_empty() || dir.ends_with('/') => dir.trim_end_matches('/'),
        _ => path,
    };
    if path.is_empty() {
        return if query.is_empty() {
            Ok(String::new())
        } else {
            Err(AddressProblem::Query)
        };
    }
    if path.len() > MAX_PATH_LEN || path.split('/').count() > MAX_PATH_SEGMENTS {
        return Err(AddressProblem::TooLong);
    }
    if !is_path(path) {
        return Err(AddressProblem::Characters);
    }
    Ok(path.to_owned())
}

/// Decode `%xx`. Text that would not be UTF-8 stays encoded.
pub fn percent_decode(s: &str) -> Cow<'_, str> {
    address::percent_decode(s).unwrap_or(Cow::Borrowed(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::{validate_slug, MAX_SLUG_LEN};

    #[test]
    fn taken_names_get_a_number() {
        let mut taken = Taken::default();
        for (base, name) in [
            ("a", "a"),
            ("a-2", "a-2"),
            ("a", "a-3"),
            ("a", "a-4"),
            ("x/a", "x/a"),
            ("x/a", "x/a-2"),
        ] {
            assert_eq!(taken.unique(base), name);
        }
        let long = "b".repeat(MAX_SLUG_LEN);
        taken.unique(&long);
        let second = taken.unique(&long);
        assert!(second.ends_with("-2") && validate_slug(&second, false).is_ok());
        for _ in 0..50_000 {
            taken.unique("same");
        }
        assert!(!taken.reserve("same-50000"));
    }

    #[test]
    fn old_addresses_become_paths_or_say_why_not() {
        for (old, path) in [
            ("/", ""),
            ("", ""),
            ("/2024/01/hello-world/", "2024/01/hello-world"),
            ("/about/index.html", "about"),
            ("/index.html", ""),
            ("/a/b?utm=1#x", "a/b"),
            ("/%61bout/", "about"),
        ] {
            assert_eq!(old_path(old).as_deref(), Ok(path), "{old}");
        }
        for (old, why) in [
            ("/?p=12", AddressProblem::Query),
            ("/a/b/c/d/e/f/g", AddressProblem::TooLong),
            ("/about.html", AddressProblem::Characters),
            ("/About", AddressProblem::Characters),
            ("/my_post/", AddressProblem::Characters),
            ("/%d0%bf%d1%80/", AddressProblem::Characters),
            ("/a//b/", AddressProblem::Characters),
            ("/a/../b/", AddressProblem::Characters),
        ] {
            assert_eq!(old_path(old), Err(why), "{old}");
        }
    }

    #[test]
    fn percent_decoding_keeps_what_it_cannot_read() {
        assert_eq!(percent_decode("a%20b%zz%"), "a b%zz%");
        assert_eq!(percent_decode("%ff%fe"), "%ff%fe");
        assert_eq!(percent_decode("%é1"), "%é1");
    }
}
