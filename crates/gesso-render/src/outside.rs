//! Code from other services that an owner allowed, with the hosts it may reach.
//!
//! There are two ways, and nothing of either until an owner makes it:
//! - An **embed** stands where an editor puts it. Pasted HTML is a file of its
//!   own in a frame without the rights of the site: it cannot read the page
//!   around it, its cookies or its storage, and reaches only the hosts that
//!   were named with it. A page of another service is framed at its own
//!   address, which keeps the two apart as well.
//! - A **script of the pages** is one in the head code. It can do what the page
//!   can, so its host has to be on a list of its own.

use crate::analytics::domain;
use crate::escape::{escape_attr_into, escape_text_into};
use crate::paths::plain_origin;
use crate::sanitize::{sanitize_url, UrlKind};
use serde::{Deserialize, Serialize};

/// Most embeds a site may have.
pub const MAX_CODE_EMBEDS: usize = 20;
/// Most hosts, for one embed and for the scripts of the pages.
pub const MAX_CODE_HOSTS: usize = 20;
/// Most bytes of pasted HTML in one embed.
pub const MAX_CODE_HTML: usize = 16 * 1024;
const MAX_NAME: usize = 60;
const HEIGHTS: std::ops::RangeInclusive<u16> = 40..=4000;

/// In front of the id of an embed, where a block has its address.
pub const CODE_SCHEME: &str = "code:";
/// Where the files of pasted embeds are, in the published folder.
pub const CODE_FOLDER: &str = "embeds";

/// What pasted code may do. It has no origin, so it is nobody's page.
const ALONE: &str = "allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox";
/// A page of another service keeps its own origin, which is not that of the site.
const ELSEWHERE: &str =
    "allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox";

pub(crate) const CSS: &str =
    ":where(.gesso-code){height:var(--gesso-code);aspect-ratio:auto;background:none}";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct OutsideCode {
    /// Off keeps everything, and publishes none of it.
    pub on: bool,
    /// Hosts whose scripts may run on the pages themselves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<CodeEmbed>,
}

/// Something of another service that editors put on a page by its name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CodeEmbed {
    /// Given by the server. Blocks refer to it.
    pub id: String,
    pub name: String,
    /// In pixels. A page cannot ask a frame how high it is.
    pub height: u16,
    /// A page of the other service. Then there is no HTML.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub html: String,
    /// What the HTML may reach.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
}

