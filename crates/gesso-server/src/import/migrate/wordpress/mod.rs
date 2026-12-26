//! WordPress exports (WXR, "WordPress eXtended RSS").
//!
//! Posts can refer to uploads, terms and parents that come later in the file,
//! so reading and converting are two steps.

mod beside;
mod builders;
mod convert;
mod fields;
mod forms;
mod look;
mod menus;
mod php;
mod public;
mod shortcodes;

pub use beside::{folder, Beside};
pub use convert::convert;
pub use public::START as PUBLIC_START;

use super::build::Budget;
use super::dates;
use super::xml::{Token, Xml};
use super::{Limits, ParseError};
use beside::Lead;
use std::collections::BTreeMap;
use std::io::Read;

/// What the export files hold, as written there.
#[derive(Default)]
pub struct Export {
    title: String,
    description: String,
    language: String,
    link: String,
    blog_url: String,
    /// The address of the network. The same as the one above for a site alone.
    network: String,
    authors: Vec<RawAuthor>,
    terms: Vec<RawTerm>,
    posts: Vec<RawPost>,
    /// Kinds of posts that hold settings, with how many there were.
    skipped: BTreeMap<String, usize>,
    trashed: usize,
    repaired: bool,
    /// Other files of the archive: exports of Gravity Forms, and `theme.json`.
    gravity: Vec<serde_json::Value>,
    theme_json: Vec<serde_json::Value>,
    leads: Vec<Lead>,
    unread_leads: usize,
    /// A public site with more than is read of one.
    is_cut: bool,
}

#[derive(Default, Clone)]
struct RawAuthor {
    login: String,
    email: String,
    name: String,
    first: String,
    last: String,
}

#[derive(Default, Clone)]
struct RawTerm {
    id: u64,
    taxonomy: String,
    slug: String,
    parent: String,
    name: String,
    description: String,
}

#[derive(Default)]
struct RawPost {
    id: u64,
    kind: String,
    title: String,
    link: String,
    creator: String,
    content: String,
    excerpt: String,
    created: Option<i64>,
    updated: Option<i64>,
    name: String,
    status: String,
    parent: u64,
    order: i64,
    has_password: bool,
    sticky: bool,
    upload: String,
    /// Taxonomy, slug and name.
    terms: Vec<(String, String, String)>,
    /// Sorted by key.
    meta: Vec<(String, String)>,
    comments: usize,
    approved: usize,
}

impl RawPost {
    fn meta(&self, key: &str) -> Option<&str> {
        self.all_meta(key).first().map(|(_, v)| v.trim())
    }

    fn all_meta(&self, key: &str) -> &[(String, String)] {
        let from = self.meta.partition_point(|(k, _)| k.as_str() < key);
        let len = self.meta[from..].partition_point(|(k, _)| k == key);
        &self.meta[from..from + len]
    }
}

impl Export {
    /// Whether both are parts of one site, which WordPress splits when it is
    /// large. Exports without an address are taken for one.
    pub fn is_same_site(&self, other: &Self) -> bool {
        let address = |e: &Self| match e.blog_url.is_empty() {
            true => e.link.trim_end_matches('/').to_lowercase(),
            false => e.blog_url.trim_end_matches('/').to_lowercase(),
        };
        address(self) == address(other)
    }

    pub fn network(&self) -> Option<String> {
        (!self.network.is_empty()).then(|| self.network.clone())
    }

    /// Another part of the same site.
    pub fn append(&mut self, other: Self) {
        let texts = [
            (&mut self.title, other.title),
            (&mut self.description, other.description),
            (&mut self.language, other.language),
            (&mut self.link, other.link),
            (&mut self.blog_url, other.blog_url),
            (&mut self.network, other.network),
        ];
        for (slot, value) in texts {
            keep_first(slot, value);
        }
        let known = |a: &RawAuthor| self.authors.iter().any(|b| b.login == a.login);
        let new: Vec<RawAuthor> = other.authors.into_iter().filter(|a| !known(a)).collect();
        self.authors.extend(new);
        self.terms.extend(other.terms);
        self.posts.extend(other.posts);
        for (kind, count) in other.skipped {
            *self.skipped.entry(kind).or_default() += count;
        }
        self.trashed += other.trashed;
        self.repaired |= other.repaired;
    }

