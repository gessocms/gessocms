//! Slug → URL path and output file helpers.

use crate::error::RenderError;
use std::path::{Component, Path, PathBuf};

pub(crate) fn is_home(slug: &str) -> bool {
    slug.is_empty() || slug == "/" || slug == "index"
}

pub(crate) fn normalize_slug(slug: &str) -> String {
    if is_home(slug) {
        String::new()
    } else {
        slug.trim_matches('/').to_string()
    }
}

/// Public URL path with a trailing slash, except the site root which is `/`.
pub(crate) fn url_path(slug: &str) -> String {
    if is_home(slug) {
        "/".into()
    } else {
        format!("/{}/", slug.trim_matches('/'))
    }
}

/// File path relative to the output folder (`index.html` or `about/index.html`).
pub(crate) fn rel_file(slug: &str) -> String {
    if is_home(slug) {
        "index.html".into()
    } else {
        format!("{}/index.html", slug.trim_matches('/'))
    }
}

pub(crate) fn validate_slug(slug: &str) -> Result<(), RenderError> {
    if is_home(slug) {
        return Ok(());
    }
    let s = slug.trim_matches('/');
    if s.is_empty() {
        return Ok(());
    }
    for segment in s.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(RenderError::InvalidSlug(slug.into()));
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(RenderError::InvalidSlug(slug.into()));
        }
    }
    Ok(())
}

pub(crate) fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, RenderError> {
    let mut dest = root.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(s) => dest.push(s),
            Component::CurDir => {}
            _ => return Err(RenderError::PathEscape(PathBuf::from(rel))),
        }
    }
    if !dest.starts_with(root) {
        return Err(RenderError::PathEscape(dest));
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_paths() {
        assert_eq!(url_path(""), "/");
        assert_eq!(rel_file("index"), "index.html");
        assert_eq!(rel_file("about"), "about/index.html");
    }

    #[test]
    fn rejects_dotdot() {
        assert!(validate_slug("../etc").is_err());
        assert!(validate_slug("ok/../../x").is_err());
    }
}
