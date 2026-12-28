//! Links and pictures of the content being read: addresses are made absolute,
//! files are found in the archive, and every picture is recorded once.

use super::bundle::{MediaItem, MediaRef, MediaSource};
use super::notes::{NoteKind, Notes, Origin};
use super::slug::percent_decode;
use super::Limits;
use base64::Engine as _;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

const MAX_URL: usize = 2048;
/// Stands for the old site while its address is unknown.
const UNKNOWN: &str = "https://unknown.invalid";
const MAX_INLINE: usize = 5 * 1024 * 1024;
const MAX_INLINE_TOTAL: usize = 50 * 1024 * 1024;

pub struct Assets {
    pub notes: Notes,
    /// The item being read.
    pub origin: Origin,
    site: Option<Url>,
    /// Address of the item being read, for relative links.
    base: Option<Url>,
    media: BTreeMap<String, MediaItem>,
    max_media: usize,
    inline_bytes: usize,
    files: Files,
    packed: Packed,
    /// What the old site also answered at `/?p=12`: the address of a page, or
    /// the file of an entry of the media library.
    numbers: BTreeMap<u64, String>,
}

/// Names in an uploaded archive.
#[derive(Default)]
pub struct Files {
    /// Lowercase path → path as stored.
    pub paths: BTreeMap<String, String>,
    /// Folders whose content the old site served at `/`.
    pub roots: Vec<String>,
    /// Text files that became content → their old address.
    pub pages: BTreeMap<String, String>,
    /// Folder of the file being read.
    pub dir: String,
}

/// Files that lie in the archive beside an export, which names them by where they
/// were at the old site. People pack the uploads folder, what is in it, or only
/// the pictures.
#[derive(Default)]
pub struct Packed {
    /// Name in lower case → paths as stored.
    by_name: BTreeMap<String, Vec<String>>,
    /// Folder of the export.
    folder: String,
    /// Names that more than one upload of the old site has.
    shared: BTreeSet<String>,
}

impl Packed {
    pub fn new<'a>(paths: impl Iterator<Item = &'a String>, folder: &str) -> Self {
        let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for path in paths {
            let name = plain(path.rsplit('/').next().unwrap_or(path));
            by_name.entry(name).or_default().push(path.clone());
        }
        Self {
            by_name,
            folder: folder.to_owned(),
            shared: BTreeSet::new(),
        }
    }

    /// Tell the names of all uploads, before any of them is looked for.
    pub fn uploads<'a>(&mut self, addresses: impl Iterator<Item = &'a str>) {
        if self.by_name.is_empty() {
            return;
        }
        let mut seen = BTreeSet::new();
        for address in addresses {
            let name = plain(&percent_decode(address.rsplit('/').next().unwrap_or("")));
            if self.by_name.contains_key(&name) && !seen.insert(name.clone()) {
                self.shared.insert(name);
            }
        }
    }

    /// The file that was at `path` of the old site. `is_ours` is false for
    /// another host, where only the whole path of an upload is proof enough.
    fn find(&self, path: &str, is_ours: bool) -> Option<&String> {
        let path = plain(&percent_decode(path));
        let old: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let found = self.by_name.get(*old.last()?)?;
        let root = |p: &&str| matches!(*p, "uploads" | "images" | "media" | "files");
        let below = old[..old.len() - 1].iter().rposition(root);
        let own = below.map_or(old.len(), |at| old.len() - 1 - at);
        let near = |path: &str| {
            let rest = path.strip_prefix(&*self.folder);
            self.folder.is_empty() || rest.is_some_and(|rest| rest.starts_with('/'))
        };
        let fits = found.iter().filter_map(|file| {
            let lower = plain(file);
            let mut here = lower.rsplit('/');
            let common = old
                .iter()
                .rev()
                .zip(here.by_ref())
                .take_while(|(a, b)| **a == *b)
                .count();
            let folder = lower.rsplit('/').nth(1).unwrap_or_default();
            let is_dated = !folder.is_empty() && folder.bytes().all(|b| b.is_ascii_digit());
            let is_whole = common >= own && (own > 1 && (is_ours || own > 2));
            // All pictures in one folder: the name alone has to be enough.
            let is_only = is_ours
                && found.len() == 1
                && !self.shared.contains(*old.last()?)
                && (!is_dated || own == 1);
            (is_whole || is_only).then_some((common, near(file), file))
        });
        fits.max_by_key(|(common, near, _)| (*common, *near))
            .map(|(_, _, file)| file)
    }
}

