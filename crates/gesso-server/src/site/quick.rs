//! A page that the router has led to before, answered without it.
//!
//! On the way through all routes and layers, a visit asks for memory some hundred
//! times, and in the program for Linux only one thread at a time gets any. That took
//! more than the page itself. Here it is the same answer with a few.
//!
//! What decides about a visit is asked here as it is there: the switches of the
//! server, the limit for the address of the visitor, the redirects, and how the
//! file and the policy look in the folder at this moment. Whatever is not a
//! plain visit to such a page takes the long way, and so does a page that has to
//! be read and may have to wait for the drive.

use super::info::Info;
use super::serve::{self, Stamp};
use super::{beneath, has_published_site};
use crate::http::encoding::{none_match, Coding};
use crate::http::{add_headers, log_answer, visit_counts, AppState};
use crate::publish::may_lead_away;
use axum::body::Body;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{Method, Request, Response, StatusCode};
use std::fs;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// Longer addresses take the long way.
const LONGEST: usize = 200;
/// Heads kept for the names of the site, each as it is, packed and unchanged.
const MOST: usize = 16;
/// As long as a name with a port can be.
const LONGEST_HOST: usize = 260;

/// How an address names its page: `/about/` or `/about`. The router can lead
/// the two to different places.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Written {
    Slash = 1,
    Bare = 2,
}

/// The folder of the page at `path`, if its address needs no reading: small
/// letters, digits, `-` and `_`. Then it is spelled like its folder, and like
/// an old address in the redirects.
pub(super) fn folder(path: &str) -> Option<(&str, Written)> {
    let rest = path.strip_prefix('/').filter(|_| path.len() <= LONGEST)?;
    let (rel, written) = match rest.strip_suffix('/') {
        Some(rel) => (rel, Written::Slash),
        None if rest.is_empty() => ("", Written::Slash),
        None => (rest, Written::Bare),
    };
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_';
    let named = |name: &str| !name.is_empty() && name.bytes().all(plain);
    ((rel.is_empty() && rest.is_empty()) || rel.split('/').all(named)).then_some((rel, written))
}

/// What the answers about pages say before their tag and their length, for one
/// name of the site.
struct Head {
    host: HeaderValue,
    coding: Option<Coding>,
    status: StatusCode,
    info: Option<Arc<Info>>,
    headers: HeaderMap,
}

#[derive(Default)]
pub(super) struct Heads(Mutex<Vec<Head>>);

impl Heads {
    /// The one that fits, or what `make` says.
    fn get(
        &self,
        (host, coding, status): (&HeaderValue, Option<Coding>, StatusCode),
        info: &Option<Arc<Info>>,
        make: impl FnOnce() -> HeaderMap,
    ) -> HeaderMap {
        let same = |head: &Head| match (&head.info, info) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        let mut heads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let fits = |head: &&Head| {
            head.coding == coding && head.status == status && head.host == host && same(head)
        };
        if let Some(head) = heads.iter().find(fits) {
            return head.headers.clone();
        }
        let headers = make();
        // Those of an earlier publish are of no more use.
        heads.retain(same);
        if heads.len() >= MOST {
            heads.clear();
        }
        // A copy: the value as it came keeps all that was read with it.
        let Ok(host) = HeaderValue::from_bytes(host.as_bytes()) else {
            return headers;
        };
        heads.push(Head {
            host,
            coding,
            status,
            info: info.clone(),
            headers: headers.clone(),
        });
        headers
    }
}