    /// Read one file. WordPress and WordPress.com split large sites into
    /// several, which are read into the same `Export`.
    pub fn read<R: Read>(
        &mut self,
        input: R,
        limits: &Limits,
        budget: &mut Budget,
    ) -> Result<(), ParseError> {
        let mut xml = Xml::new(input, limits);
        loop {
            let tag = match xml.next()? {
                Token::Start(tag) => tag,
                Token::Eof => break,
                Token::End | Token::Text(_) => continue,
            };
            match tag.name.as_str() {
                "rss" | "channel" => {}
                "title" => keep_first(&mut self.title, xml.text()?),
                "description" => keep_first(&mut self.description, xml.text()?),
                "language" => keep_first(&mut self.language, xml.text()?),
                "link" => keep_first(&mut self.link, xml.text()?),
                "wp:base_site_url" => keep_first(&mut self.network, xml.text()?),
                "wp:base_blog_url" => keep_first(&mut self.blog_url, xml.text()?),
                "wp:author" => {
                    let author = read_author(&mut xml)?;
                    if !self.authors.iter().any(|a| a.login == author.login) {
                        budget.item()?;
                        self.authors.push(author);
                    }
                }
                "wp:category" | "wp:tag" | "wp:term" => {
                    let term = read_term(&mut xml, &tag.name)?;
                    budget.item()?;
                    budget.text(term.name.len() + term.description.len())?;
                    self.terms.push(term);
                }
                "item" => {
                    let post = read_post(&mut xml)?;
                    self.keep(post, budget)?;
                }
                _ => xml.skip()?,
            }
        }
        self.repaired |= xml.repaired();
        Ok(())
    }

    fn keep(&mut self, post: RawPost, budget: &mut Budget) -> Result<(), ParseError> {
        match post.status.as_str() {
            "trash" => {
                self.trashed += 1;
                return Ok(());
            }
            "auto-draft" => return Ok(()),
            _ => {}
        }
        if let Some(settings) = settings_kind(&post.kind) {
            if settings {
                *self.skipped.entry(post.kind).or_default() += 1;
            }
            return Ok(());
        }
        budget.item()?;
        budget.text(
            post.content.len()
                + post.excerpt.len()
                + post.title.len()
                + post
                    .meta
                    .iter()
                    .map(|(k, v)| k.len() + v.len())
                    .sum::<usize>(),
        )?;
        self.posts.push(post);
        Ok(())
    }
}

/// `None` for content, `Some(false)` for things nobody misses, `Some(true)` for
/// settings worth a line in the report.
fn settings_kind(kind: &str) -> Option<bool> {
    match kind {
        "revision"
        | "customize_changeset"
        | "oembed_cache"
        | "user_request"
        | "scheduled-action"
        | "amp_validated_url"
        | "elementor_snippet"
        | "jp_img_sitemap"
        | "jp_sitemap"
        | "jp_sitemap_master"
        | "jp_vid_sitemap" => Some(false),
        "custom_css"
        | "wp_template"
        | "wp_template_part"
        | "wp_font_family"
        | "wp_font_face"
        | "acf-field-group"
        | "acf-post-type"
        | "acf-taxonomy"
        | "acf-ui-options-page"
        | "elementor_font"
        | "elementor_icons"
        | "e-landing-page"
        | "shop_order"
        | "shop_order_refund"
        | "shop_coupon"
        | "shop_subscription"
        | "product_variation"
        | "mc4wp-form"
        | "feedback"
        | "vc_grid_item"
        | "vc4_templates"
        | "et_pb_layout"
        | "et_template"
        | "et_theme_builder"
        | "popup"
        | "sidebar"
        | "nf_sub"
        | "tablepress_table"
        | "wpcode"
        | "fusion_template"
        | "fusion_icons" => Some(true),
        _ => None,
    }
}

fn keep_first(slot: &mut String, value: String) {
    if slot.is_empty() {
        value.trim().clone_into(slot);
    }
}

fn read_author<R: Read>(xml: &mut Xml<R>) -> Result<RawAuthor, ParseError> {
    let mut author = RawAuthor::default();
    while let Some(name) = next_child(xml)? {
        let slot = match name.as_str() {
            "wp:author_login" => &mut author.login,
            "wp:author_email" => &mut author.email,
            "wp:author_display_name" => &mut author.name,
            "wp:author_first_name" => &mut author.first,
            "wp:author_last_name" => &mut author.last,
            _ => {
                xml.skip()?;
                continue;
            }
        };
        xml.text()?.trim().clone_into(slot);
    }
    Ok(author)
}

fn read_term<R: Read>(xml: &mut Xml<R>, kind: &str) -> Result<RawTerm, ParseError> {
    let mut term = RawTerm {
        taxonomy: match kind {
            "wp:category" => "category".into(),
            "wp:tag" => "post_tag".into(),
            _ => String::new(),
        },
        ..RawTerm::default()
    };
    while let Some(name) = next_child(xml)? {
        let slot = match name.as_str() {
            "wp:term_id" => {
                term.id = number(&xml.text()?);
                continue;
            }
            "wp:term_taxonomy" => &mut term.taxonomy,
            "wp:category_nicename" | "wp:tag_slug" | "wp:term_slug" => &mut term.slug,
            "wp:category_parent" | "wp:term_parent" => &mut term.parent,
            "wp:cat_name" | "wp:tag_name" | "wp:term_name" => &mut term.name,
            "wp:category_description" | "wp:tag_description" | "wp:term_description" => {
                &mut term.description
            }
            _ => {
                xml.skip()?;
                continue;
            }
        };
        xml.text()?.trim().clone_into(slot);
    }
    Ok(term)
}