/// One spelling: some computers write `é` in file names as two letters.
fn plain(name: &str) -> String {
    gesso_core::terms::composed(name).to_lowercase()
}

impl Assets {
    pub fn new(site: Option<Url>, limits: &Limits) -> Self {
        Self {
            notes: Notes::default(),
            origin: Origin {
                collection: String::new(),
                id: String::new(),
                title: String::new(),
            },
            site,
            base: None,
            media: BTreeMap::new(),
            max_media: limits.max_media,
            inline_bytes: 0,
            files: Files::default(),
            packed: Packed::default(),
            numbers: BTreeMap::new(),
        }
    }

    pub fn packed(&mut self) -> &mut Packed {
        &mut self.packed
    }

    pub fn numbers(&mut self) -> &mut BTreeMap<u64, String> {
        &mut self.numbers
    }

    /// What `/?p=12`, `/?page_id=12` or `/?attachment_id=12` stands for.
    fn numbered(&self, url: &Url) -> Option<&String> {
        if self.numbers.is_empty() || !self.is_internal(url) {
            return None;
        }
        let root = |url: &Url| {
            let path = url.path().trim_end_matches("index.php");
            path.trim_matches('/').to_lowercase()
        };
        if root(url) != self.site.as_ref().map(root).unwrap_or_default() {
            return None;
        }
        let is_number = |key: &str| matches!(key, "p" | "page_id" | "attachment_id");
        let mut pairs = url.query_pairs();
        let (_, number) = pairs.find(|(key, _)| is_number(key))?;
        self.numbers.get(&number.parse().ok()?)
    }

    pub fn files(&mut self) -> &mut Files {
        &mut self.files
    }

    pub fn site(&self) -> Option<&Url> {
        self.site.as_ref()
    }

    pub fn set_site(&mut self, site: Option<Url>) {
        self.site = site;
    }

    /// Start reading an item. Notes and relative links belong to it from here.
    pub fn begin(&mut self, origin: Origin, address: Option<&str>) {
        self.origin = origin;
        self.base = match (address, &self.site) {
            (Some(address), Some(site)) => site.join(address).ok(),
            (Some(address), None) => Url::parse(UNKNOWN).and_then(|u| u.join(address)).ok(),
            (None, site) => site.clone(),
        };
    }

    pub fn note(&mut self, kind: NoteKind, name: &str, detail: &str) {
        self.notes.add(kind, name, detail, Some(&self.origin));
    }

    pub fn finish(self) -> (Vec<MediaItem>, Notes) {
        (self.media.into_values().collect(), self.notes)
    }