/// The answer to `request` from `peer`, or `None` for the long way. Nothing has
/// been counted or written to the log then.
pub(crate) fn answer<B>(
    state: &AppState,
    peer: IpAddr,
    request: &Request<B>,
) -> Option<Response<Body>> {
    let began = Instant::now();
    let (uri, asked) = (request.uri(), request.headers());
    let path = uri.path();
    if request.method() != Method::GET || uri.query().is_some() || uri.authority().is_some() {
        return None;
    }
    let (rel, written) = folder(path)?;
    let host = asked.get(header::HOST)?;
    let cache = &state.site_cache;
    // First, as it takes no look at the folder: most of what is asked besides
    // pages ends here.
    if !beneath(&state.public_dir, rel, |dir| {
        beneath(dir, "index.html", |file| cache.may_have(file, written))
    }) {
        return None;
    }
    if host.len() > LONGEST_HOST
        || !state.switch.is_nothing_on()
        || !has_published_site(&state.public_dir)
        || may_lead_away(&state.rebuild.rules, &state.public_dir, rel)
    {
        return None;
    }
    let (known, coding, body) = beneath(&state.public_dir, rel, |dir| {
        // Links are not followed, as in `published_file`.
        if !rel.is_empty() && !fs::symlink_metadata(dir).ok()?.is_dir() {
            return None;
        }
        beneath(dir, "index.html", |file| {
            let meta = fs::symlink_metadata(file).ok().filter(|m| m.is_file())?;
            let stamp = Stamp::of(&meta);
            let held = cache.held.get(file, stamp, asked);
            held.or_else(|| serve::read_again(cache, (&state.public_dir, file), stamp, asked))
        })
    })?;
    if !known.is_led_to(written) {
        return None;
    }
    let info = cache.info(&state.public_dir);
    if info.as_ref().is_some_and(|info| info.has_own_policy(rel)) {
        return None;
    }
    let tag = known.entity_tag(coding);
    let status = match none_match(asked, tag.to_str().ok()?) {
        true => StatusCode::NOT_MODIFIED,
        false => StatusCode::OK,
    };
    // The last thing that can say no. The long way says how.
    if !visit_counts(state, peer, request) {
        return None;
    }
    let mut headers = cache.heads.get((host, coding, status), &info, || {
        let editor = crate::http::origin_host(&state.origin).unwrap_or_default();
        let file = state.public_dir.join(rel).join("index.html");
        let at = (state.public_dir.as_path(), file.as_path(), editor);
        let (mut res, _) = serve::head(info.as_deref(), at, asked, (&known, coding), false);
        if status == StatusCode::OK {
            serve::of_type(&mut res, at.1, coding);
            let headers = res.headers_mut();
            headers.insert(header::CONTENT_LENGTH, 0.into());
        }
        add_headers(res.headers_mut(), path);
        if status == StatusCode::NOT_MODIFIED {
            // The router says so of every answer without a body.
            res.headers_mut().insert(header::CONTENT_LENGTH, 0.into());
        }
        std::mem::take(res.headers_mut())
    });
    headers.insert(header::ETAG, tag);
    let body = match status == StatusCode::OK {
        true => {
            headers.insert(header::CONTENT_LENGTH, body.len().into());
            body.into()
        }
        false => Body::empty(),
    };
    let mut res = Response::new(body);
    *res.status_mut() = status;
    *res.headers_mut() = headers;
    cache.names.heard(uri, asked);
    log_answer(request.method(), path, status, began);
    Some(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_head_that_is_kept_does_not_hold_what_was_read_with_its_name() {
        let read = axum::body::Bytes::from(b"north.studio and all that came with it".to_vec());
        let host = HeaderValue::from_maybe_shared(read.slice(..12)).unwrap();
        let heads = Heads::default();
        for _ in 0..2 {
            heads.get((&host, None, StatusCode::OK), &None, HeaderMap::new);
        }
        assert_eq!(heads.0.lock().unwrap().len(), 1);
        drop(host);
        assert!(read.is_unique());
    }

    #[test]
    fn only_an_address_that_reads_like_its_folder_is_taken() {
        let at = |path| folder(path).map(|(rel, written)| (rel, written == Written::Slash));
        assert_eq!(at("/"), Some(("", true)));
        assert_eq!(at("/about/"), Some(("about", true)));
        assert_eq!(at("/blog/a-1_b"), Some(("blog/a-1_b", false)));
        let long = format!("/{}/", "a".repeat(LONGEST));
        for path in [
            "",
            "about/",
            "//",
            "//a/",
            "/a//",
            "/a//b/",
            "/About/",
            "/a.html",
            "/../a/",
            "/./",
            "/a%20b/",
            "/caf\u{e9}/",
            "/a\\b/",
            "/a/.b/",
            "*",
            &long,
        ] {
            assert_eq!(at(path), None, "{path}");
        }
    }
}
