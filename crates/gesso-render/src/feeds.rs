//! Feeds of a collection: RSS 2.0 and JSON Feed 1.1.
//!
//! Readers fetch these from elsewhere, so every address in them is a full one
//! and a site without a public address has no feeds.

use crate::escape::{escape_text_into, escape_xml_into};
use crate::model::{Person, RenderSite, RichText};
use crate::paths::{page_url, site_href};
use gesso_core::content::value::{civil_from_days, days_from_civil};
use serde_json::{json, Value};
use std::fmt::Write as _;

/// Type and name of the files of one feed.
pub(crate) const FILES: [(&str, &str); 2] = [
    ("application/rss+xml", "feed.xml"),
    ("application/feed+json", "feed.json"),
];

/// Most entries a feed holds.
pub const FEED_ENTRIES: usize = 50;

#[derive(Debug, Clone, Default)]
pub struct Feed {
    pub title: String,
    pub description: String,
    /// Path in front of the files, without outer slashes.
    pub route: String,
    /// Path of the page that lists the entries; empty for the front page.
    pub page: String,
    /// Newest first.
    pub entries: Vec<FeedEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct FeedEntry {
    /// Path of the item, without outer slashes.
    pub path: String,
    pub title: String,
    /// In UTC, like `2026-12-31T09:30:00Z`.
    pub published_at: String,
    pub updated_at: String,
    pub authors: Vec<Person>,
    /// Plain text.
    pub summary: String,
    /// The whole text, for a feed that carries it.
    pub text: Option<RichText>,
    /// Address of its picture.
    pub image: Option<String>,
}

impl Feed {
    /// Path and content of each file. None while the site has no address.
    #[must_use]
    pub fn files(&self, site: &RenderSite) -> Vec<(String, String)> {
        if site.base_url.is_empty() {
            return Vec::new();
        }
        let bodies = [self.rss(site), self.json(site)];
        let names = FILES.map(|(_, name)| format!("{}/{name}", self.route));
        names.into_iter().zip(bodies).collect()
    }

    fn rss(&self, site: &RenderSite) -> String {
        let base = &site.base_url;
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\" \
             xmlns:atom=\"http://www.w3.org/2005/Atom\" \
             xmlns:content=\"http://purl.org/rss/1.0/modules/content/\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
             xmlns:media=\"http://search.yahoo.com/mrss/\"><channel>",
        );
        let tag = |out: &mut String, name: &str, value: &str| {
            if !value.is_empty() {
                let _ = write!(out, "<{name}>");
                escape_xml_into(value, out);
                let _ = write!(out, "</{name}>");
            }
        };
        tag(&mut out, "title", &self.title);
        let home = page_url(base, &self.page).unwrap_or_default();
        tag(&mut out, "link", &home);
        // The channel has to have one.
        let about = [&self.description, &self.title].into_iter();
        let about = about.map(String::as_str).find(|s| !s.is_empty());
        tag(&mut out, "description", about.unwrap_or(&site.name));
        tag(&mut out, "language", &site.lang);
        let newest = self.entries.iter().map(|e| e.updated_at.as_str()).max();
        let newest = newest.and_then(rfc822).unwrap_or_default();
        tag(&mut out, "lastBuildDate", &newest);
        out.push_str("<atom:link href=\"");
        let own = format!("/{}/{}", self.route, FILES[0].1);
        escape_xml_into(&site_href(base, &own), &mut out);
        out.push_str("\" rel=\"self\" type=\"application/rss+xml\"/>");
        for entry in &self.entries {
            let url = page_url(base, &entry.path).unwrap_or_default();
            out.push_str("\n<item>");
            tag(&mut out, "title", &entry.title);
            tag(&mut out, "link", &url);
            out.push_str("<guid isPermaLink=\"true\">");
            escape_xml_into(&url, &mut out);
            out.push_str("</guid>");
            let at = rfc822(&entry.published_at).unwrap_or_default();
            tag(&mut out, "pubDate", &at);
            for author in &entry.authors {
                tag(&mut out, "dc:creator", &author.name);
            }
            // Readers take it for HTML.
            let mut summary = String::new();
            escape_text_into(&entry.summary, &mut summary);
            tag(&mut out, "description", &summary);
            if let Some(html) = entry.html(base, &url) {
                tag(&mut out, "content:encoded", &html);
            }
            if let Some(image) = entry.image(base) {
                out.push_str("<media:content url=\"");
                escape_xml_into(&image, &mut out);
                out.push_str("\" medium=\"image\"/>");
            }
            out.push_str("</item>");
        }
        out.push_str("\n</channel></rss>\n");
        out
    }