    /// Whether `url` is an address of the old site.
    pub fn is_internal(&self, url: &Url) -> bool {
        let bare = |u: &Url| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_ascii_lowercase())
        };
        match &self.site {
            Some(site) => bare(site) == bare(url) && site.port() == url.port(),
            None => is_unknown(url),
        }
    }

    /// The address to store for a link, or `None` when the link must go.
    /// Links inside the old site become root-relative.
    pub fn link(&mut self, href: &str) -> Option<String> {
        let href = href.trim();
        if href.is_empty() || href == "#" || href.len() > MAX_URL {
            return None;
        }
        if href.starts_with('#') {
            return clean_url(href);
        }
        let scheme = scheme(href);
        match scheme.as_deref() {
            Some("mailto" | "tel") => return clean_url(href),
            Some("http" | "https") | None => {}
            Some(other) => {
                self.note(
                    NoteKind::Reference,
                    &format!("{other}: link"),
                    "Links of this kind are not allowed. The text stays.",
                );
                return None;
            }
        }
        if scheme.is_none() {
            if let Some(address) = self.page_file(href) {
                return clean_url(&address);
            }
        }
        let url = self.absolute(href);
        let known = url.as_ref().and_then(|url| self.numbered(url)).cloned();
        if let (Some(known), Some(url)) = (known, &url) {
            if !known.starts_with('/') {
                return self.media(&known, "", "");
            }
            let anchor = url.fragment().map(|at| format!("#{at}"));
            return clean_url(&(known + &anchor.unwrap_or_default()));
        }
        let path = href.split(['?', '#']).next().unwrap_or("");
        let internal = scheme.is_none() || url.as_ref().is_some_and(|u| self.is_internal(u));
        if internal && is_document(path) {
            // A download, not a page: it moves with the pictures.
            return self.media(href, "", "");
        }
        match url {
            Some(url) if self.is_internal(&url) => clean_url(&root_relative(&url)),
            Some(url) => clean_url(url.as_str()),
            None if href.starts_with('/') && !href.starts_with("//") => {
                let url = Url::parse(UNKNOWN).ok()?.join(href).ok()?;
                clean_url(&root_relative(&url))
            }
            None => {
                self.note(
                    NoteKind::Reference,
                    href,
                    "The link has no full address and was removed. The text stays.",
                );
                None
            }
        }
    }

    /// The key of the picture or file at `src`, recorded for the import.
    pub fn media(&mut self, src: &str, alt: &str, caption: &str) -> Option<String> {
        let key = self.key(src)?;
        let item = self.media.get_mut(&key)?;
        item.uses += 1;
        if item.alt.is_empty() {
            alt.clone_into(&mut item.alt);
        }
        if item.caption.is_empty() {
            caption.clone_into(&mut item.caption);
        }
        Some(key)
    }

    pub fn media_ref(&mut self, src: &str, alt: &str) -> Option<MediaRef> {
        let key = self.media(src, alt, "")?;
        let alt = if alt.is_empty() {
            self.media.get(&key)?.alt.clone()
        } else {
            alt.to_owned()
        };
        Some(MediaRef { key, alt })
    }

    /// Record a file of the old media library that nothing shows so far.
    pub fn library(&mut self, src: &str, title: &str, alt: &str, caption: &str) -> Option<String> {
        let key = self.key(src)?;
        let item = self.media.get_mut(&key)?;
        title.clone_into(&mut item.title);
        alt.clone_into(&mut item.alt);
        caption.clone_into(&mut item.caption);
        Some(key)
    }

    /// Give a file its description, unless it has one.
    pub fn describe(&mut self, key: &str, alt: &str) {
        if let Some(item) = self.media.get_mut(key).filter(|m| m.alt.is_empty()) {
            alt.clone_into(&mut item.alt);
        }
    }

    pub fn get(&self, key: &str) -> Option<&MediaItem> {
        self.media.get(key)
    }

    fn key(&mut self, src: &str) -> Option<String> {
        let src = src.trim();
        if src.is_empty() {
            return None;
        }
        if src
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
        {
            return self.inline(src);
        }
        if src.len() > MAX_URL {
            self.note(NoteKind::Media, "address", "The address is too long.");
            return None;
        }
        if self.media.contains_key(src) {
            return Some(src.to_owned());
        }
        if let Some(path) = self.file(src) {
            let key = format!("archive:{path}");
            return self.insert(key, MediaSource::Archive(path));
        }
        let url = self.absolute(src);
        if let Some(url) = url.as_ref().filter(|u| is_unknown(u)) {
            if let Some(path) = self.packed.find(url.path(), true) {
                let path = path.clone();
                return self.insert(format!("archive:{path}"), MediaSource::Archive(path));
            }
        }
        let Some(url) = url.filter(|u| !is_unknown(u)) else {
            let detail = if self.files.paths.is_empty() && self.packed.by_name.is_empty() {
                "The address of the old site is needed to find this file."
            } else {
                "This file is not in the archive."
            };
            self.note(NoteKind::Media, src, detail);
            return None;
        };
        let url = self.original(url);
        let key = clean_url(url.as_str())?;
        if self.media.contains_key(&key) {
            return Some(key);
        }
        if let Some((url, path)) = self.beside(&url) {
            return self.insert(clean_url(url.as_str())?, MediaSource::Archive(path));
        }
        self.insert(key.clone(), MediaSource::Url(key))
    }

    /// The file in the archive for an address of the old site. The upload itself
    /// goes before a smaller copy of it.
    fn beside(&self, url: &Url) -> Option<(Url, String)> {
        if self.packed.by_name.is_empty() {
            return None;
        }
        let is_ours = self.is_internal(url);
        let whole = without_size(url.path()).map(|(stem, ext)| {
            let mut whole = url.clone();
            whole.set_path(&format!("{stem}{ext}"));
            whole
        });
        whole.into_iter().chain([url.clone()]).find_map(|url| {
            let path = self.packed.find(url.path(), is_ours)?.clone();
            Some((url, path))
        })
    }

    fn insert(&mut self, key: String, source: MediaSource) -> Option<String> {
        if self.media.contains_key(&key) {
            return Some(key);
        }
        if self.media.len() >= self.max_media {
            self.note(
                NoteKind::Media,
                "limit",
                "The import holds too many files. This one was left out.",
            );
            return None;
        }
        let item = MediaItem {
            file_name: file_name(&source),
            key: key.clone(),
            source,
            title: String::new(),
            alt: String::new(),
            caption: String::new(),
            uses: 0,
        };
        self.media.insert(key.clone(), item);
        Some(key)
    }

    /// The upload behind a resized or proxied copy, as far as it is known.
    fn original(&self, mut url: Url) -> Url {
        // Jetpack's image proxy: i0.wp.com/example.com/uploads/a.jpg?resize=…
        if matches!(
            url.host_str(),
            Some("i0.wp.com" | "i1.wp.com" | "i2.wp.com" | "i3.wp.com")
        ) {
            if let Ok(behind) = Url::parse(&format!("https:/{}", url.path())) {
                url = behind;
            }
        }
        url.set_fragment(None);
        if let Some(site) = self.site.as_ref().filter(|_| self.is_internal(&url)) {
            // One spelling for http/https and www, which exports mix.
            let _ = url.set_scheme(site.scheme());
            let _ = url.set_host(site.host_str());
        }
        if self.media.contains_key(url.as_str()) {
            return url;
        }
        let mut bare = url.clone();
        bare.set_query(None);
        if self.media.contains_key(bare.as_str()) {
            return bare;
        }
        // WordPress stores very large uploads as `photo-scaled.jpg`.
        let name = bare.as_str();
        let candidates = [
            name.rfind('.').map(|dot| name.split_at(dot)),
            without_size(name),
        ];
        for (stem, ext) in candidates.into_iter().flatten() {
            for full in [format!("{stem}{ext}"), format!("{stem}-scaled{ext}")] {
                if self.media.contains_key(&full) {
                    return Url::parse(&full).unwrap_or(url);
                }
            }
        }
        url
    }

    fn absolute(&self, href: &str) -> Option<Url> {
        let url = if href.starts_with("//") {
            Url::parse(&format!("https:{href}")).ok()?
        } else if scheme(href).is_some() {
            Url::parse(href).ok()?
        } else {
            self.base.as_ref().or(self.site.as_ref())?.join(href).ok()?
        };
        // `Url` drops line breaks, so the scheme is only certain now.
        let web = matches!(url.scheme(), "http" | "https") && url.has_host();
        (web && url.username().is_empty() && url.password().is_none()).then_some(url)
    }

    /// Look for `src` in the archive: next to the current file, then under the
    /// folders the old site served from its root.
    fn file(&self, src: &str) -> Option<String> {
        if self.files.paths.is_empty() {
            return None;
        }
        let path = match Url::parse(src) {
            Ok(url) if self.is_internal(&url) => url.path().to_owned(),
            Ok(_) => return None,
            Err(_) if src.starts_with("//") => return None,
            Err(_) => src.to_owned(),
        };
        let path = path.split(['?', '#']).next().unwrap_or("");
        let path = percent_decode(path).to_lowercase();
        let find = |p: String| self.files.paths.get(&p).cloned();
        if !path.starts_with('/') {
            let near = join(&self.files.dir.to_lowercase(), &path)?;
            if let Some(hit) = find(near) {
                return Some(hit);
            }
        }
        let path = join("", path.trim_start_matches('/'))?;
        self.files
            .roots
            .iter()
            .find_map(|root| find(join(&root.to_lowercase(), &path)?))
    }

    /// The old address of a text file that a link names by its path.
    fn page_file(&self, href: &str) -> Option<String> {
        let at = href.find(['?', '#']).unwrap_or(href.len());
        let (path, suffix) = href.split_at(at);
        let path = percent_decode(path).to_lowercase();
        let path = match path.strip_prefix('/') {
            Some(path) => join("", path)?,
            None => join(&self.files.dir.to_lowercase(), &path)?,
        };
        let address = self.files.pages.get(&path)?;
        Some(format!("{address}{suffix}"))
    }

    fn inline(&mut self, src: &str) -> Option<String> {
        let bytes = src
            .split_once(',')
            .filter(|(head, _)| head.to_ascii_lowercase().ends_with(";base64"))
            .filter(|(_, data)| data.len() <= MAX_INLINE / 3 * 4 + 4)
            .and_then(|(_, data)| {
                let data: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
                base64::engine::general_purpose::STANDARD.decode(data).ok()
            })
            .filter(|b| crate::media::sniff::sniff(b).is_some());
        let Some(bytes) = bytes else {
            self.note(
                NoteKind::Media,
                "data: picture",
                "The picture written into the page is not one Gesso can read, or is over 5 MB.",
            );
            return None;
        };
        // Tiny ones are placeholders for pictures that load later.
        if bytes.len() < 100 {
            return None;
        }
        let digest = Sha256::digest(&bytes);
        let key = digest[..16]
            .iter()
            .fold(String::from("inline:"), |s, b| format!("{s}{b:02x}"));
        if !self.media.contains_key(&key) {
            self.inline_bytes += bytes.len();
            if self.inline_bytes > MAX_INLINE_TOTAL {
                self.inline_bytes -= bytes.len();
                self.note(
                    NoteKind::Media,
                    "data: picture",
                    "Pictures written into pages are over 50 MB together.",
                );
                return None;
            }
        }
        self.insert(key, MediaSource::Inline(bytes))
    }
}