/// The next element inside the current one, or `None` at its end.
fn next_child<R: Read>(xml: &mut Xml<R>) -> Result<Option<String>, ParseError> {
    loop {
        match xml.next()? {
            Token::Start(tag) => return Ok(Some(tag.name)),
            Token::End | Token::Eof => return Ok(None),
            Token::Text(_) => {}
        }
    }
}

fn read_post<R: Read>(xml: &mut Xml<R>) -> Result<RawPost, ParseError> {
    let mut post = RawPost::default();
    let mut local = [None; 2];
    let mut feed_date = None;
    loop {
        let tag = match xml.next()? {
            Token::Start(tag) => tag,
            Token::End | Token::Eof => break,
            Token::Text(_) => continue,
        };
        match tag.name.as_str() {
            "title" => post.title = xml.text()?.trim().to_owned(),
            "link" => post.link = xml.text()?.trim().to_owned(),
            "pubDate" => feed_date = dates::millis(&xml.text()?),
            "dc:creator" => post.creator = xml.text()?.trim().to_owned(),
            "content:encoded" => post.content = xml.text()?,
            "excerpt:encoded" => post.excerpt = xml.text()?,
            "wp:post_id" => post.id = number(&xml.text()?),
            "wp:post_date" => local[0] = dates::millis(&xml.text()?),
            "wp:post_date_gmt" => post.created = dates::millis(&xml.text()?),
            "wp:post_modified" => local[1] = dates::millis(&xml.text()?),
            "wp:post_modified_gmt" => post.updated = dates::millis(&xml.text()?),
            "wp:post_name" => post.name = xml.text()?.trim().to_owned(),
            "wp:status" => post.status = xml.text()?.trim().to_owned(),
            "wp:post_parent" => post.parent = number(&xml.text()?),
            "wp:menu_order" => post.order = xml.text()?.trim().parse().unwrap_or(0),
            "wp:post_type" => post.kind = xml.text()?.trim().to_owned(),
            "wp:post_password" => post.has_password = !xml.text()?.trim().is_empty(),
            "wp:is_sticky" => post.sticky = xml.text()?.trim() == "1",
            "wp:attachment_url" => post.upload = xml.text()?.trim().to_owned(),
            "category" => {
                let taxonomy = tag.attr("domain").unwrap_or("category").to_owned();
                let slug = tag.attr("nicename").unwrap_or("").to_owned();
                let name = xml.text()?.trim().to_owned();
                if post.terms.len() < 1000 {
                    post.terms.push((taxonomy, slug, name));
                }
            }
            "wp:postmeta" => {
                let (key, value) = read_meta(xml)?;
                if post.meta.len() < 2000 && fields::is_kept(&key, &value) {
                    post.meta.push((key, value));
                }
            }
            "wp:comment" => {
                let (approved, is_comment) = read_comment(xml)?;
                post.comments += usize::from(is_comment);
                post.approved += usize::from(is_comment && approved);
            }
            _ => xml.skip()?,
        }
    }
    post.meta.sort_by(|a, b| a.0.cmp(&b.0));
    // Drafts have no date in UTC. The local one is at most a day off.
    post.created = post.created.or(local[0]).or(feed_date);
    post.updated = post.updated.or(local[1]);
    if post.kind.is_empty() {
        post.kind = "post".into();
    }
    Ok(post)
}

fn read_meta<R: Read>(xml: &mut Xml<R>) -> Result<(String, String), ParseError> {
    let (mut key, mut value) = (String::new(), String::new());
    while let Some(name) = next_child(xml)? {
        match name.as_str() {
            "wp:meta_key" => key = xml.text()?.trim().to_owned(),
            "wp:meta_value" => value = xml.text()?,
            _ => xml.skip()?,
        }
    }
    Ok((key, value))
}

/// Whether it was approved, and whether a person wrote it.
fn read_comment<R: Read>(xml: &mut Xml<R>) -> Result<(bool, bool), ParseError> {
    let (mut approved, mut is_comment) = (false, true);
    while let Some(name) = next_child(xml)? {
        match name.as_str() {
            "wp:comment_approved" => match xml.text()?.trim() {
                "1" => approved = true,
                "spam" | "trash" => is_comment = false,
                _ => {}
            },
            "wp:comment_type" => {
                is_comment &= matches!(xml.text()?.trim(), "" | "comment" | "review");
            }
            _ => xml.skip()?,
        }
    }
    Ok((approved, is_comment))
}

fn number(s: &str) -> u64 {
    s.trim().parse().unwrap_or(0)
}