    fn json(&self, site: &RenderSite) -> String {
        let base = &site.base_url;
        let people = |authors: &[Person]| -> Value {
            let each = authors.iter().map(|person| {
                let mut out = json!({ "name": person.name });
                if let Some(path) = &person.url {
                    out["url"] = json!(site_href(base, path));
                }
                out
            });
            each.collect()
        };
        let items = self.entries.iter().map(|entry| {
            let url = page_url(base, &entry.path).unwrap_or_default();
            let mut out = json!({
                "id": url,
                "url": url,
                "title": entry.title,
                "date_published": entry.published_at,
                "date_modified": entry.updated_at,
            });
            match entry.html(base, &url) {
                Some(html) => out["content_html"] = json!(html),
                // One of the two has to be there.
                None if entry.summary.is_empty() => out["content_text"] = json!(entry.title),
                None => out["content_text"] = json!(entry.summary),
            }
            if !entry.summary.is_empty() {
                out["summary"] = json!(entry.summary);
            }
            if let Some(image) = entry.image(base) {
                out["image"] = json!(image);
            }
            if !entry.authors.is_empty() {
                out["authors"] = people(&entry.authors);
            }
            out
        });
        let own = format!("/{}/{}", self.route, FILES[1].1);
        let mut feed = json!({
            "version": "https://jsonfeed.org/version/1.1",
            "title": self.title,
            "home_page_url": page_url(base, &self.page),
            "feed_url": site_href(base, &own),
            "items": items.collect::<Vec<_>>(),
        });
        for (key, value) in [("description", &self.description), ("language", &site.lang)] {
            if !value.is_empty() {
                feed[key] = json!(value);
            }
        }
        feed.to_string()
    }
}

impl FeedEntry {
    fn html(&self, base: &str, url: &str) -> Option<String> {
        let text = self.text.as_ref()?;
        Some(crate::richtext::for_feed(
            &text.html.get(),
            &text.images,
            base,
            url,
        ))
    }

    fn image(&self, base: &str) -> Option<String> {
        crate::paths::metadata_url(self.image.as_deref()?, base)
    }
}

