//! What a request may use up, and which one is turned away before it does.
//!
//! [`decide`] is the only place that knows both. A website can make the
//! browser of its visitor send requests here: pictures, frames, forms, links.
//! Two rules keep it from using up what that visitor, and everybody else at
//! the same address, needs to work:
//!
//! 1. What the editor budget would pay for is refused when another website
//!    caused it, or when it comes under a name this editor is not set up for.
//!    That includes every address nobody serves or knows yet.
//! 2. Budgets are kept apart by [`Source`]. So what other websites may load,
//!    such as a picture or a form, is never paid by the visitor's own share.
//!
//! What stands beside the editor and the published site is named here too: the
//! addresses AI apps call ([`connect`]) and the drafts behind a preview link
//! ([`share`]). Both open by a link and by nothing else another website has.

use super::security::{cookie_named, host_allowed, origin_host_matches, token_bytes, CSRF_COOKIE};
use crate::{connect, share};
use axum::http::{header, HeaderMap, Method, Uri};

/// Who made the browser send a request. Browsers say so, and no page can
/// change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    /// One of our own pages, or a person who typed the address.
    Here,
    /// Somebody followed a link on another website, or sent a form there.
    /// They see where that goes. It is also the way back from an identity
    /// provider.
    Link,
    /// Another website did, without its visitor seeing it.
    Elsewhere,
    /// Nobody says. A program, or an old browser that was not here before.
    Unsaid,
}

/// Which budget a request spends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Budget {
    /// Published pages, media and hosted forms: many visitors can share one
    /// address, and a page is many requests.
    Site,
    /// Editor scripts and styles. A cold load fetches many chunks, which must
    /// not use up the budget for saving edits or checking the session.
    Assets,
    /// Answers to hosted forms.
    Forms,
    /// Page views and Web Vitals. Losing some is better than losing an answer
    /// to a form.
    Views,
    /// The public content API, which counts in its own guard.
    Public,
    /// Programs with a key. Who has none is counted once more at the door, and
    /// each key has its own limits.
    Keys,
    /// Editor pages, sign-in, every other API call, and whatever is new.
    Editor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Costs next to nothing and must always answer.
    Free,
    Count(Budget),
    /// Another website caused it, and nothing here is meant for that.
    Foreign,
    /// Not the name this editor is set up for.
    Misdirected,
    /// Not that name either, but the published site can have a page there. It
    /// answers in place of everything else.
    SiteOnly,
}

const CALLBACK: &str = "/api/auth/sso/callback";

pub(super) fn source(headers: &HeaderMap, own_origin: &str) -> Source {
    let says = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    // Fetched ahead, before anybody asked for it. For a page that another
    // website names, some browsers say `none` here, as for a typed address.
    let ahead = ["sec-purpose", "purpose"]
        .iter()
        .any(|name| says(name).is_some_and(|v| v.contains("prefetch")));
    match says("sec-fetch-site") {
        Some("same-origin") => return Source::Here,
        Some("none") if !ahead => return Source::Here,
        Some("none" | "cross-site" | "same-site") => {
            let opened = says("sec-fetch-mode") == Some("navigate")
                && says("sec-fetch-dest") == Some("document");
            return if opened && !ahead {
                Source::Link
            } else {
                Source::Elsewhere
            };
        }
        _ => {}
    }
    // An older browser. It names the origin of whatever could change
    // something, and keeps our cookie from what other websites load.
    if let Some(origin) = headers.get(header::ORIGIN) {
        let own = origin.to_str().is_ok_and(|origin| {
            origin.eq_ignore_ascii_case(own_origin)
                || says("host").is_some_and(|host| origin_host_matches(origin, host))
        });
        return if own { Source::Here } else { Source::Elsewhere };
    }
    if has_our_cookie(headers) {
        Source::Here
    } else {
        Source::Unsaid
    }
}

