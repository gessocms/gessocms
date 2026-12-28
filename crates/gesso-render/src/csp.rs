//! Content-Security-Policy for one published site, worked out from what the
//! site contains. A site without embeds, outside images or analytics gets a
//! policy that allows none of them.

use crate::analytics::Sources;
use crate::embed::EmbedProvider;
use crate::ext::ExtensionRuntime;
use crate::html::{each_shown, Shown};
use crate::model::{FontCss, ImageAsset, PageMeta, RenderNode, RenderSite};
use crate::paths::plain_origin;
use crate::sanitize::{sanitize_url, UrlKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Stands for the `Host` a page is served on in [`SitePolicy::served`].
pub const HOST_PLACEHOLDER: &str = "{host}";

/// Where the first-party metrics script may report.
enum Reports<'a> {
    Nowhere,
    /// Scheme and host, or just a host, in front of `/metrics/<site>`.
    To(&'a str),
    /// The same, from a host that serves only this site.
    Away(&'a str),
}

/// What the content of one page loads from other hosts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outside {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    frames: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    images: bool,
    /// Embeds of code from other services: what `code:` stands before.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    code: BTreeSet<String>,
    /// Whether it has a form that Gesso receives.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub form: bool,
    /// Whether it has a search box, which works with a script.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub search: bool,
    /// Whether visitors can look for a location there, and may be asked where
    /// they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finds: Option<bool>,
}

impl Outside {
    /// `tree` has no bindings left.
    pub(crate) fn of(tree: &RenderNode) -> Self {
        let mut out = Self {
            form: crate::shell::has(tree, crate::RenderNodeKind::Form),
            search: crate::shell::has(tree, crate::RenderNodeKind::Search),
            finds: crate::local::finds(tree),
            ..Self::default()
        };
        each_shown(tree, &mut |shown| match shown {
            Shown::Embed(url) => match crate::code_embed_id(url) {
                Some(_) => out.code.extend([url.trim().to_owned()]),
                None => out.frame(crate::parse_embed(url).map(|e| e.provider)),
            },
            Shown::Rich(html) => out.frame(crate::rich_text_embeds(html)),
            Shown::Image(img) => out.images |= from_outside(img),
        });
        out
    }

    fn frame(&mut self, providers: impl IntoIterator<Item = EmbedProvider>) {
        let sources = providers.into_iter().flat_map(EmbedProvider::frame_sources);
        self.frames.extend(sources.map(|s| (*s).to_owned()));
    }
}

fn from_outside(img: &ImageAsset) -> bool {
    std::iter::once(&img.src)
        .chain(img.variants.iter().map(|v| &v.src))
        .filter_map(|src| sanitize_url(src, UrlKind::Resource))
        .any(|src| src.starts_with("//") || src.contains("://"))
}

/// What a site needs beyond the closed default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SitePolicy {
    frame: BTreeSet<String>,
    img: BTreeSet<String>,
    style: BTreeSet<String>,
    font: BTreeSet<String>,
    script: BTreeSet<String>,
    connect: BTreeSet<String>,
    form: BTreeSet<String>,
    /// Whether visitors choose between light and dark colours.
    modes: bool,
    /// Site ID when Gesso's own page-view script is on.
    metrics: Option<String>,
    /// Whether a page runs Gesso's own script for searching.
    search: bool,
    /// Whether a page runs Gesso's own script to find a location, and with the
    /// position of the visitor.
    finds: Option<bool>,
    /// In front of the files that it searches, besides the one of the main
    /// language.
    folders: Vec<String>,
    /// Public address of the site; empty while it is not known.
    origin: String,
    /// Scripts run from hosts that an owner named.
    outside: bool,
}

/// The embeds of code from other services that these pages show.
pub fn embeds_on<'a>(site: &'a RenderSite, pages: &[PageMeta]) -> Vec<&'a crate::CodeEmbed> {
    let shown: BTreeSet<&str> = (pages.iter())
        .flat_map(|page| page.outside.code.iter().map(String::as_str))
        .collect();
    shown
        .into_iter()
        .filter_map(|href| site.embed(href))
        .collect()
}