fn is_unknown(url: &Url) -> bool {
    UNKNOWN.strip_prefix("https://") == url.host_str()
}

/// `dir/path` without `.` and `..`. `None` when it leaves the archive.
pub fn join(dir: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

fn root_relative(url: &Url) -> String {
    // Two of them at the start would lead to another host.
    let mut out = format!("/{}", url.path().trim_start_matches('/'));
    if let Some(q) = url.query() {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = url.fragment() {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// Percent-encode what an attribute or header must not hold.
fn clean_url(url: &str) -> Option<String> {
    let mut out = String::with_capacity(url.len());
    for c in url.chars() {
        match c {
            ' ' | '"' | '\'' | '<' | '>' | '\\' | '`' => {
                out.push_str(&format!("%{:02X}", c as u32));
            }
            c if c.is_control() => return None,
            c => out.push(c),
        }
    }
    (out.len() <= MAX_URL).then_some(out)
}

fn scheme(s: &str) -> Option<String> {
    let at = s.find([':', '/', '?', '#'])?;
    let name = &s[..at];
    (s[at..].starts_with(':')
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')))
    .then(|| name.to_ascii_lowercase())
}

/// Whether a link with this ending is a download.
pub fn is_document(path: &str) -> bool {
    let ext = path.rsplit('/').next().and_then(|n| n.rsplit_once('.'));
    ext.is_some_and(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "pdf"
                | "doc"
                | "docx"
                | "xls"
                | "xlsx"
                | "ppt"
                | "pptx"
                | "odt"
                | "ods"
                | "odp"
                | "csv"
                | "txt"
                | "zip"
                | "epub"
                | "mp3"
                | "m4a"
                | "ogg"
                | "wav"
                | "mp4"
                | "m4v"
                | "mov"
                | "webm"
                | "jpg"
                | "jpeg"
                | "png"
                | "gif"
                | "webp"
                | "avif"
                | "svg"
        )
    })
}

/// `photo-300x200.jpg` → `photo` and `.jpg`.
fn without_size(url: &str) -> Option<(&str, &str)> {
    let dot = url.rfind('.')?;
    let (stem, ext) = url.split_at(dot);
    let dash = stem.rfind('-')?;
    let (w, h) = stem[dash + 1..].split_once('x')?;
    let digits = |s: &str| (1..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    (digits(w) && digits(h)).then_some((&stem[..dash], ext))
}

fn file_name(source: &MediaSource) -> String {
    let path = match source {
        MediaSource::Url(url) => url.split(['?', '#']).next().unwrap_or(url),
        MediaSource::Archive(path) => path,
        MediaSource::Inline(_) => return "picture".into(),
    };
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    percent_decode(name)
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(120)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets(site: Option<&str>) -> Assets {
        Assets::new(site.map(|s| Url::parse(s).unwrap()), &Limits::default())
    }

    #[test]
    fn links_are_absolute_or_root_relative() {
        let mut a = assets(Some("https://www.old.example"));
        let origin = a.origin.clone();
        a.begin(origin, Some("https://old.example/2024/post/"));
        for (href, want) in [
            ("http://old.example/about/?a=1#x", Some("/about/?a=1#x")),
            ("https://WWW.old.example", Some("/")),
            ("/contact", Some("/contact")),
            ("../next/", Some("/2024/next/")),
            ("#part", Some("#part")),
            (
                "https://other.example/a b\"c",
                Some("https://other.example/a%20b%22c"),
            ),
            ("//cdn.example/x", Some("https://cdn.example/x")),
            ("https://old.example//cdn.example/x", Some("/cdn.example/x")),
            (
                "mailto:me@old.example?subject=Hi there",
                Some("mailto:me@old.example?subject=Hi%20there"),
            ),
            ("tel:+351123", Some("tel:+351123")),
            ("JavaScript:alert(1)", None),
            ("java\nscript:alert(1)", None),
            ("ft\tp://old.example/x", None),
            ("data:text/html,x", None),
            ("https://user:pw@old.example/", None),
            (
                "/files/Report.pdf",
                Some("https://old.example/files/Report.pdf"),
            ),
            ("#", None),
            ("", None),
        ] {
            let want = want.map(|w| w.replace("https://old", "https://www.old"));
            assert_eq!(a.link(href), want, "{href:?}");
        }
        let mut a = assets(None);
        assert_eq!(a.link("/about/"), Some("/about/".into()));
        assert_eq!(a.link("about/"), None, "no base to resolve it");
        let origin = a.origin.clone();
        a.begin(origin, Some("/blog/one/"));
        assert_eq!(a.link("../two/#x"), Some("/blog/two/#x".into()));
        assert_eq!(a.media("/img/a.png", "", ""), None, "nowhere to fetch it");
        assert_eq!(
            a.link("https://x.example/a"),
            Some("https://x.example/a".into())
        );
    }

    #[test]
    fn copies_of_a_picture_are_one_file() {
        let mut a = assets(Some("https://old.example"));
        let full = "https://old.example/wp-content/uploads/cat.jpg";
        assert_eq!(a.library(full, "Cat", "A cat", "").as_deref(), Some(full));
        for src in [
            "http://www.old.example/wp-content/uploads/cat-300x200.jpg",
            "/wp-content/uploads/cat.jpg?w=640",
            "https://i0.wp.com/old.example/wp-content/uploads/cat.jpg?resize=300%2C200&ssl=1",
        ] {
            assert_eq!(a.media(src, "", "").as_deref(), Some(full), "{src}");
        }
        let scaled = "https://old.example/uploads/sea-scaled.jpg";
        a.library(scaled, "", "", "");
        for src in [
            "/uploads/sea.jpg",
            "/uploads/sea-300x200.jpg",
            "/uploads/sea-scaled.jpg",
        ] {
            assert_eq!(a.media(src, "", "").as_deref(), Some(scaled), "{src}");
        }
        // Without the upload in the library the copy is all there is.
        let copy = "https://old.example/wp-content/uploads/dog-300x200.jpg";
        assert_eq!(a.media(copy, "", "").as_deref(), Some(copy));
        let (media, _) = a.finish();
        assert_eq!(media.len(), 3);
        assert_eq!((media[1].uses, media[1].alt.as_str()), (3, "A cat"));
    }

    #[test]
    fn files_are_found_in_the_archive() {
        let mut a = assets(Some("https://old.example/"));
        let files = a.files();
        for p in [
            "content/posts/hi/Photo 1.png",
            "static/img/logo.png",
            "content/posts/hi/index.md",
        ] {
            files.paths.insert(p.to_lowercase(), p.to_owned());
        }
        files.roots = vec!["static".into(), String::new()];
        files.dir = "content/posts/hi".into();
        files
            .pages
            .insert("content/posts/other.md".into(), "/posts/other/".into());
        for (src, want) in [
            (
                "photo%201.png",
                Some("archive:content/posts/hi/Photo 1.png"),
            ),
            (
                "./Photo 1.png?x",
                Some("archive:content/posts/hi/Photo 1.png"),
            ),
            ("/img/logo.png", Some("archive:static/img/logo.png")),
            (
                "https://old.example/img/logo.png",
                Some("archive:static/img/logo.png"),
            ),
            (
                "../../../../../etc/passwd",
                Some("https://old.example/etc/passwd"),
            ),
            (
                "https://cdn.example/a.png",
                Some("https://cdn.example/a.png"),
            ),
        ] {
            assert_eq!(a.media(src, "", "").as_deref(), want, "{src}");
        }
        assert_eq!(a.link("../other.md#a").as_deref(), Some("/posts/other/#a"));
    }

    #[test]
    fn pictures_in_the_page_are_kept_if_they_are_pictures() {
        let mut a = assets(None);
        let gif = [b"GIF89a".as_slice(), &[7; 200]].concat();
        let data = base64::engine::general_purpose::STANDARD.encode(&gif);
        let key = a
            .media(&format!("data:image/gif;base64,{data}"), "", "")
            .unwrap();
        assert!(key.starts_with("inline:"));
        assert_eq!(a.get(&key).unwrap().source, MediaSource::Inline(gif));
        assert_eq!(a.media("data:image/svg+xml,%3Csvg/%3E", "", ""), None);
        assert_eq!(
            a.media("data:image/gif;base64,R0lGODlhAQABAAAAACw=", "", ""),
            None
        );
        let script = base64::engine::general_purpose::STANDARD.encode("<script>".repeat(50));
        assert_eq!(
            a.media(&format!("data:image/png;base64,{script}"), "", ""),
            None
        );
    }
}
