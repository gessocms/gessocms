//! Web fonts the site serves itself.
//!
//! Saving a font address fetches its stylesheet and WOFF2 files once, through
//! the same guarded egress as deploys, and keeps them in the media folder
//! under `fonts/`. Visitors then never contact the font service. The
//! stylesheet is parsed and written again from checked values; nothing from
//! the service is copied into a page as is.

use crate::ai::egress::{Dial, Feature, Resolve, ResolverFor};
use crate::deploy::http::{send_with, DeployDial, HostPolicy, HttpError};
use gesso_render::{webfont_host, FontAsset, FontCss, WebfontHost};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

const DIR: &str = "fonts";
const PREFIX: &str = "/media/fonts/";
/// Chinese, Japanese and Korean families come in about 120 parts per weight.
const MAX_FILES: usize = 260;
const MAX_TOTAL: usize = 16 * 1024 * 1024;
/// Saving waits for this, so it has to end before the request times out.
const BUDGET: Duration = Duration::from_secs(20);
const PARALLEL: usize = 8;
/// Longer rules go in a file of their own instead of on every page.
const INLINE: usize = 6 * 1024;
/// Font services pick the format by browser and send TTF to unknown ones.
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";

/// A family stored in the media folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stored {
    /// Hash that names the stylesheet.
    pub css: String,
    pub family: String,
    pub files: usize,
    pub bytes: usize,
}

/// Fetch and store the family behind `href`. The error is a sentence that
/// says why the site keeps linking to the font service instead.
pub(crate) async fn store(
    href: &str,
    media_dir: &Path,
    test_base: Option<&str>,
) -> Result<Stored, String> {
    // Unit tests must never reach a real font service.
    if cfg!(test) && test_base.is_none() {
        return Err("The font service is not reachable from tests.".into());
    }
    let resolver = ResolverFor::feature(Feature::Fonts);
    store_with(href, media_dir, test_base, &resolver, &DeployDial).await
}

async fn store_with<R: Resolve + Sync, D: Dial + Sync>(
    href: &str,
    media_dir: &Path,
    test_base: Option<&str>,
    resolver: &R,
    dial: &D,
) -> Result<Stored, String> {
    let host = webfont_host(href).ok_or("This font service is not supported.")?;
    if !host.self_host {
        return Err(format!(
            "The license of {} does not allow serving its fonts from your own site.",
            host.host
        ));
    }
    let fetcher = Fetcher {
        host,
        test_base,
        resolver,
        dial,
    };
    tokio::time::timeout(BUDGET, fetcher.store(href, media_dir))
        .await
        .map_err(|_| format!("{} took too long to answer.", host.host))?
}

struct Fetcher<'a, R, D> {
    host: &'static WebfontHost,
    test_base: Option<&'a str>,
    resolver: &'a R,
    dial: &'a D,
}