impl SitePolicy {
    /// `pages` are all pages of the site; the ones in `site` are not read, so
    /// that an incremental publish need not load them.
    pub fn for_site(site: &RenderSite, pages: &[PageMeta], ext: &ExtensionRuntime) -> Self {
        let mut p = Self {
            origin: url::Url::parse(&site.base_url)
                .ok()
                .and_then(|url| plain_origin(&url))
                .unwrap_or_default(),
            modes: crate::modes_script(&site.shell).is_some(),
            metrics: site.head.metrics.as_ref().map(|m| m.site.clone()),
            search: site.head.search.is_some() && pages.iter().any(|page| page.outside.search),
            finds: (site.head.finder.is_some())
                .then(|| pages.iter().filter_map(|page| page.outside.finds).max())
                .flatten(),
            folders: site
                .languages
                .iter()
                .skip(1)
                .map(|l| l.folder.clone())
                .collect(),
            ..Self::default()
        };
        for page in pages {
            p.frame.extend(page.outside.frames.iter().cloned());
        }
        let shown = embeds_on(site, pages);
        p.frame
            .extend(shown.iter().flat_map(|embed| embed.frame_sources()));
        // Image hosts redirect between their own domains, so one host is not
        // enough; any https image is.
        if pages.iter().any(|page| page.outside.images) {
            p.img.insert("https:".into());
        }
        p.webfont(site);
        for sources in (site.head.analytics.iter()).filter_map(crate::AnalyticsTag::sources) {
            p.scripts(sources);
        }
        let hosts = site.code.page_hosts();
        let head = site.head_html.as_deref();
        if let Some(head) = head.and_then(|raw| crate::check_head_html_with(raw, hosts)) {
            p.scripts(head.sources);
            if head.named {
                p.named(hosts);
            }
        }
        if let Some(origin) = crate::ext::contact_form_action(ext)
            .and_then(|action| url::Url::parse(&action).ok())
            .and_then(|url| plain_origin(&url))
        {
            p.form.insert(origin);
        }
        p
    }

    /// Everything on a page may reach the hosts that an owner named for it.
    fn named(&mut self, hosts: &[String]) {
        let all = [
            &mut self.script,
            &mut self.connect,
            &mut self.img,
            &mut self.style,
            &mut self.font,
            &mut self.frame,
            &mut self.form,
        ];
        for sources in all {
            sources.extend(hosts.iter().map(|host| format!("https://{host}")));
        }
        self.outside = true;
    }

    /// Whether scripts run that an owner let in by their host.
    #[must_use]
    pub fn runs_outside_code(&self) -> bool {
        self.outside
    }

    /// The same for a page that shows Cloudflare's bot check.
    #[must_use]
    pub fn with_bot_check(mut self) -> Self {
        let host = "https://challenges.cloudflare.com";
        for sources in [&mut self.script, &mut self.frame, &mut self.connect] {
            sources.insert(host.into());
        }
        self
    }

    /// The same for a copy whose forms are sent to `origin`.
    #[must_use]
    pub fn with_form_host(mut self, origin: &str) -> Self {
        self.form.insert(origin.to_owned());
        self
    }

    /// Policy for pages Gesso serves. May contain [`HOST_PLACEHOLDER`].
    pub fn served(&self) -> String {
        self.header(Reports::To(HOST_PLACEHOLDER))
    }

    /// Policy for a web server that serves the folder and passes
    /// `/metrics/*` on to Gesso.
    pub fn hosted(&self) -> String {
        self.header(Reports::To(&self.origin))
    }

    /// Policy for a static host. Nothing there can take page views, so the
    /// metrics script is left out of what is sent to it.
    pub fn exported(&self) -> String {
        self.header(Reports::Nowhere)
    }

    /// Policy for a static host whose pages report to Gesso at `origin`.
    pub fn counted_at(&self, origin: &str) -> String {
        self.header(Reports::Away(origin))
    }