pub(super) fn decide(
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    source: Source,
    own_origin: &str,
) -> Verdict {
    let path = uri.path();
    if path == "/healthz" {
        return Verdict::Free;
    }
    if crate::manage::is_path(path) || crate::brand::is_path(path) {
        // It knows nobody by a cookie, so the name it is called by does not
        // matter. A page of another website has no business there.
        return match source {
            Source::Link | Source::Elsewhere => Verdict::Foreign,
            Source::Here | Source::Unsaid => Verdict::Count(Budget::Keys),
        };
    }
    if crate::api_rest::is_public_path(path) {
        return Verdict::Count(Budget::Public);
    }
    let reads = matches!(*method, Method::GET | Method::HEAD);
    let foreign = matches!(source, Source::Link | Source::Elsewhere);
    if path == "/metrics" && reads && !foreign {
        return Verdict::Free;
    }
    let budget = if reads && crate::editor_assets::is_asset(path) {
        // The canvas is a site of its own, and loads scripts and styles.
        Budget::Assets
    } else if reads && !private(path) && !for_apps(path) && path != "/metrics" {
        Budget::Site
    } else if *method == Method::POST && one_below(path, "/forms/") {
        Budget::Forms
    } else if matches!(*method, Method::POST | Method::OPTIONS) && one_below(path, "/metrics/") {
        Budget::Views
    } else {
        Budget::Editor
    };
    // Without this, a website whose DNS points at a local Gesso (DNS
    // rebinding) is "same origin" with it in a visitor's browser. The site has
    // names of its own, and what it needs under those is in other budgets.
    let ours = budget == Budget::Editor || private(path) || connect::is_path(path);
    if ours && !host_allowed(uri, headers, own_origin) {
        return if reads && connect::could_be_page(path) {
            Verdict::SiteOnly
        } else {
            Verdict::Misdirected
        };
    }
    let refused = match budget {
        Budget::Editor => match source {
            Source::Elsewhere => true,
            Source::Link => !(reads && page(path)),
            Source::Here | Source::Unsaid => false,
        },
        // The site may be on another host. The handler knows which one that is,
        // and what comes from elsewhere is counted apart. Nobody opens these.
        Budget::Views => source == Source::Link,
        // The page of a draft can take long to put together.
        Budget::Site if share::is_path(path) => source == Source::Elsewhere,
        Budget::Site | Budget::Assets | Budget::Forms | Budget::Public | Budget::Keys => false,
    };
    if refused {
        Verdict::Foreign
    } else {
        Verdict::Count(budget)
    }
}

/// What people see when they open it, apart from the published site. Of what
/// the editor budget pays for, only these can be linked to.
pub(super) fn page(path: &str) -> bool {
    path == "/editor"
        || path.starts_with("/editor/")
        || path == CALLBACK
        || path == "/metrics"
        // An app sends the browser here, to ask the person.
        || path == connect::AUTHORIZE
        // The same from another installation, to ask who the person is.
        || path == crate::installations::AUTHORIZE
}

/// Where AI apps read about this site, and begin. The other addresses they
/// call only take what is sent to them, so whoever reads one gets the page of
/// the site that is there.
fn for_apps(path: &str) -> bool {
    connect::is_path(path) && !connect::without_cookies(path)
}

/// The editor, its API and sign-in, and all there may be beside them.
fn private(path: &str) -> bool {
    ["/editor", "/api"].iter().any(|base| {
        path.strip_prefix(base)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// All of them are `SameSite=Lax`.
fn has_our_cookie(headers: &HeaderMap) -> bool {
    cookie_named(headers, CSRF_COOKIE)
        .and_then(token_bytes)
        .is_some()
        || headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|all| all.split(';'))
            .any(|one| one.trim_start().starts_with("__Host-gesso_"))
}

fn one_below(path: &str, base: &str) -> bool {
    path.strip_prefix(base)
        .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

#[cfg(test)]
#[path = "gate_tests.rs"]
pub(crate) mod tests;