impl<R: Resolve + Sync, D: Dial + Sync> Fetcher<'_, R, D> {
    async fn get(&self, url: &str, accept: &str) -> Result<Vec<u8>, String> {
        let hosts = [self.host.host, self.host.files.unwrap_or(self.host.host)];
        let (target, policy) = match self.test_base {
            Some(base) => {
                let rest = url.strip_prefix("https://").unwrap_or(url);
                (
                    format!("{}/{rest}", base.trim_end_matches('/')),
                    HostPolicy::Open,
                )
            }
            None => (url.to_owned(), HostPolicy::Pin(&hosts)),
        };
        let reply = send_with(
            &target,
            "GET",
            &[("User-Agent", USER_AGENT), ("Accept", accept)],
            b"",
            policy,
            self.test_base.is_some(),
            self.resolver,
            self.dial,
        )
        .await
        .map_err(|e| match e {
            HttpError::Timeout => format!("{} took too long to answer.", self.host.host),
            HttpError::Busy => crate::ai::names::BUSY.to_owned(),
            _ => format!("{} could not be reached from this server.", self.host.host),
        })?;
        match reply.status {
            200 => Ok(reply.body),
            400 | 404 => Err(format!(
                "{} does not know this address. Copy it again from the font's page.",
                self.host.host
            )),
            code => Err(format!("{} answered with error {code}.", self.host.host)),
        }
    }

    async fn store(&self, href: &str, media_dir: &Path) -> Result<Stored, String> {
        let css = Box::pin(self.get(href, "text/css,*/*;q=0.1")).await?;
        let css = String::from_utf8(css).map_err(|_| "The stylesheet is not text.")?;
        let base = Url::parse(href).map_err(|_| "The address is not valid.")?;
        let faces: Vec<Face> = parse(&css, &base)
            .into_iter()
            .filter(|face| {
                let from = face.url.host_str();
                face.url.scheme() == "https"
                    && face.url.port().is_none()
                    && (from == Some(self.host.host) || from == self.host.files)
            })
            .collect();
        let Some(family) = faces.first().map(|f| f.family.clone()) else {
            return Err("The stylesheet has no WOFF2 fonts that can be stored.".into());
        };
        // A variable font lists one file under several weights.
        let mut urls: Vec<&str> = faces.iter().map(|f| f.url.as_str()).collect();
        urls.sort_unstable();
        urls.dedup();
        if urls.len() > MAX_FILES {
            return Err(format!(
                "The family has {} files; at most {MAX_FILES} are stored. Ask for fewer weights.",
                urls.len()
            ));
        }

        let dir = media_dir.join(DIR);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|_| "The media folder is not writable.")?;
        let mut names = HashMap::new();
        let mut bytes = 0;
        for group in urls.chunks(PARALLEL) {
            for (url, font) in group.iter().zip(self.get_all(group).await?) {
                if !is_woff2(&font) {
                    return Err(format!("{} sent a damaged font file.", self.host.host));
                }
                bytes += font.len();
                if bytes > MAX_TOTAL {
                    return Err("The family is larger than 16 MB. Ask for fewer weights.".into());
                }
                let hash = hex(&font);
                write(&dir, &format!("{hash}.woff2"), font).await?;
                names.insert((*url).to_owned(), hash);
            }
        }
        let css = stylesheet(&faces, &names);
        let hash = hex(css.as_bytes());
        write(&dir, &format!("{hash}.css"), css.into_bytes()).await?;
        Ok(Stored {
            css: hash,
            family,
            files: urls.len(),
            bytes,
        })
    }

    /// Fetch a group at once, in order.
    async fn get_all(&self, urls: &[&str]) -> Result<Vec<Vec<u8>>, String> {
        // Boxed: eight inline copies of a TLS exchange are too big for a stack.
        let one = |i: usize| {
            Box::pin(async move {
                match urls.get(i) {
                    Some(url) => self.get(url, "font/woff2,*/*;q=0.1").await.map(Some),
                    None => Ok(None),
                }
            })
        };
        let (a, b, c, d, e, f, g, h) = tokio::try_join!(
            one(0),
            one(1),
            one(2),
            one(3),
            one(4),
            one(5),
            one(6),
            one(7)
        )?;
        Ok([a, b, c, d, e, f, g, h].into_iter().flatten().collect())
    }
}