    /// Policy for a draft shown to its editors: what the page loads, but
    /// nothing in it runs or sends anything.
    pub fn preview(&self) -> String {
        let mut out = String::from("default-src 'none'");
        directive(&mut out, "style-src", Some("'unsafe-inline'"), &self.style);
        directive(&mut out, "img-src", Some("'self' data:"), &self.img);
        directive(&mut out, "font-src", Some("'self'"), &self.font);
        // Without 'allow-same-origin' the browser would ask for images without
        // the session that may see files nobody has published.
        out.push_str("; media-src 'self'; frame-ancestors 'self'; sandbox allow-same-origin");
        out
    }

    /// The same for a draft that no person has read yet: nothing in it may ask
    /// another computer for anything, because the request itself would tell.
    pub fn unread_preview() -> String {
        let own = BTreeSet::from(["'self'".to_owned()]);
        Self {
            style: own,
            ..Self::default()
        }
        .preview()
    }

    /// Whether a page may ask where the visitor is, after a click.
    #[must_use]
    pub fn asks_position(&self) -> bool {
        self.finds == Some(true)
    }

    fn header(&self, reports: Reports) -> String {
        let site = match reports {
            Reports::Nowhere => None,
            Reports::To(_) | Reports::Away(_) => self.metrics.as_deref(),
        };
        let mut out = String::from("default-src 'self'");
        let own_script = (site.is_some() || self.search || self.modes || self.finds.is_some())
            .then_some("'self'");
        directive(&mut out, "script-src", own_script, &self.script);
        directive(&mut out, "style-src", Some("'unsafe-inline'"), &self.style);
        directive(&mut out, "img-src", Some("'self' data:"), &self.img);
        directive(&mut out, "font-src", Some("'self'"), &self.font);
        // Someone else's script runs on this origin, which may also be the
        // editor's. Without 'self' it cannot call Gesso's own endpoints.
        let away = match reports {
            Reports::Away(origin) => site.map(|site| format!("{origin}/metrics/{site}")),
            _ => None,
        };
        if self.script.is_empty() {
            let own = away.map_or("'self'".to_owned(), |away| format!("'self' {away}"));
            directive(&mut out, "connect-src", Some(&own), &self.connect);
        } else {
            let own = match reports {
                Reports::To(origin) if !origin.is_empty() => {
                    let reports = site.map(|site| format!("{origin}/metrics/{site}"));
                    let folders = self.folders.iter().map(|folder| format!("{folder}/"));
                    let index = std::iter::once(String::new()).chain(folders);
                    let index = index.filter(|_| self.search);
                    let index =
                        index.map(|folder| format!("{origin}/{folder}{}", crate::LOOKUP_FILE));
                    // The files that the list names.
                    let named = self.search.then(|| format!("{origin}/media/gesso/"));
                    let index = index.chain(named);
                    let all = self
                        .finds
                        .map(|_| format!("{origin}/{}", crate::local::FINDER_FILE));
                    let own: Vec<String> = reports.into_iter().chain(index).chain(all).collect();
                    (!own.is_empty()).then(|| own.join(" "))
                }
                // On a host that serves nothing but this site.
                _ => {
                    let index = (self.search || self.finds.is_some()).then(|| "'self'".to_owned());
                    let own: Vec<String> = away.into_iter().chain(index).collect();
                    (!own.is_empty()).then(|| own.join(" "))
                }
            };
            directive(&mut out, "connect-src", own.as_deref(), &self.connect);
        }
        directive(&mut out, "frame-src", None, &self.frame);
        out.push_str("; worker-src 'none'; object-src 'none'; base-uri 'self'");
        directive(&mut out, "form-action", Some("'self'"), &self.form);
        out.push_str("; frame-ancestors 'none'");
        out
    }

    fn webfont(&mut self, site: &RenderSite) {
        if let Some(font) = &site.head.font {
            if matches!(font.css, FontCss::File(_)) {
                self.style.insert("'self'".into());
            }
            return;
        }
        if let Some(host) = site.webfont_href.as_deref().and_then(crate::webfont_host) {
            self.style
                .extend(host.styles.iter().map(|h| format!("https://{h}")));
            self.font
                .insert(format!("https://{}", host.files.unwrap_or(host.host)));
        }
    }

