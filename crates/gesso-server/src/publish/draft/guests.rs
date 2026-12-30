//! A draft for somebody without an account, see [`crate::share`]. Its links
//! lead to the drafts that person may see, and everything else opens apart.

use super::*;

/// A finished page, and what the browser may do with it.
pub(crate) struct Shown {
    pub html: String,
    pub policy: String,
}

/// Page `number` of the draft of `target`. `whole` puts every other draft of
/// the site around it, otherwise it is what is live. The pages of the site are
/// at `root`. `None` when there is no such page.
pub(crate) async fn shown(
    state: &AppState,
    target: &Target,
    whole: bool,
    number: u32,
    root: String,
) -> Res<Option<Shown>> {
    let around = match whole {
        true => Around::Drafts,
        false => Around::Live,
    };
    let mut draft = Draft::within(
        state,
        &Reach::Everywhere,
        target,
        None,
        Of::Draft,
        around,
        number,
    )
    .await?;
    let filled = draft.filled.take();
    let Some(filled) = filled.filter(|filled| number <= filled.pages.max(1)) else {
        return Ok(None);
    };
    let closed = is_unread(state, target).await?;
    let shown = blocking(move || {
        let html = draft.site.html(&filled.page)?;
        draft.site.texts.check()?;
        let at = draft.path.as_deref().unwrap_or_default();
        let (html, policy) = match closed {
            true => (
                gesso_render::closed(&html),
                gesso_render::SitePolicy::unread_preview(),
            ),
            false => {
                let policy = draft.site.preview_policy(&filled.page);
                (html, policy)
            }
        };
        Ok(Some(Shown {
            html: lead(&html, &draft.site.render.base_url, at, &root),
            // A link to somewhere else opens in a tab of its own, and that page
            // has to work there.
            policy: format!("{policy} allow-popups allow-popups-to-escape-sandbox"),
        }))
    })
    .await
    .map_err(broken)?;
    Ok(shown)
}

/// Send the links of a page to the drafts below `root`, and every other one to
/// a new tab.
fn lead(html: &str, base_url: &str, at: &str, root: &str) -> String {
    let mut out = String::with_capacity(html.len() + html.len() / 16);
    let mut done = 0;
    for (start, _) in html.match_indices("<a ") {
        let Some(length) = html[start..].find('>') else {
            break;
        };
        let tag = &html[start..start + length];
        let Some(from) = tag.find(" href=\"").map(|at| at + " href=\"".len()) else {
            continue;
        };
        let Some(href) = tag[from..].split('"').next() else {
            continue;
        };
        match goal(href, base_url, at) {
            Goal::Here => continue,
            Goal::Draft(path) => {
                out.push_str(&html[done..start + from]);
                out.push_str(root);
                out.push_str(&path);
            }
            Goal::Apart => {
                out.push_str(&html[done..start + "<a".len()]);
                if !tag.contains(" target=") {
                    out.push_str(" target=\"_blank\"");
                }
                if !tag.contains(" rel=") {
                    out.push_str(" rel=\"noopener\"");
                }
                out.push_str(&html[start + "<a".len()..start + from + href.len()]);
            }
        }
        done = start + from + href.len();
    }
    out.push_str(&html[done..]);
    out
}

/// Where a link of a draft leads.
#[derive(Debug, PartialEq, Eq)]
enum Goal {
    /// The same page, mail or a telephone.
    Here,
    /// Another page of the site, with everything behind its path.
    Draft(String),
    Apart,
}

fn goal(href: &str, base_url: &str, at: &str) -> Goal {
    let path_ends = href.find(['?', '#']).unwrap_or(href.len());
    let (path, rest) = href.split_at(path_ends);
    if site_path(href, base_url).is_some() {
        let path = path.strip_prefix(base_url).unwrap_or(path);
        let path = path.trim_matches('/');
        let slash = if path.is_empty() { "" } else { "/" };
        return Goal::Draft(format!("/{path}{slash}{rest}"));
    }
    if let Some(path) = relative_path(href, at) {
        return Goal::Draft(format!("/{path}/{rest}"));
    }
    let scheme = path.split_once(':').map(|(scheme, _)| scheme);
    match scheme.unwrap_or_default() {
        "" if path.is_empty() => Goal::Here,
        "" | "http" | "https" => Goal::Apart,
        _ => Goal::Here,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_stay_among_the_drafts_or_open_apart() {
        let base = "https://studio.test";
        let to = |href| goal(href, base, "blog/first");
        let draft = |path: &str| Goal::Draft(path.to_owned());
        assert_eq!(to("/"), draft("/"));
        assert_eq!(to("/about/"), draft("/about/"));
        assert_eq!(to("/about"), draft("/about/"));
        assert_eq!(to("/blog/page/2/#list"), draft("/blog/page/2/#list"));
        assert_eq!(to("https://studio.test/about/?a=1"), draft("/about/?a=1"));
        assert_eq!(to("../second/"), draft("/blog/second/"));
        for here in ["#top", "", "mailto:a@b.test", "tel:1"] {
            assert_eq!(to(here), Goal::Here, "{here}");
        }
        let apart = [
            "https://other.test/about/",
            "https://studio.test.evil.test/",
            "//cdn.test/x",
            "/media/a.pdf",
            "/blog/feed.xml",
        ];
        for href in apart {
            assert_eq!(to(href), Goal::Apart, "{href}");
        }
    }

    #[test]
    fn a_page_is_only_changed_where_its_links_are() {
        let page = "<p>&lt;a <a class=\"x\" href=\"/about/\">Über</a> \
                    <a href=\"https://o.test\" rel=\"me\">o</a> <a id=\"y\">z</a><a href=\"#a\">a</a>";
        assert_eq!(
            lead(page, "", "", "/_preview/T/_page"),
            "<p>&lt;a <a class=\"x\" href=\"/_preview/T/_page/about/\">Über</a> \
             <a target=\"_blank\" href=\"https://o.test\" rel=\"me\">o</a> \
             <a id=\"y\">z</a><a href=\"#a\">a</a>"
        );
    }
}