/// Write through a temporary name, so a crash never leaves half a font under
/// a name that says what is in it.
async fn write(dir: &Path, name: &str, bytes: Vec<u8>) -> Result<(), String> {
    let path = dir.join(name);
    if tokio::fs::metadata(&path)
        .await
        .is_ok_and(|m| m.len() == bytes.len() as u64)
    {
        return Ok(());
    }
    let tmp = dir.join(format!(".{name}.{}", gesso_core::content::new_id()));
    let result = async {
        let mut file = tokio::fs::File::create_new(&tmp).await?;
        tokio::io::AsyncWriteExt::write_all(&mut file, &bytes).await?;
        file.sync_all().await?;
        tokio::fs::rename(&tmp, &path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    result.map_err(|_| "The font could not be written to the media folder.".into())
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// The header says WOFF2 and gives the size the file really has.
fn is_woff2(bytes: &[u8]) -> bool {
    bytes.starts_with(b"wOF2")
        && bytes
            .get(8..12)
            .and_then(|n| n.try_into().ok())
            .is_some_and(|n| u32::from_be_bytes(n) as usize == bytes.len())
}

/// The stored family as the renderer needs it. `None` when a file is gone, so
/// that the page falls back to the font service.
pub(crate) fn asset(media_dir: &Path, css_hash: &str) -> Option<FontAsset> {
    let href = stylesheet_href(css_hash);
    let css = String::from_utf8(read(media_dir, &href).ok()?).ok()?;
    let files = files_in(&css);
    let all = files
        .iter()
        .all(|f| path_of(media_dir, f).is_some_and(|p| p.is_file()));
    if files.is_empty() || !all {
        tracing::warn!(css = css_hash, "stored font files are missing");
        return None;
    }
    let preload = preload(&css);
    Some(FontAsset {
        css: if css.len() <= INLINE {
            FontCss::Inline(css)
        } else {
            FontCss::File(href)
        },
        preload,
    })
}

/// Names in the media folder of the files a site needs to serve `font`.
pub(crate) fn names(font: &FontAsset, media_dir: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    let name = |href: &str| href.trim_start_matches("/media/").to_owned();
    let css = match &font.css {
        FontCss::Inline(css) => css.clone(),
        FontCss::File(href) => {
            names.push(name(href));
            String::from_utf8(read(media_dir, href)?).map_err(std::io::Error::other)?
        }
    };
    names.extend(files_in(&css).into_iter().map(name));
    Ok(names)
}

/// Address of a stored stylesheet.
pub(crate) fn stylesheet_href(css_hash: &str) -> String {
    format!("{PREFIX}{css_hash}.css")
}

/// Read a stored font or stylesheet by its public path.
fn read(media_dir: &Path, href: &str) -> std::io::Result<Vec<u8>> {
    let path = path_of(media_dir, href)
        .ok_or_else(|| std::io::Error::other("not a stored font address"))?;
    std::fs::read(path)
}

fn path_of(media_dir: &Path, href: &str) -> Option<PathBuf> {
    file(media_dir, href.strip_prefix(PREFIX)?)
}

/// Where a stored font or stylesheet is, if `name` is the name of one.
pub(crate) fn file(media_dir: &Path, name: &str) -> Option<PathBuf> {
    let (hash, ext) = name.split_once('.')?;
    let ok = hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && matches!(ext, "css" | "woff2");
    ok.then(|| media_dir.join(DIR).join(name))
}

/// Font paths in a stylesheet [`stylesheet`] wrote, each once.
fn files_in(css: &str) -> Vec<&str> {
    let mut files: Vec<&str> = css
        .split("src:url(")
        .skip(1)
        .filter_map(|rest| rest.split(')').next())
        .collect();
    files.sort_unstable();
    files.dedup();
    files
}

/// The regular weight for Latin text, which most pages show first.
fn preload(css: &str) -> Option<String> {
    let faces: Vec<&str> = css.split("@font-face{").skip(1).collect();
    let score = |face: &&&str| {
        let has = |s: &str| face.contains(s);
        let latin = !has("unicode-range:") || has("U+0000-00FF") || has("U+0-FF");
        let upright = !has("font-style:italic") && !has("font-style:oblique");
        let regular = face
            .split_once("font-weight:")
            .and_then(|(_, rest)| rest.split(';').next())
            .is_none_or(|weight| {
                let mut ends = weight.split(' ').filter_map(|n| n.parse::<f32>().ok());
                let low = ends.next().unwrap_or(400.0);
                low <= 400.0 && ends.next().unwrap_or(low) >= 400.0
            });
        u8::from(latin) * 4 + u8::from(upright) * 2 + u8::from(regular)
    };
    // `max_by_key` keeps the last of equals; the first is the lightest.
    let best = faces.iter().rev().max_by_key(score)?;
    if score(&best) < 6 {
        return None;
    }
    files_in(&format!("@font-face{{{best}"))
        .first()
        .map(|s| (*s).to_owned())
}

/// One checked `@font-face` rule.
#[derive(Debug, PartialEq, Eq)]
struct Face {
    family: String,
    url: Url,
    /// Other declarations, already checked, in a fixed order.
    rest: String,
}

fn stylesheet(faces: &[Face], names: &HashMap<String, String>) -> String {
    let mut css = String::new();
    for face in faces {
        let Some(hash) = names.get(face.url.as_str()) else {
            continue;
        };
        let _ = write!(
            css,
            "@font-face{{font-family:\"{}\";{}font-display:swap;src:url({PREFIX}{hash}.woff2) format(\"woff2\")}}",
            face.family, face.rest
        );
    }
    css
}

/// Read the `@font-face` rules of a font service's stylesheet. Rules without
/// a WOFF2 file, and values that are not plain font descriptors, are skipped.
fn parse(css: &str, base: &Url) -> Vec<Face> {
    let css = without_comments(css);
    css.split("@font-face")
        .skip(1)
        .filter_map(|rule| {
            let body = rule.trim_start().strip_prefix('{')?.split('}').next()?;
            face(body, base)
        })
        .collect()
}

fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out + rest
}

fn face(body: &str, base: &Url) -> Option<Face> {
    let mut family = None;
    let mut url = None;
    let mut found: HashMap<&str, String> = HashMap::new();
    for declaration in declarations(body) {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        match name.as_str() {
            "font-family" => family = plain_family(value),
            "src" => url = woff2_url(value, base).or(url),
            _ => {
                if let Some((key, _)) = DESCRIPTORS
                    .iter()
                    .find(|(key, ok)| *key == name && descriptor_ok(value, ok))
                {
                    found.insert(key, value.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
        }
    }
    let mut rest = String::new();
    for (key, _) in DESCRIPTORS {
        if let Some(value) = found.get(key) {
            let _ = write!(rest, "{key}:{value};");
        }
    }
    Some(Face {
        family: family?,
        url: url?,
        rest,
    })
}

/// Descriptors that are kept, and the punctuation their values may use.
const DESCRIPTORS: &[(&str, &str)] = &[
    ("font-style", ". -"),
    ("font-weight", ". "),
    ("font-stretch", ". %-"),
    ("unicode-range", "+-?, "),
];

fn descriptor_ok(value: &str, extra: &str) -> bool {
    !value.is_empty()
        && value.len() <= 4096
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(c) || c == '\n')
}

/// Split at `;` outside quotes and parentheses (data URLs contain `;`).
fn declarations(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut depth, mut quote) = (0, 0u32, None);
    for (i, c) in body.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ';') if depth == 0 => {
                out.push(&body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&body[start..]);
    out
}

fn plain_family(value: &str) -> Option<String> {
    let name = value.trim_matches(|c| c == '"' || c == '\'').trim();
    let ok = (1..=80).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_'));
    ok.then(|| name.to_owned())
}

fn woff2_url(src: &str, base: &Url) -> Option<Url> {
    src.split("url(").skip(1).find_map(|part| {
        let (raw, after) = part.split_once(')')?;
        let raw = raw.trim().trim_matches(|c| c == '"' || c == '\'');
        let after = after.split(',').next().unwrap_or("").to_ascii_lowercase();
        let url = base.join(raw).ok()?;
        (after.contains("woff2") || (!after.contains("format") && url.path().ends_with(".woff2")))
            .then_some(url)
    })
}

/// The family name in a font service address, for when the stylesheet cannot
/// be read: `family=Source+Serif+4:wght@400` or `f[]=satoshi@400`.
pub(crate) fn family_in_address(href: &str) -> Option<String> {
    let url = Url::parse(href).ok()?;
    let (key, value) = url
        .query_pairs()
        .find(|(k, _)| k == "family" || k == "f[]")?;
    let name = value.split([':', '@', '|', ',']).next()?.trim();
    // Bunny and Fontshare use slugs; their stylesheets use capitals.
    let name = if key == "f[]" || url.host_str() == Some("fonts.bunny.net") {
        name.split('-')
            .map(|word| {
                let mut chars = word.chars();
                chars.next().map_or(String::new(), |c| {
                    c.to_ascii_uppercase().to_string() + chars.as_str()
                })
            })
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        name.to_owned()
    };
    plain_family(&name)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use axum::extract::{Request, State};
    use axum::http::{header, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::Router;
    use std::sync::{Arc, Mutex};

    const HREF: &str = "https://fonts.googleapis.com/css2?family=Source+Serif+4:wght@400;700";

    fn woff2(fill: u8, len: u32) -> Vec<u8> {
        let mut font = b"wOF2\0\x01\0\0".to_vec();
        font.extend_from_slice(&len.to_be_bytes());
        font.resize(len as usize, fill);
        font
    }

    /// A font service on loopback. Returns its address and what it was asked.
    pub(crate) async fn service(css: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        async fn answer(
            State((css, asked)): State<(&'static str, Arc<Mutex<Vec<String>>>)>,
            req: Request,
        ) -> Response {
            let path = req.uri().to_string();
            asked.lock().unwrap().push(path.clone());
            let agent = req.headers()[header::USER_AGENT].to_str().unwrap();
            assert!(agent.starts_with("Mozilla/5.0"), "{agent}");
            if path.contains("/css") {
                return ([(header::CONTENT_TYPE, "text/css")], css).into_response();
            }
            match path.rsplit('/').next() {
                Some("latin.woff2") => woff2(1, 900).into_response(),
                Some("greek.woff2") => woff2(2, 700).into_response(),
                Some("broken.woff2") => b"<html>".to_vec().into_response(),
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
        let app = Router::new()
            .fallback(answer)
            .with_state((css, asked.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, asked)
    }

    pub(crate) const CSS: &str = r#"
/* greek */
@font-face {
  font-family: 'Source Serif 4';
  font-style: normal;
  font-weight: 400;
  font-display: swap;
  src: url(https://fonts.gstatic.com/s/greek.woff2) format('woff2');
  unicode-range: U+0370-0377, U+037A-037F;
}
/* latin */
@font-face {
  font-family: 'Source Serif 4';
  font-style: normal;
  font-weight: 400;
  src: url(https://fonts.gstatic.com/s/latin.woff2) format('woff2');
  unicode-range: U+0000-00FF, U+0131;
}
@font-face {
  font-family: 'Source Serif 4';
  font-style: normal;
  font-weight: 700;
  src: url(https://fonts.gstatic.com/s/latin.woff2) format('woff2');
  unicode-range: U+0000-00FF, U+0131;
}
"#;

    #[tokio::test]
    async fn a_family_is_stored_once_and_written_again_from_checked_values() {
        let (base, asked) = service(CSS).await;
        let media = tempfile::tempdir().unwrap();
        let stored = store(HREF, media.path(), Some(&base)).await.unwrap();
        assert_eq!(stored.family, "Source Serif 4");
        assert_eq!((stored.files, stored.bytes), (2, 1600));
        assert_eq!(asked.lock().unwrap().len(), 3, "one request per file");

        let asset = asset(media.path(), &stored.css).unwrap();
        let FontCss::Inline(css) = &asset.css else {
            panic!("a small family is inlined")
        };
        assert_eq!(css.matches("@font-face").count(), 3);
        assert_eq!(css.matches("font-display:swap").count(), 3);
        assert!(css.contains("font-family:\"Source Serif 4\";font-style:normal;font-weight:700;unicode-range:U+0000-00FF, U+0131;"));
        assert!(!css.contains("http"), "{css}");
        let latin = format!("{PREFIX}{}.woff2", hex(&woff2(1, 900)));
        assert_eq!(asset.preload.as_deref(), Some(latin.as_str()));
        assert_eq!(files_in(css).len(), 2);

        std::fs::remove_file(path_of(media.path(), &latin).unwrap()).unwrap();
        assert_eq!(super::asset(media.path(), &stored.css), None);
    }

    #[tokio::test]
    async fn a_font_that_cannot_be_stored_says_why() {
        let media = tempfile::tempdir().unwrap();
        let try_css = |css: &'static str| async move {
            let (base, _) = service(css).await;
            let media = tempfile::tempdir().unwrap();
            let reason = store(HREF, media.path(), Some(&base)).await.unwrap_err();
            let left: Vec<_> = std::fs::read_dir(media.path().join(DIR))
                .map(|d| d.map(|e| e.unwrap().file_name()).collect())
                .unwrap_or_default();
            assert!(left.is_empty(), "{left:?}");
            reason
        };
        assert!(try_css("body{}").await.contains("no WOFF2"));
        let foreign =
            "@font-face{font-family:X;src:url(https://evil.test/latin.woff2) format('woff2')}";
        assert!(try_css(foreign).await.contains("no WOFF2"));
        let broken = "@font-face{font-family:X;src:url(https://fonts.gstatic.com/broken.woff2) format('woff2')}";
        assert!(try_css(broken).await.contains("damaged"));
        let gone = "@font-face{font-family:X;src:url(https://fonts.gstatic.com/gone.woff2) format('woff2')}";
        assert!(try_css(gone).await.contains("does not know"));

        let adobe = store(
            "https://use.typekit.net/abc.css",
            media.path(),
            Some("http://127.0.0.1:1"),
        )
        .await
        .unwrap_err();
        assert!(adobe.contains("license"));
        let down = store(HREF, media.path(), Some("http://127.0.0.1:1"))
            .await
            .unwrap_err();
        assert!(down.contains("could not be reached"), "{down}");
    }

    #[tokio::test]
    async fn without_the_test_address_only_pinned_public_hosts_are_dialled() {
        use crate::ai::egress::{MapResolver, ScriptDial};
        let media = tempfile::tempdir().unwrap();
        let resolver = MapResolver {
            map: HashMap::from([(
                "fonts.googleapis.com".to_owned(),
                vec!["169.254.169.254".parse().unwrap()],
            )]),
        };
        let dial = ScriptDial::new(vec![]);
        let err = store_with(HREF, media.path(), None, &resolver, &dial)
            .await
            .unwrap_err();
        assert!(err.contains("could not be reached"));
        assert_eq!(dial.dial_count(), 0);
    }

    #[test]
    fn hostile_stylesheets_cannot_add_rules() {
        let base = Url::parse(HREF).unwrap();
        let css = r#"@font-face{font-family:"X\"} body{background:red";src:url(a.woff2) format("woff2")}
            @font-face{font-family:Y;font-weight:400;font-style:expression(1);unicode-range:U+0-FF</style>;src:url("a;b.woff2") format("woff2")}"#;
        let faces = parse(css, &base);
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].family, "Y");
        assert_eq!(faces[0].rest, "font-weight:400;");
        assert_eq!(faces[0].url.host_str(), Some("fonts.googleapis.com"));
    }

    #[test]
    fn family_names_come_from_the_address_when_the_service_is_down() {
        for (href, family) in [
            (HREF, "Source Serif 4"),
            (
                "https://fonts.bunny.net/css?family=open-sans:400,700",
                "Open Sans",
            ),
            (
                "https://api.fontshare.com/v2/css?f[]=satoshi@400",
                "Satoshi",
            ),
        ] {
            assert_eq!(family_in_address(href).as_deref(), Some(family));
        }
        assert_eq!(family_in_address("https://use.typekit.net/abc.css"), None);
    }
}