    fn scripts(&mut self, sources: Sources) {
        self.script.extend(sources.script);
        self.connect.extend(sources.connect);
        self.img.extend(sources.img);
    }
}

fn directive(out: &mut String, name: &str, own: Option<&str>, more: &BTreeSet<String>) {
    out.push_str("; ");
    out.push_str(name);
    if own.is_none() && more.is_empty() {
        out.push_str(" 'none'");
        return;
    }
    for source in own.into_iter().chain(more.iter().map(String::as_str)) {
        out.push(' ');
        out.push_str(source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::tests::sample;
    use crate::{
        AnalyticsProvider, Collection, CollectionItem, FieldValue, FontAsset, MetricsTag,
        RenderNodeKind, RenderPage,
    };
    use serde_json::json;
    use std::collections::BTreeMap;

    const CLOSED: &str = "default-src 'self'; script-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; frame-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

    fn site(node: RenderNode) -> RenderSite {
        RenderSite::single(RenderPage::new("p", "", "Home", node))
    }

    fn plain() -> RenderSite {
        site(RenderNode::new("t", RenderNodeKind::Text).with_text("Hi"))
    }

    fn policy_of(site: &RenderSite, ext: &ExtensionRuntime) -> SitePolicy {
        let pages: Vec<PageMeta> = site.pages.iter().map(|p| PageMeta::of(site, p)).collect();
        SitePolicy::for_site(site, &pages, ext)
    }

    fn served(site: &RenderSite) -> String {
        policy_of(site, &ExtensionRuntime::empty()).served()
    }

    fn sources<'a>(policy: &'a str, name: &str) -> Vec<&'a str> {
        policy
            .split("; ")
            .find_map(|d| d.strip_prefix(name)?.strip_prefix(' '))
            .unwrap_or_else(|| panic!("{name} missing in {policy}"))
            .split(' ')
            .collect()
    }

    /// Enough of CSP matching for the exact-host sources used here.
    fn allows(sources: &[&str], url: &str) -> bool {
        let url = url::Url::parse(url).unwrap();
        sources.iter().any(|source| {
            let Some(rest) = source.strip_prefix("https://") else {
                return *source == "https:" && url.scheme() == "https";
            };
            let (host, path) = rest
                .split_once('/')
                .map_or((rest, None), |(h, p)| (h, Some(format!("/{p}"))));
            let host_ok = match host.strip_prefix("*.") {
                Some(parent) => url
                    .host_str()
                    .unwrap()
                    .strip_suffix(parent)
                    .is_some_and(|sub| sub.ends_with('.')),
                None => url.host_str() == Some(host),
            };
            let path_ok = path.is_none_or(|p| {
                if p.ends_with('/') {
                    url.path().starts_with(&p)
                } else {
                    url.path() == p
                }
            });
            url.scheme() == "https" && host_ok && path_ok
        })
    }

    #[test]
    fn a_plain_site_allows_nothing_from_outside() {
        assert_eq!(served(&plain()), CLOSED);
    }

    #[test]
    fn the_bot_check_opens_only_its_own_host() {
        let policy = policy_of(&plain(), &ExtensionRuntime::empty()).with_bot_check();
        let policy = policy.served();
        for name in ["script-src", "frame-src", "connect-src"] {
            assert_eq!(
                sources(&policy, name),
                ["https://challenges.cloudflare.com"]
            );
        }
        assert!(policy.ends_with("form-action 'self'; frame-ancestors 'none'"));
        assert!(policy.starts_with("default-src 'self'; ") && !policy.contains("https:;"));
    }

    #[test]
    fn every_embed_the_block_writes_is_allowed_and_nothing_else_is() {
        let urls = [
            ("https://youtu.be/dQw4w9WgXcQ", EmbedProvider::YouTube),
            ("https://vimeo.com/123456789", EmbedProvider::Vimeo),
            (
                "https://www.google.com/maps/embed?pb=!1m18!1m12ok",
                EmbedProvider::GoogleMaps,
            ),
            (
                "https://maps.google.com/maps?q=Lisbon&output=embed",
                EmbedProvider::GoogleMaps,
            ),
            ("https://calendly.com/maya/intro", EmbedProvider::Calendly),
        ];
        for provider in EmbedProvider::ALL {
            assert!(urls.iter().any(|(_, p)| *p == provider), "{provider:?}");
        }
        for (url, provider) in urls {
            let embed = crate::parse_embed(url).unwrap();
            assert_eq!(embed.provider, provider);
            let nested = RenderNode::new("s", RenderNodeKind::Section)
                .with_child(RenderNode::new("e", RenderNodeKind::Embed).with_href(url));
            let policy = served(&site(nested));
            let frames = sources(&policy, "frame-src");
            assert!(allows(&frames, &embed.src), "{} in {policy}", embed.src);
            assert_eq!(frames, provider.frame_sources());
            assert!(!allows(&frames, "https://www.google.com/search?q=x"));
            assert_eq!(sources(&policy, "script-src"), ["'none'"]);
        }
        let refused = RenderNode::new("e", RenderNodeKind::Embed).with_href("https://evil.test/x");
        assert_eq!(served(&site(refused)), CLOSED);
    }

    #[test]
    fn every_analytics_provider_can_load_and_report() {
        // Script address, then where the provider's script sends its events.
        let reports = |p| match p {
            AnalyticsProvider::Plausible => "https://plausible.io/api/event",
            AnalyticsProvider::Fathom => "https://cdn.usefathom.com/",
            AnalyticsProvider::Umami => "https://gateway.umami.is/api/send",
            AnalyticsProvider::Goatcounter => "https://north.goatcounter.com/count",
            AnalyticsProvider::SimpleAnalytics => "https://queue.simpleanalyticscdn.com/simple.gif",
            AnalyticsProvider::Google => "https://region1.google-analytics.com/g/collect",
            AnalyticsProvider::Cloudflare => "https://cloudflareinsights.com/cdn-cgi/rum",
        };
        for provider in AnalyticsProvider::ALL {
            let tag = sample(provider);
            let html = tag.html().unwrap();
            let src = html
                .split("src=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap();
            let mut site = plain();
            site.head.analytics = vec![tag];
            let policy = served(&site);
            assert!(allows(&sources(&policy, "script-src"), src), "{policy}");
            let connect = sources(&policy, "connect-src");
            assert!(allows(&connect, reports(provider)), "{policy}");
            assert!(!connect.contains(&"'self'"), "{policy}");
            assert!(!policy.contains("script-src 'self'"));
            assert!(!policy.contains("'unsafe-eval'"));
            assert_eq!(
                html.contains("<script>"),
                policy.contains("'sha256-"),
                "inline code is allowed by hash only"
            );
        }
    }

    #[test]
    fn the_inline_hash_matches_the_published_code() {
        use base64::Engine;
        use sha2::Digest;
        let mut site = plain();
        site.head.analytics = vec![sample(AnalyticsProvider::Google)];
        let html = site.head.analytics[0].html().unwrap();
        let code = html
            .strip_prefix("<script>")
            .and_then(|s| s.split("</script>").next())
            .unwrap();
        let hash =
            base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(code.as_bytes()));
        assert!(served(&site).contains(&format!("'sha256-{hash}'")));
    }

    #[test]
    fn head_html_scripts_open_only_their_own_provider() {
        let mut site = plain();
        site.head_html = Some(
            r#"<script src="https://cdn.usefathom.com/script.js" data-site="ABCDEFGH"></script><script src="https://evil.test/x.js"></script>"#
                .into(),
        );
        let policy = served(&site);
        assert_eq!(
            sources(&policy, "script-src"),
            ["https://cdn.usefathom.com"]
        );
        assert!(!policy.contains("evil.test"));
    }

    #[test]
    fn outside_images_need_https_and_media_does_not() {
        let image = |src: &str| {
            site(RenderNode::new("i", RenderNodeKind::Image).with_image(ImageAsset::new(src, "")))
        };
        assert_eq!(served(&image("/media/hero.jpg")), CLOSED);
        let policy = served(&image("https://images.example.net/a.jpg"));
        assert_eq!(sources(&policy, "img-src"), ["'self'", "data:", "https:"]);

        let cover = RenderNode::new("i", RenderNodeKind::Image).with_bind("cover");
        let far = ImageAsset::new("https://images.example.net/a.jpg", "");
        let policy = served(&listed(cover, "cover", FieldValue::Image(far)));
        assert!(policy.contains("data: https:"));
    }

    /// A page with a list of the collection `posts`, which holds three items
    /// and has `value` in the second.
    fn listed(child: RenderNode, field: &str, value: FieldValue) -> RenderSite {
        let list = RenderNode::new("l", RenderNodeKind::CollectionList)
            .with_collection("posts")
            .with_child(child);
        let mut site = site(list);
        let mut values = [None, Some(value), None].into_iter();
        site.collections = vec![Collection {
            slug: "posts".into(),
            items: ["a", "b", "c"]
                .map(|slug| CollectionItem {
                    id: slug.into(),
                    slug: slug.into(),
                    data: (values.next().flatten().into_iter())
                        .map(|value| (field.to_owned(), value))
                        .collect(),
                    ..CollectionItem::default()
                })
                .to_vec(),
            ..Collection::default()
        }];
        site
    }

    #[test]
    fn embeds_in_rich_text_are_allowed_where_a_page_shows_them() {
        const FILM: &str = "<p>Watch</p><figure data-embed=\"https://youtu.be/dQw4w9WgXcQ\"><figcaption>Film</figcaption></figure>";
        let body = || RenderNode::new("t", RenderNodeKind::Text);
        let frames = |site: &RenderSite| {
            // Frames and their styles come together or not at all.
            let html = crate::render_page(site, &site.pages[0], &crate::RenderOptions::default())
                .unwrap()
                .html;
            let policy = served(site);
            let open = policy != CLOSED;
            assert_eq!(html.contains("<iframe"), open, "{policy}\n{html}");
            assert_eq!(html.contains(":where(.gesso-embed)"), open);
            open.then(|| sources(&policy, "frame-src").join(" "))
        };
        let youtube = Some("https://www.youtube-nocookie.com".to_owned());
        assert_eq!(frames(&site(body().with_rich(FILM))), youtube);
        assert_eq!(frames(&site(body().with_text(FILM))), None, "plain text");

        let film = || FieldValue::RichText(FILM.into());
        let mut shown = listed(body().with_bind("body"), "body", film());
        assert_eq!(frames(&shown), youtube);
        let limit = |site: &mut RenderSite, n| {
            let binding = site.pages[0].tree.binding.as_mut().unwrap();
            binding.list.as_mut().unwrap().limit = Some(n);
        };
        limit(&mut shown, 1);
        assert_eq!(frames(&shown), None, "the list ends before the film");
        limit(&mut shown, 2);
        assert_eq!(frames(&shown), youtube);

        // The item has a film, but no page shows that field.
        let other = listed(body().with_bind("title"), "body", film());
        assert_eq!(frames(&other), None);
        // The placeholder is not shown when an item has no value.
        let placeholder = body().with_bind("nothing").with_rich(FILM);
        assert_eq!(frames(&listed(placeholder, "body", film())), None);
        // A list inside a list is not rendered.
        let inner = listed(body().with_bind("body"), "body", film());
        let tree = inner.pages[0].tree.clone();
        assert_eq!(frames(&listed(tree, "body", film())), None);
        let refused = FILM.replace("youtu.be", "evil.test");
        assert_eq!(frames(&site(body().with_rich(refused))), None);
    }

    #[test]
    fn linked_fonts_open_their_hosts_and_hosted_fonts_open_none() {
        for (href, style, font) in [
            (
                "https://fonts.googleapis.com/css2?family=Newsreader",
                vec!["'unsafe-inline'", "https://fonts.googleapis.com"],
                "https://fonts.gstatic.com",
            ),
            (
                "https://fonts.bunny.net/css?family=inter",
                vec!["'unsafe-inline'", "https://fonts.bunny.net"],
                "https://fonts.bunny.net",
            ),
            (
                "https://api.fontshare.com/v2/css?f[]=satoshi@400",
                vec!["'unsafe-inline'", "https://api.fontshare.com"],
                "https://cdn.fontshare.com",
            ),
            (
                "https://use.typekit.net/abc1def.css",
                vec![
                    "'unsafe-inline'",
                    "https://p.typekit.net",
                    "https://use.typekit.net",
                ],
                "https://use.typekit.net",
            ),
        ] {
            let mut site = plain();
            site.webfont_href = Some(href.into());
            let policy = served(&site);
            assert_eq!(sources(&policy, "style-src"), style);
            assert_eq!(sources(&policy, "font-src"), ["'self'", font]);
        }
        let mut site = plain();
        site.head.font = Some(FontAsset {
            css: FontCss::Inline("@font-face{}".into()),
            preload: None,
        });
        assert_eq!(served(&site), CLOSED);
        site.head.font = Some(FontAsset {
            css: FontCss::File("/media/fonts/a.css".into()),
            preload: None,
        });
        assert_eq!(
            sources(&served(&site), "style-src"),
            ["'unsafe-inline'", "'self'"]
        );
    }

    #[test]
    fn a_draft_loads_its_look_but_runs_nothing() {
        let mut site = plain();
        site.head.font = Some(FontAsset {
            css: FontCss::File("/media/fonts/a.css".into()),
            preload: None,
        });
        site.head.metrics = Some(MetricsTag {
            src: "/media/gesso/metrics-ab.js".into(),
            site: "s1".into(),
        });
        let policy = SitePolicy::for_site(&site, &[], &ExtensionRuntime::empty()).preview();
        assert_eq!(sources(&policy, "default-src"), ["'none'"]);
        assert_eq!(sources(&policy, "style-src"), ["'unsafe-inline'", "'self'"]);
        assert!(policy.contains("; sandbox allow-same-origin"));
        for never in ["script-src", "connect-src", "form-action", "frame-src"] {
            assert!(!policy.contains(never), "{never}: {policy}");
        }
    }

    #[test]
    fn a_draft_that_nobody_has_read_asks_no_other_computer() {
        let policy = SitePolicy::unread_preview();
        assert_eq!(sources(&policy, "default-src"), ["'none'"]);
        assert_eq!(sources(&policy, "img-src"), ["'self'", "data:"]);
        assert!(!policy.contains("http"), "{policy}");
    }

    #[test]
    fn metrics_may_reach_only_their_own_endpoint_beside_other_scripts() {
        let mut site = plain();
        site.head.metrics = Some(MetricsTag {
            src: "/media/gesso/metrics-ab.js".into(),
            site: "s1".into(),
        });
        let alone = served(&site);
        assert_eq!(sources(&alone, "script-src"), ["'self'"]);
        assert_eq!(sources(&alone, "connect-src"), ["'self'"]);

        site.head.analytics = vec![sample(AnalyticsProvider::Plausible)];
        let policy = policy_of(&site, &ExtensionRuntime::empty());
        assert_eq!(
            sources(&policy.served(), "connect-src"),
            ["{host}/metrics/s1", "https://plausible.io"]
        );
        assert_eq!(
            sources(&policy.hosted(), "connect-src"),
            ["https://example.com/metrics/s1", "https://plausible.io"]
        );
        let exported = policy.exported();
        assert_eq!(sources(&exported, "script-src"), ["https://plausible.io"]);
        assert_eq!(sources(&exported, "connect-src"), ["https://plausible.io"]);
    }

    /// Everything that puts a script into a published page, by its name on the
    /// screens. `run/hosts.md` in the docs says so to people.
    const SCRIPTS: [&str; 6] = [
        "Search",
        "Find a location",
        "Light and dark",
        "Count visits",
        "Count with another service",
        "Scripts of other services",
    ];

    /// Where the code writes one, and what the docs say about it.
    #[test]
    fn the_docs_name_everything_that_brings_a_script() {
        let root = env!("CARGO_MANIFEST_DIR");
        let page = format!("{root}/../../docs-site/content/run/hosts.md");
        let page = std::fs::read_to_string(page).unwrap();
        let (_, list) = page.split_once("A published page has no script").unwrap();
        let named = list.lines().filter_map(|line| line.strip_prefix("- **"));
        let named: Vec<&str> = named
            .filter_map(|line| Some(line.split_once("**")?.0))
            .take(SCRIPTS.len())
            .collect();
        assert_eq!(named, SCRIPTS);

        let mut places = Vec::new();
        for file in std::fs::read_dir(format!("{root}/src")).unwrap() {
            let file = file.unwrap().path();
            let Ok(code) = std::fs::read_to_string(&file) else {
                continue;
            };
            let code = code.split("#[cfg(test)]").next().unwrap();
            let code: String = code
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            let data = code.matches("<script type=\\\"application/ld+json").count();
            let found = code.matches("<script").count() - data;
            if found > 0 {
                let name = file.file_name().unwrap().to_string_lossy();
                places.push(format!("{name} {found}"));
            }
        }
        places.sort();
        // Two services and the visits; the finder and the search; the code for the
        // head, with the scripts of other services; and light and dark. A new place
        // needs a line in the docs.
        assert_eq!(
            places,
            ["analytics.rs 3", "blocks.rs 2", "head.rs 2", "html.rs 1"]
        );
    }

    #[test]
    fn a_contact_form_opens_only_its_own_origin() {
        let rt = ExtensionRuntime::load([(
            "contact-form",
            &json!({ "action": "https://forms.example.net/f/abc" }),
        )]);
        let policy = policy_of(&plain(), &rt).served();
        assert_eq!(
            sources(&policy, "form-action"),
            ["'self'", "https://forms.example.net"]
        );
        let off = ExtensionRuntime::load([("contact-form", &json!({ "action": "" }))]);
        assert_eq!(policy_of(&plain(), &off).served(), CLOSED);
    }

    #[test]
    fn an_address_cannot_add_to_the_policy() {
        let mut site = plain();
        site.head.metrics = Some(MetricsTag {
            src: "/media/gesso/metrics-ab.js".into(),
            site: "s1".into(),
        });
        site.head.analytics = vec![sample(AnalyticsProvider::Plausible)];
        for base in ["https://a.test;script-src", "https://*.test", ""] {
            site.base_url = base.into();
            let policy = policy_of(&site, &ExtensionRuntime::empty()).hosted();
            assert_eq!(sources(&policy, "connect-src"), ["https://plausible.io"]);
            assert_eq!(policy.matches("script-src").count(), 1, "{policy}");
        }
        site.base_url = "https://[2001:db8::1]:8443".into();
        let policy = policy_of(&site, &ExtensionRuntime::empty()).hosted();
        assert!(policy.contains("connect-src https://[2001:db8::1]:8443/metrics/s1 "));

        for action in ["https://*/f", "https://a.test;x/f", "https://a.test,b/f"] {
            let rt = ExtensionRuntime {
                enabled: BTreeMap::from([("contact-form".into(), json!({ "action": action }))]),
                ..ExtensionRuntime::empty()
            };
            assert_eq!(policy_of(&plain(), &rt).served(), CLOSED, "{action}");
        }
    }

    #[test]
    fn everything_at_once_still_fits_a_headers_file_line() {
        let mut site = plain();
        site.webfont_href = Some("https://use.typekit.net/abc1def.css".into());
        site.head.analytics = AnalyticsProvider::ALL.map(sample).to_vec();
        site.pages[0].tree = RenderNode::new("s", RenderNodeKind::Section).with_children(vec![
            RenderNode::new("a", RenderNodeKind::Embed).with_href("https://youtu.be/dQw4w9WgXcQ"),
            RenderNode::new("b", RenderNodeKind::Embed).with_href("https://vimeo.com/123456789"),
            RenderNode::new("c", RenderNodeKind::Embed)
                .with_href("https://www.google.com/maps/embed?pb=!1m18!1m12ok"),
            RenderNode::new("d", RenderNodeKind::Embed)
                .with_href("https://calendly.com/maya/intro"),
        ]);
        let policy = policy_of(&site, &ExtensionRuntime::empty()).hosted();
        // Cloudflare Pages drops lines over 2,000 characters.
        assert!(policy.len() < 1900, "{}", policy.len());
    }
}