/// What is wrong, and where: `embeds.2.height`.
pub type Wrong = (String, &'static str);

impl OutsideCode {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Hosts whose scripts the pages may load. None while it is off.
    #[must_use]
    pub fn page_hosts(&self) -> &[String] {
        if self.on {
            &self.hosts
        } else {
            &[]
        }
    }

    /// The embed a block with this address shows. None while it is off.
    #[must_use]
    pub fn embed(&self, href: &str) -> Option<&CodeEmbed> {
        let id = code_embed_id(href).filter(|_| self.on)?;
        self.embeds.iter().find(|embed| embed.id == id)
    }

    /// Ready to be stored. `own` are the hosts of the site and of the editor: a
    /// frame that shows one of them would not be apart from it.
    pub fn checked(mut self, own: &[&str]) -> Result<Self, Wrong> {
        self.hosts = hosts(&self.hosts).map_err(|why| ("hosts".into(), why))?;
        if self.hosts.iter().any(|host| covers(host, own)) {
            return Err(("hosts".into(), OWN));
        }
        if self.embeds.len() > MAX_CODE_EMBEDS {
            return Err(("embeds".into(), "A site can have at most 20 of these."));
        }
        let mut seen = Vec::new();
        for (i, embed) in self.embeds.iter_mut().enumerate() {
            embed
                .check(own)
                .map_err(|(part, why)| (format!("embeds.{i}.{part}"), why))?;
            if seen.contains(&embed.id) {
                return Err((format!("embeds.{i}"), "This is in the list twice."));
            }
            seen.push(embed.id.clone());
        }
        Ok(self)
    }
}

const OWN: &str = "This is the address of your own site or of the editor. Name the other service.";

impl CodeEmbed {
    fn check(&mut self, own: &[&str]) -> Result<(), Wrong> {
        let no = |part: &str, why| Err((part.to_owned(), why));
        if !is_id(&self.id) {
            return no("id", "This is not an id.");
        }
        self.name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if !(1..=MAX_NAME).contains(&self.name.chars().count())
            || self.name.chars().any(char::is_control)
        {
            return no("name", "Give it a name of up to 60 characters.");
        }
        if !HEIGHTS.contains(&self.height) {
            return no(
                "height",
                "The height is a number of pixels from 40 to 4000.",
            );
        }
        self.address = self.address.trim().to_owned();
        if !self.address.is_empty() {
            let Some(host) = self.elsewhere().map(|(_, host)| host) else {
                return no("address", "Use a whole address that begins with https://.");
            };
            if covers(&host, own) {
                return no("address", OWN);
            }
            self.html.clear();
            self.hosts.clear();
            return Ok(());
        }
        if self.html.trim().is_empty() {
            return no("html", "Paste the code, or enter an address.");
        }
        if self.html.len() > MAX_CODE_HTML || self.html.contains('\0') {
            return no("html", "The code can have at most 16 KB.");
        }
        self.hosts = hosts(&self.hosts).map_err(|why| ("hosts".into(), why))?;
        if self.hosts.iter().any(|host| covers(host, own)) {
            return no("hosts", OWN);
        }
        Ok(())
    }

    /// The address of the page to frame, and its host.
    fn elsewhere(&self) -> Option<(String, String)> {
        let href = sanitize_url(&self.address, UrlKind::Link).filter(|href| href.len() <= 2048)?;
        let url = url::Url::parse(&href).ok()?;
        if url.scheme() != "https" || !url.username().is_empty() || url.port().is_some() {
            return None;
        }
        let host = domain(url.host_str()?)?;
        plain_origin(&url)?;
        Some((url.to_string(), host))
    }

    /// The address of the frame and what it may do.
    pub(crate) fn frame(&self) -> Option<(String, &'static str)> {
        if self.address.is_empty() {
            return Some((format!("/{}", self.file()), ALONE));
        }
        self.elsewhere().map(|(address, _)| (address, ELSEWHERE))
    }

    /// `frame-src` of the page it is on. A form in pasted code leads its frame to
    /// the service, and the page has a say in where its frames go.
    pub(crate) fn frame_sources(&self) -> Vec<String> {
        let https = |host: &String| format!("https://{host}");
        if self.address.is_empty() {
            let own = std::iter::once("'self'".to_owned());
            return own.chain(self.hosts.iter().map(https)).collect();
        }
        let host = self.elsewhere().map(|(_, host)| https(&host));
        host.into_iter().collect()
    }

    /// Whether it is pasted code, which is a file of the site.
    #[must_use]
    pub fn is_file(&self) -> bool {
        self.address.is_empty()
    }

    /// Where its file is, in the published folder.
    #[must_use]
    pub fn file(&self) -> String {
        format!("{CODE_FOLDER}/{}.html", self.id)
    }

    /// Opens exactly what was named with it.
    fn sources(&self) -> String {
        let hosts: String = self.hosts.iter().map(|h| format!(" https://{h}")).collect();
        let or_none = |own: &str| match (own, hosts.as_str()) {
            ("", "") => " 'none'".to_owned(),
            ("", hosts) => hosts.to_owned(),
            (own, hosts) => format!(" {own}{hosts}"),
        };
        let mut out = "default-src 'none'; base-uri 'none'".to_owned();
        for (name, own) in [
            ("script-src", "'unsafe-inline'"),
            ("style-src", "'unsafe-inline'"),
            ("img-src", "data:"),
            ("font-src", "data:"),
            ("media-src", ""),
            ("connect-src", ""),
            ("frame-src", ""),
            ("form-action", ""),
        ] {
            out += &format!("; {name}{}", or_none(own));
        }
        out
    }

    /// The policy its file is sent with. `sandbox` keeps it apart from the site
    /// even for somebody who opens the file by itself.
    #[must_use]
    pub fn policy(&self) -> String {
        let sources = self.sources();
        format!("{sources}; frame-ancestors 'self'; sandbox {ALONE}")
    }

    /// The file in the frame.
    #[must_use]
    pub fn document(&self, lang: &str) -> String {
        let mut out = String::from("<!doctype html><html lang=\"");
        escape_attr_into(if lang.is_empty() { "en" } else { lang }, &mut out);
        out.push_str("\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"");
        escape_attr_into(&self.sources(), &mut out);
        out.push_str("\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>");
        escape_text_into(&self.name, &mut out);
        out.push_str(
            "</title><style>body{margin:0;font-family:system-ui,sans-serif}</style></head><body>",
        );
        out.push_str(&self.html);
        out.push_str("</body></html>\n");
        out
    }
}

/// The id in `code:<id>`.
#[must_use]
pub fn code_embed_id(href: &str) -> Option<&str> {
    href.trim().strip_prefix(CODE_SCHEME).filter(|id| is_id(id))
}

fn is_id(id: &str) -> bool {
    gesso_core::content::validate_id(id).is_ok()
}

/// Hosts as they are written into a policy: `a.example` or `*.a.example`.
fn hosts(raw: &[String]) -> Result<Vec<String>, &'static str> {
    let mut out: Vec<String> = Vec::new();
    for raw in raw {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let (star, name) = match raw.strip_prefix("*.") {
            // `*.com` would be half of the web.
            Some(name) if !name.contains('.') => {
                return Err("Name more of the address: *.example.com.")
            }
            Some(name) => ("*.", name),
            None => ("", raw),
        };
        let name = domain(name).filter(|name| name.parse::<std::net::Ipv4Addr>().is_err());
        let name = name.ok_or("Write only the host, such as js.example.com.")?;
        let host = format!("{star}{name}");
        if !out.contains(&host) {
            out.push(host);
        }
    }
    if out.len() > MAX_CODE_HOSTS {
        return Err("At most 20 hosts can be named.");
    }
    Ok(out)
}

/// Whether `host`, which may begin with `*.`, stands for one of `names`.
pub(crate) fn covers(host: &str, names: &[&str]) -> bool {
    names.iter().any(|name| {
        let name = name.trim_end_matches('.').to_ascii_lowercase();
        match host.strip_prefix("*.") {
            Some(parent) => name
                .strip_suffix(parent)
                .is_some_and(|rest| rest.ends_with('.')),
            None => name == host,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        render_page, ExtensionRuntime, PageMeta, RenderNode, RenderNodeKind, RenderOptions,
        RenderPage, RenderSite, SitePolicy, Special,
    };

    fn embeds() -> OutsideCode {
        OutsideCode {
            on: true,
            hosts: vec!["chat.test".into()],
            embeds: vec![
                CodeEmbed {
                    id: "01JNEWS0000000000000000000".into(),
                    name: "News <letter>".into(),
                    height: 300,
                    html: "<form action=\"https://news.test/in\"><input name=\"email\"></form>"
                        .into(),
                    hosts: vec!["news.test".into(), "*.cdn.test".into()],
                    ..CodeEmbed::default()
                },
                CodeEmbed {
                    id: "01JTA1K0000000000000000000".into(),
                    name: "Comments".into(),
                    height: 500,
                    address: "https://talk.test/thread?for=1&by=2".into(),
                    ..CodeEmbed::default()
                },
            ],
        }
    }

    fn site(node: RenderNode, code: OutsideCode) -> RenderSite {
        let mut site = RenderSite::single(RenderPage::new("p", "", "Home", node));
        site.base_url = "https://www.acme.test".into();
        site.code = code.checked(&["www.acme.test", "cms.acme.test"]).unwrap();
        site
    }

    fn html(site: &RenderSite) -> String {
        let page = render_page(site, &site.pages[0], &RenderOptions::default());
        page.unwrap().html
    }

    fn policy(site: &RenderSite) -> SitePolicy {
        let pages: Vec<PageMeta> = site.pages.iter().map(|p| PageMeta::of(site, p)).collect();
        SitePolicy::for_site(site, &pages, &ExtensionRuntime::empty())
    }

    fn block(href: &str) -> RenderNode {
        RenderNode::new("e", RenderNodeKind::Embed).with_href(href)
    }

    #[test]
    fn a_page_without_an_embed_stays_as_it_is_byte_for_byte() {
        for node in [
            RenderNode::new("t", RenderNodeKind::Text).with_text("Hi"),
            block("https://youtu.be/dQw4w9WgXcQ"),
        ] {
            let before = site(node.clone(), OutsideCode::default());
            let after = site(node, embeds());
            assert_eq!(html(&before), html(&after));
            assert_eq!(policy(&before), policy(&after));
        }
    }

    #[test]
    fn pasted_code_is_a_file_in_a_frame_without_the_rights_of_the_site() {
        let site = site(block("code:01JNEWS0000000000000000000"), embeds());
        let page = html(&site);
        assert!(
            page.contains(r#"<iframe src="/embeds/01JNEWS0000000000000000000.html" title="News &lt;letter&gt;""#),
            "{page}"
        );
        assert!(page.contains("sandbox=\"allow-scripts allow-forms"));
        assert!(!page.contains("allow-same-origin") && !page.contains("news.test"));
        assert!(page.contains("--gesso-code:300px"));
        let own = policy(&site);
        assert!(own
            .served()
            .contains("frame-src 'self' https://*.cdn.test https://news.test;"));
        assert!(own.served().contains("script-src 'none'") && !own.runs_outside_code());

        let embed = &site.code.embeds[0];
        let opened = "https://news.test https://*.cdn.test";
        assert_eq!(embed.policy(), format!(
            "default-src 'none'; base-uri 'none'; script-src 'unsafe-inline' {opened}; style-src 'unsafe-inline' {opened}; img-src data: {opened}; font-src data: {opened}; media-src {opened}; connect-src {opened}; frame-src {opened}; form-action {opened}; frame-ancestors 'self'; sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox"
        ));
        let file = embed.document("pt-BR");
        assert!(file.starts_with("<!doctype html><html lang=\"pt-BR\">"));
        assert!(file.contains("<title>News &lt;letter&gt;</title>"));
        assert!(file.contains("connect-src https://news.test https://*.cdn.test"));
        assert!(file.contains(&embed.html));
    }

    #[test]
    fn a_page_of_another_service_is_framed_at_its_own_address() {
        let mut site = site(block("code:01JTA1K0000000000000000000"), embeds());
        let page = html(&site);
        assert!(
            page.contains(r#"src="https://talk.test/thread?for=1&amp;by=2" title="Comments""#),
            "{page}"
        );
        assert!(policy(&site)
            .served()
            .contains("frame-src https://talk.test;"));
        // After a click only, and by its name.
        site.pages[0].tree.special = Some(Special::On);
        assert!(html(&site).contains("Comments</span></summary>"));
        // The site moved to that address: its own page would have its own rights.
        site.base_url = "https://talk.test".into();
        assert!(!html(&site).contains("<iframe"));
        assert!(policy(&site).served().contains("frame-src 'none'"));
    }

    #[test]
    fn off_or_unknown_shows_nothing() {
        let off = OutsideCode {
            on: false,
            ..embeds()
        };
        for (href, code) in [
            ("code:01JNEWS0000000000000000000", off),
            ("code:01J00000000000000000000000", embeds()),
            ("code:../x", embeds()),
        ] {
            let site = site(block(href), code);
            assert!(!html(&site).contains("iframe"), "{href}");
            assert!(policy(&site).served().contains("frame-src 'none'"));
        }
    }

    #[test]
    fn scripts_of_the_pages_come_from_named_hosts_only() {
        let text = RenderNode::new("t", RenderNodeKind::Text).with_text("Hi");
        let mut site = site(text, embeds());
        site.head_html = Some(
            r#"<script src="https://chat.test/w.js" async data-Account="7" onload="x()"></script><script src="https://other.test/w.js"></script>"#.into(),
        );
        let page = html(&site);
        assert!(
            page.contains(
                r#"<script src="https://chat.test/w.js" async data-account="7"></script>"#
            ),
            "{page}"
        );
        assert!(!page.contains("other.test") && !page.contains("onload"));
        let open = policy(&site);
        assert!(open.runs_outside_code());
        for name in ["script-src", "connect-src", "frame-src"] {
            assert!(
                open.served()
                    .contains(&format!("{name} https://chat.test;")),
                "{}",
                open.served()
            );
        }
        site.code.on = false;
        assert!(!html(&site).contains("chat.test"));
        assert!(!policy(&site).served().contains("chat.test"));
    }

    #[test]
    fn what_an_owner_may_name() {
        let with = |change: &dyn Fn(&mut OutsideCode)| {
            let mut code = embeds();
            change(&mut code);
            code.checked(&["www.acme.test", "cms.acme.test"])
        };
        let kept =
            with(&|c| c.hosts = vec![" https://A.test/ ".into(), String::new(), "a.test".into()]);
        assert_eq!(kept.unwrap().hosts, ["a.test"]);
        let html = "x".repeat(MAX_CODE_HTML + 1);
        type Change<'a> = &'a dyn Fn(&mut OutsideCode);
        let cases: [(&str, Change); 14] = [
            ("hosts", &|c| c.hosts = vec!["*.test".into()]),
            ("hosts", &|c| c.hosts = vec!["*".into()]),
            ("hosts", &|c| c.hosts = vec!["a.test; script-src *".into()]),
            ("hosts", &|c| c.hosts = vec!["10.0.0.1".into()]),
            ("hosts", &|c| c.hosts = vec!["localhost".into()]),
            ("hosts", &|c| c.hosts = vec!["cms.acme.test".into()]),
            ("embeds.0.hosts", &|c| {
                c.embeds[0].hosts = vec!["*.acme.test".into()]
            }),
            ("embeds.0.html", &|c| c.embeds[0].html.clone_from(&html)),
            ("embeds.0.html", &|c| c.embeds[0].html = " ".into()),
            ("embeds.0.name", &|c| c.embeds[0].name = " ".into()),
            ("embeds.0.height", &|c| c.embeds[0].height = 9000),
            ("embeds.1.address", &|c| {
                c.embeds[1].address = "https://cms.acme.test/editor/".into()
            }),
            ("embeds.1.address", &|c| {
                c.embeds[1].address = "http://talk.test".into()
            }),
            ("embeds.1", &|c| {
                c.embeds[1].id = "01JNEWS0000000000000000000".into()
            }),
        ];
        for (n, (part, change)) in cases.into_iter().enumerate() {
            assert_eq!(with(change).unwrap_err().0, part, "{n}");
        }
    }
}