/// `2026-12-31T09:30:00Z` as `Thu, 31 Dec 2026 09:30:00 GMT`, for a feed or a
/// mail.
pub fn rfc822(utc: &str) -> Option<String> {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let n = |r: std::ops::Range<usize>| utc.get(r)?.parse::<i64>().ok();
    let days = days_from_civil(n(0..4)?, n(5..7)?, n(8..10)?);
    let (y, m, d) = civil_from_days(days);
    let day = DAYS[days.rem_euclid(7) as usize];
    let month = MONTHS.get(m as usize - 1)?;
    let time = utc.get(11..19)?;
    Some(format!("{day}, {d:02} {month} {y:04} {time} GMT"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ImageAsset, RenderNode, RenderNodeKind, RenderPage};

    fn site() -> RenderSite {
        let tree = RenderNode::new("r", RenderNodeKind::Section);
        let mut site = RenderSite::single(RenderPage::new("p", "", "Home", tree));
        site.name = "Bread & Co".into();
        site
    }

    fn feed() -> Feed {
        Feed {
            title: "Bread & Co - Posts".into(),
            description: String::new(),
            route: "blog".into(),
            page: "blog".into(),
            entries: vec![FeedEntry {
                path: "blog/rye".into(),
                title: "Rye <3 \u{8}\"loaf\"".into(),
                published_at: "2026-12-31T09:30:00Z".into(),
                updated_at: "2027-01-02T10:00:00Z".into(),
                authors: vec![Person {
                    name: "Ann".into(),
                    url: Some("/people/ann/".into()),
                }],
                summary: "Salt < flour".into(),
                text: None,
                image: Some("/media/a.jpg".into()),
            }],
        }
    }

    #[test]
    fn dates_are_written_for_mail() {
        for (utc, mail) in [
            ("1970-01-01T00:00:00Z", "Thu, 01 Jan 1970 00:00:00 GMT"),
            ("2026-12-31T09:30:05Z", "Thu, 31 Dec 2026 09:30:05 GMT"),
            ("2024-02-29T23:59:59Z", "Thu, 29 Feb 2024 23:59:59 GMT"),
            ("1969-12-31T12:00:00Z", "Wed, 31 Dec 1969 12:00:00 GMT"),
        ] {
            assert_eq!(rfc822(utc).as_deref(), Some(mail));
        }
        assert_eq!(rfc822("soon"), None);
    }

    #[test]
    fn rss_has_what_readers_need_with_full_addresses() {
        let files = feed().files(&site());
        assert_eq!(files[0].0, "blog/feed.xml");
        let xml = &files[0].1;
        for part in [
            "<title>Bread &amp; Co - Posts</title><link>https://example.com/blog/</link>",
            "<description>Bread &amp; Co - Posts</description><language>en</language>",
            "<lastBuildDate>Sat, 02 Jan 2027 10:00:00 GMT</lastBuildDate>",
            "<atom:link href=\"https://example.com/blog/feed.xml\" rel=\"self\"",
            "<title>Rye &lt;3 &quot;loaf&quot;</title><link>https://example.com/blog/rye/</link>",
            "<guid isPermaLink=\"true\">https://example.com/blog/rye/</guid>",
            "<pubDate>Thu, 31 Dec 2026 09:30:00 GMT</pubDate><dc:creator>Ann</dc:creator>",
            "<description>Salt &amp;lt; flour</description>",
            "<media:content url=\"https://example.com/media/a.jpg\" medium=\"image\"/>",
        ] {
            assert!(xml.contains(part), "{part} in {xml}");
        }
        assert!(!xml.contains("content:encoded>"));
        assert!(!xml.contains('\u{8}'), "not allowed in XML at all");
    }

    #[test]
    fn json_feed_follows_the_specification() {
        let files = feed().files(&site());
        assert_eq!(files[1].0, "blog/feed.json");
        let json: Value = serde_json::from_str(&files[1].1).unwrap();
        assert_eq!(json["version"], "https://jsonfeed.org/version/1.1");
        assert_eq!(json["home_page_url"], "https://example.com/blog/");
        assert_eq!(json["feed_url"], "https://example.com/blog/feed.json");
        let item = &json["items"][0];
        assert_eq!(item["id"], "https://example.com/blog/rye/");
        assert_eq!(item["content_text"], "Salt < flour");
        assert_eq!(item["date_published"], "2026-12-31T09:30:00Z");
        assert_eq!(item["authors"][0]["url"], "https://example.com/people/ann/");
        assert_eq!(item["image"], "https://example.com/media/a.jpg");
    }

    #[test]
    fn a_full_feed_carries_the_text_in_a_form_readers_can_show() {
        let mut feed = feed();
        let id = "a".repeat(64);
        let html = format!(
            "<p>See <a href=\"/about\" target=\"_blank\">us</a>, <a href=\"#top\">top</a></p>\
             <figure data-size=\"small\"><img src=\"/media/{id}.jpg\" alt=\"Loaf\"></figure>\
             <figure data-embed=\"https://vimeo.com/123456789\"></figure>\
             <ul><li data-checked=\"true\">Knead</li></ul><script>x</script>"
        );
        let src = format!("/media/{id}.jpg");
        let mut text = RichText::from(html);
        let asset = ImageAsset::new(src.clone(), "").with_size(40, 30);
        text.images.insert(src.clone(), asset);
        feed.entries[0].text = Some(text);
        let files = feed.files(&site());
        let json: Value = serde_json::from_str(&files[1].1).unwrap();
        let content = json["items"][0]["content_html"].as_str().unwrap();
        assert_eq!(
            content,
            format!(
                "<p>See <a href=\"https://example.com/about\">us</a>, \
                 <a href=\"https://example.com/blog/rye/#top\">top</a></p>\
                 <figure><img src=\"https://example.com{src}\" alt=\"Loaf\" width=\"40\" height=\"30\"></figure>\
                 <figure><a href=\"https://vimeo.com/123456789\">https://vimeo.com/123456789</a></figure>\
                 <ul><li>\u{2611} Knead</li></ul>"
            )
        );
        assert!(files[0].1.contains("<content:encoded>&lt;p&gt;See"));
    }

    #[test]
    fn a_site_without_an_address_has_no_feeds() {
        let mut site = site();
        site.base_url.clear();
        assert!(feed().files(&site).is_empty());
    }
}
