//! Finding places by their words, by where they lead, or by what is missing:
//! one line for each, with the address that the other tools take.
//!
//! Drafts are read, and what visitors see where that differs.

use super::address::{self, Thing};
use super::names::{File, Names};
use super::outline::{describe, quoted};
use super::read::{self, fields_of};
use super::refs::Refs;
use super::refusal::{Code, Problem, Refusal, MAX_CHARS};
use super::say::{self, find as text};
use super::value::hrefs_in;
use crate::appearance;
use gesso_core::changes::Node;
use gesso_core::content::{FieldType, Target};
use gesso_core::find::{Query, Rank, Text};
use gesso_core::languages::Languages;
use gesso_db::scan::{self, Scan, Within};
use gesso_db::search::{Kind, Status};
use gesso_db::targets::Doc;
use gesso_db::{redirects, sites, standing, DbError};
use serde::Deserialize;
use serde_json::Value;
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Bytes of stored content that one call reads. The next one goes on.
const READ: usize = 24 * 1024 * 1024;
/// What it costs to look at one page more closely, in the same measure.
const LOOK: usize = 16 * 1024;
/// Matches in one answer.
pub(crate) const MOST: usize = 100;
pub(crate) const USUAL: usize = 30;
/// Characters of a line about one place.
const LINE: usize = 240;
/// Left for the lines after the matches.
const REST: usize = 800;

const ORDER: [Kind; 6] = [
    Kind::Menu,
    Kind::Page,
    Kind::Section,
    Kind::Layout,
    Kind::Item,
    Kind::Media,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Missing {
    /// The description of a picture.
    Alt,
    /// The description for search engines.
    Description,
    /// It is not in every language of the site.
    Translation,
}

/// What to find. Everything that is given has to be true.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Ask<'a> {
    pub text: Option<&'a str>,
    pub links_to: Option<&'a str>,
    pub missing: Option<Missing>,
    /// A collection, a path or `media`.
    pub within: Option<&'a str>,
    pub status: Option<Status>,
    pub limit: usize,
    /// Where the answer before this one ended.
    pub after: Option<&'a str>,
}

/// Where a link leads.
#[derive(Debug, Default)]
struct Aim {
    /// Paths on this site, with a slash in front.
    paths: Vec<String>,
    /// A page or an entry, a shared part or a file, by its id.
    id: Option<String>,
    /// An address elsewhere, without a slash at the end.
    url: Option<String>,
}

impl Aim {
    /// What has to be in the stored text.
    fn needles(&self) -> Vec<String> {
        let url = self
            .url
            .as_deref()
            .map(|url| url.split('&').next().unwrap_or(url));
        let paths = self.paths.iter().map(String::as_str);
        let all = paths.chain(self.id.as_deref()).chain(url);
        all.map(str::to_owned).collect()
    }

    /// Whether an address, or an id in a field, leads there.
    fn is_at(&self, href: &str, domain: Option<&str>) -> bool {
        let href = &*href.replace("&amp;", "&");
        if self.id.as_deref().is_some_and(|id| href.contains(id)) {
            return true;
        }
        let bare = href.split(['#', '?']).next().unwrap_or_default();
        let bare = match bare.trim_end_matches('/') {
            "" if bare.starts_with('/') => "/",
            bare => bare,
        };
        if let Some(url) = &self.url {
            let rest = href.strip_prefix(url.as_str());
            return rest.is_some_and(|rest| {
                // The name of a site alone is every address there.
                let whole = bare == url || url.matches('/').count() == 2;
                rest.is_empty() || (whole && rest.starts_with(['/', '?', '#']))
            });
        }
        let own = domain.and_then(|domain| {
            let rest = bare.split_once("://").map(|(_, rest)| rest)?;
            let rest = rest.strip_prefix("www.").unwrap_or(rest);
            let path = rest.strip_prefix(domain)?;
            Some(if path.is_empty() { "/" } else { path })
        });
        let path = own.unwrap_or(bare);
        self.paths.iter().any(|known| known == path)
    }
}

/// One text of a page or an entry, and what it can be found by.
struct Spot {
    /// A block or a field. Empty for the whole.
    of: String,
    /// What to call the text, in front of the words.
    name: String,
    text: String,
    rich: bool,
    /// Where it leads: an address, or the id in a field.
    leads: Vec<String>,
    /// It shows a picture that nobody has described.
    bare: bool,
    /// The whole line of the block, when the words alone say too little.
    line: Option<String>,
}

impl Spot {
    fn of(of: &str, name: &str, text: impl Into<String>) -> Self {
        Self {
            of: of.to_owned(),
            name: name.to_owned(),
            text: text.into(),
            rich: false,
            leads: Vec::new(),
            bare: false,
            line: None,
        }
    }
}

fn img_without_alt(html: &str) -> bool {
    let tags = html.split("<img ").skip(1);
    tags.filter_map(|rest| rest.split('>').next())
        .any(|tag| !tag.contains("alt=\"") || tag.contains("alt=\"\""))
}

fn srcs_in(html: &str) -> impl Iterator<Item = &str> {
    let after = html.split("src=\"").skip(1);
    after.filter_map(|rest| rest.split_once('"').map(|(src, _)| src))
}

/// The texts, links and pictures of a block, and of those in it.
fn spots_of(node: &Node, refs: &Refs, names: &Names, out: &mut Vec<Spot>) {
    let of = refs.short(&node.id);
    let string = |name: &str| node.props.get(name).and_then(Value::as_str);
    let rich = node.props.get("rich") == Some(&Value::Bool(true));
    let words = gesso_core::changes::node_text(node).unwrap_or_default();
    let mut spot = Spot::of(of, "", words);
    spot.rich = rich;
    if rich {
        let links = hrefs_in(&spot.text).chain(srcs_in(&spot.text));
        spot.leads = links.map(str::to_owned).collect();
    }
    for name in ["href", "src", "poster", "part", "form"] {
        spot.leads.extend(string(name).map(str::to_owned));
    }
    let decoration = node.props.get("decorative") == Some(&Value::Bool(true));
    let bound = node.binding.is_some();
    spot.bare = (rich && img_without_alt(&spot.text))
        || (node.kind == "image"
            && !decoration
            && !bound
            && string("src").is_some_and(|src| !src.is_empty())
            && string("alt").unwrap_or_default().is_empty());
    spot.line = Some(describe(node, names).0);
    out.push(spot);
    let own = node.props.get("own").and_then(Value::as_object);
    for said in own.into_iter().flat_map(|own| own.values()) {
        let string = |name: &str| said[name].as_str().unwrap_or_default();
        let mut spot = Spot::of(of, "own", string("text"));
        spot.rich = spot.text.contains('<');
        let links = hrefs_in(&spot.text).chain(srcs_in(&spot.text));
        let all = links.chain([string("href"), string("src")]);
        spot.leads = all.map(str::to_owned).collect();
        out.push(spot);
    }
    if let Some(fields) = node.props.get(gesso_core::addons::FIELDS) {
        gesso_core::addons::each(fields, &mut |key, value| {
            let mut spot = Spot::of(of, gesso_core::addons::FIELDS, value);
            if matches!(key, "href" | "src") {
                spot.leads = vec![value.to_owned()];
            }
            out.push(spot);
        });
    }
    for name in ["alt", "href"] {
        if let Some(said) = string(name).filter(|said| !said.is_empty()) {
            out.push(Spot::of(of, name, said));
        }
    }
    for child in &node.children {
        spots_of(child, refs, names, out);
    }
}

fn strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Number(number) => out.push(number.to_string()),
        Value::Array(all) => all.iter().for_each(|one| strings(one, out)),
        Value::Object(all) => all.values().for_each(|one| strings(one, out)),
        Value::Bool(_) | Value::Null => {}
    }
}

/// Everything of a page or an entry that can be found.
fn spots(doc: &Doc, names: &Names) -> Vec<Spot> {
    let mut out = Vec::new();
    let node = doc.node();
    let (slug, seo) = match doc {
        Doc::Page(page) => {
            out.push(Spot::of("", "title", &page.title));
            (&page.slug, &page.seo)
        }
        Doc::Item { item, .. } => (&item.slug, &item.seo),
    };
    if !matches!(doc, Doc::Page(page) if !page.has_address()) {
        out.push(Spot::of("", "slug", slug));
        for (key, name) in [("description", "description"), ("title", "search_title")] {
            if let Some(said) = seo.get(key).and_then(Value::as_str) {
                out.push(Spot::of("", name, said));
            }
        }
        if let Some(image) = seo.get("image").and_then(Value::as_str) {
            let mut spot = Spot::of("", text::SHARED_PICTURE, "");
            spot.leads.push(image.to_owned());
            out.push(spot);
        }
    }
    let fields = fields_of(names, doc);
    if fields.is_empty() {
        let refs = Refs::of(&node);
        for child in &node.children {
            spots_of(child, &refs, names, &mut out);
        }
        return out;
    }
    for field in fields {
        let Some(value) = node.props.get(&field.key) else {
            continue;
        };
        let mut all = Vec::new();
        strings(value, &mut all);
        let ty = field.field_type;
        for said in all {
            let mut spot = Spot::of(&field.key, "", "");
            if ty == FieldType::RichText {
                let links = hrefs_in(&said).chain(srcs_in(&said));
                spot.leads = links.map(str::to_owned).collect();
                spot.bare = img_without_alt(&said);
                spot.rich = true;
            } else {
                spot.leads.push(said.clone());
            }
            let kind = matches!(
                ty,
                FieldType::Image
                    | FieldType::File
                    | FieldType::Gallery
                    | FieldType::Reference
                    | FieldType::MultiRef
            );
            if kind {
                let shown = super::outline::field_value(ty, &Value::from(said), names);
                spot.line = Some(shown);
            } else {
                spot.text = said;
            }
            out.push(spot);
        }
    }
    out
}

struct Finder<'a> {
    ask: Ask<'a>,
    query: Option<Query>,
    aim: Option<Aim>,
    /// Name of the site for its own full addresses.
    domain: Option<String>,
}

impl Finder<'_> {
    /// The line of a place, when it is what was asked for.
    fn line(&self, spot: &Spot) -> Option<String> {
        if self.ask.missing == Some(Missing::Alt) && !spot.bare {
            return None;
        }
        let domain = self.domain.as_deref();
        if let Some(aim) = &self.aim {
            if !spot.leads.iter().any(|href| aim.is_at(href, domain)) {
                return None;
            }
        }
        let found = match &self.query {
            None => None,
            Some(query) => {
                let one = Text {
                    text: &spot.text,
                    rich: spot.rich,
                    rank: Rank::Text,
                };
                let (_, place) = query.best([one])?;
                if place.rank == Rank::Apart {
                    return None;
                }
                Some(format!("{}{}{}", place.before, place.found, place.after))
            }
        };
        let words = |text: &str| match spot.name.as_str() {
            "" => text.to_owned(),
            name => format!("{name} {text}"),
        };
        Some(match (found, &spot.line) {
            (Some(found), Some(line)) if !spot.rich => {
                let kind = line.split(' ').next().unwrap_or_default();
                format!("{kind} {}", quoted(&found))
            }
            (Some(found), _) => words(&quoted(&found)),
            (None, Some(line)) => say::clip(line, LINE),
            (None, None) if spot.rich => {
                let plain = gesso_core::content::value::plain_text(&spot.text);
                words(&quoted(&say::clip(plain.trim(), 80)))
            }
            (None, None) => words(&quoted(&say::clip(&spot.text, 80))),
        })
    }

    /// Whether each place is asked for something, or only the whole page.
    fn asks_places(&self) -> bool {
        self.query.is_some() || self.aim.is_some() || self.ask.missing == Some(Missing::Alt)
    }
}

fn refuse(what: impl Into<String>) -> Refusal {
    Refusal::new(Code::ValueRefused, what)
}

/// What a page, an entry, a file or an address elsewhere is linked with.
async fn aim(conn: &mut SqliteConnection, names: &mut Names, to: &str) -> Result<Aim, Problem> {
    let to = to.trim();
    let mut aim = Aim::default();
    let scheme = |to: &str| {
        let (scheme, _) = to.split_once(':')?;
        let plain = scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'+');
        (!scheme.is_empty() && plain).then_some(())
    };
    let thing = address::parse(to).thing;
    match address::find(conn, names, thing).await {
        Ok(Thing::File(id)) => aim.id = Some(id),
        Ok(Thing::Doc(target)) => {
            aim.paths.extend(address::link_to(conn, &target).await?);
            if let Some(doc) = Doc::get_in(conn, &target).await? {
                // The old address answers until the new one is published.
                if let Some(live) = doc.live_in(conn).await? {
                    let old = match (&live, &doc) {
                        (Doc::Page(live), Doc::Page(_)) if live.has_address() => {
                            Some(format!("/{}", live.slug))
                        }
                        (Doc::Item { item: live, .. }, Doc::Item { item, .. }) => {
                            let end = format!("/{}", item.slug);
                            let new = aim.paths.first();
                            let stem = new.and_then(|path| path.strip_suffix(&end));
                            stem.map(|stem| format!("{stem}/{}", live.slug))
                        }
                        _ => None,
                    };
                    aim.paths.extend(old);
                    aim.paths.sort();
                    aim.paths.dedup();
                }
            }
            aim.id = Some(target.id);
        }
        Err(Problem::Refused(refusal)) => {
            if scheme(to).is_some() {
                aim.url = Some(to.trim_end_matches('/').to_owned());
            } else if thing.starts_with('/') && !thing.starts_with("/media/") {
                // Nothing is there any more, and something may lead there still.
                let path = thing.trim_end_matches('/');
                aim.paths.push(path.to_owned());
            } else {
                return Err(refusal.into());
            }
        }
        Err(broken) => return Err(broken),
    }
    Ok(aim)
}

/// `2.01HSTV….3`: the kind, the page or entry, and how many of its places were
/// in the answer.
struct Cursor {
    kind: usize,
    id: String,
    seen: usize,
}

impl Cursor {
    fn read(raw: &str) -> Option<Self> {
        let mut parts = raw.trim().split('.');
        let kind = parts
            .next()?
            .parse()
            .ok()
            .filter(|kind| *kind < ORDER.len())?;
        let id = parts.next()?.to_owned();
        let seen = parts.next()?.parse().ok()?;
        let plain = id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric());
        (plain && parts.next().is_none()).then_some(Self { kind, id, seen })
    }

    fn text(&self) -> String {
        format!("{}.{}.{}", self.kind, self.id, self.seen)
    }
}

/// The lines so far.
struct Page {
    out: Vec<String>,
    chars: usize,
    most: usize,
}

impl Page {
    /// False when there is no room for this one.
    fn add(&mut self, line: String) -> bool {
        let long = line.chars().count() + 1;
        if self.out.len() >= self.most || self.chars + long > MAX_CHARS - REST {
            return false;
        }
        self.chars += long;
        self.out.push(line);
        true
    }
}

/// The answer to `find_content`.
pub(crate) async fn find(
    conn: &mut SqliteConnection,
    names: &mut Names,
    ask: Ask<'_>,
) -> Result<String, Problem> {
    let filled = |part: Option<&str>| part.is_some_and(|part| !part.trim().is_empty());
    let only_media = (ask.within).is_some_and(|part| part.trim().trim_matches('/') == "media");
    let in_part = filled(ask.within) || ask.status.is_some();
    let (found, next) = search(conn, names, ask).await?;
    let mut out = match found.is_empty() {
        true if next.is_none() => text::NONE.to_owned(),
        _ => found.join("\n"),
    };
    if let Some(next) = next {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&text::more(found.len(), &next.text()));
    }
    let left = match (only_media, in_part) {
        (true, _) => text::ONLY_MEDIA,
        (_, true) => text::LEFT_OUT_PART,
        _ => text::LEFT_OUT,
    };
    Ok(format!("{out}\n{left}"))
}

/// What leads to this page or entry: the menu, and the addresses of pages and
/// entries, once each.
pub(super) async fn leading_to(
    conn: &mut SqliteConnection,
    names: &mut Names,
    address: &str,
) -> Result<Vec<String>, DbError> {
    let ask = Ask {
        links_to: Some(address),
        limit: MOST,
        ..Ask::default()
    };
    let found = match search(conn, names, ask).await {
        Ok((found, _)) => found,
        Err(Problem::Broken(error)) => return Err(error),
        Err(Problem::Refused(_)) => return Ok(Vec::new()),
    };
    let mut out: Vec<String> = Vec::new();
    for line in &found {
        let Some((place, _)) = line.split_once("  ") else {
            continue;
        };
        let place = match place {
            text::MENU => super::say::whole::THE_MENU,
            place => place.split('#').next().unwrap_or(place),
        };
        if place != address && !out.iter().any(|known| known == place) {
            out.push(place.to_owned());
        }
    }
    Ok(out)
}

/// The lines of an answer, and where the next one goes on.
async fn search(
    conn: &mut SqliteConnection,
    names: &mut Names,
    ask: Ask<'_>,
) -> Result<(Vec<String>, Option<Cursor>), Problem> {
    let site_id = names.site.clone();
    let site = sites::get_in(conn, &site_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let zone = site.time_zone();
    let query = match ask.text.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => {
            Some(Query::read(text).ok_or_else(|| refuse(text::TOO_SHORT).allowed(text::LENGTH))?)
        }
        None => None,
    };
    let aim = match ask.links_to.map(str::trim).filter(|to| !to.is_empty()) {
        Some(to) => Some(aim(conn, names, to).await?),
        None => None,
    };
    let within = ask.within.map(str::trim).filter(|part| !part.is_empty());
    let only_media = within.is_some_and(|part| part.trim_matches('/') == "media");
    let part = match within {
        None => None,
        Some(_) if only_media => None,
        Some(path) if path.starts_with('/') => Some(Within::Path(path.trim_matches('/'))),
        Some(slug) => {
            let slug = slug.trim_matches('/');
            let known: Vec<&str> = (names.schema.collections.iter())
                .map(|shape| shape.collection.slug.as_str())
                .collect();
            if !known.contains(&slug) {
                return Err(Refusal::new(Code::UnknownKind, say::whole::no_kind(slug))
                    .allowed(text::parts(&known))
                    .into());
            }
            Some(Within::Collection(slug))
        }
    };
    let nothing_asked = query.is_none() && aim.is_none() && ask.missing.is_none();
    if nothing_asked && within.is_none() && ask.status.is_none() {
        return Err(refuse(text::NOTHING_ASKED).allowed(text::FILTERS).into());
    }
    let start = match ask.after.map(str::trim).filter(|after| !after.is_empty()) {
        Some(after) => {
            Cursor::read(after).ok_or_else(|| refuse(text::CURSOR).next(text::CURSOR_NEXT))?
        }
        None => Cursor {
            kind: 0,
            id: String::new(),
            seen: 0,
        },
    };
    let mut needles = aim.as_ref().map(Aim::needles).unwrap_or_default();
    if aim.is_none() && ask.missing == Some(Missing::Alt) {
        needles = vec!["\"image\"".into(), "<img".into()];
    }
    let finder = Finder {
        domain: Some(site.domain.as_str())
            .filter(|domain| !domain.is_empty())
            .map(|domain| {
                let domain = domain.split("://").last().unwrap_or(domain);
                domain.strip_prefix("www.").unwrap_or(domain).to_owned()
            }),
        query,
        aim,
        ask,
    };
    let languages = Languages::of(&site.settings);
    if ask.missing == Some(Missing::Translation) {
        // Refused on a site with one.
        super::translate::language(&languages, Some(languages.main()))?;
    }
    let folders: Vec<String> = match ask.missing {
        Some(Missing::Translation) => {
            let more = languages.more().iter();
            more.map(|lang| gesso_core::languages::folder(lang))
                .collect()
        }
        _ => Vec::new(),
    };
    let mut page = Page {
        out: Vec::new(),
        chars: 0,
        most: ask.limit.clamp(1, MOST),
    };
    let mut room = READ;
    let mut next = None;
    'kinds: for (at, kind) in ORDER.into_iter().enumerate().skip(start.kind) {
        let begun = at == start.kind;
        if only_media && kind != Kind::Media {
            continue;
        }
        if kind == Kind::Menu {
            if within.is_some() || ask.status.is_some() || ask.missing.is_some() {
                continue;
            }
            let skip = if begun { start.seen } else { 0 };
            let all = frame(conn, &site_id, &finder).await?;
            for (seen, line) in all.into_iter().enumerate().skip(skip) {
                if !page.add(line) {
                    next = Some(Cursor {
                        kind: at,
                        id: String::new(),
                        seen,
                    });
                    break 'kinds;
                }
            }
            continue;
        }
        let mut after = match begun {
            true => start.id.clone(),
            false => String::new(),
        };
        let skip = if begun { start.seen } else { 0 };
        if skip > 0 {
            // The rest of the page that the last answer ended in.
            let row = again(conn, &site_id, kind, &after).await?;
            if let Some(row) = row {
                let lines = lines(conn, names, &finder, kind, &row, &zone).await?;
                for (seen, line) in lines.into_iter().enumerate().skip(skip) {
                    if !page.add(line) {
                        next = Some(Cursor {
                            kind: at,
                            id: after,
                            seen,
                        });
                        break 'kinds;
                    }
                }
            }
        }
        loop {
            let scan = Scan {
                site_id: &site_id,
                kind,
                within: part,
                status: ask.status,
                no_description: ask.missing == Some(Missing::Description),
                not_in: &folders,
                query: finder.query.as_ref(),
                needles: match kind {
                    Kind::Media => &[],
                    _ => &needles,
                },
                after: &after,
            };
            // Some of them will have nothing after all.
            let found = scan::scan_in(conn, &scan, page.most, &mut room).await?;
            for row in &found.rows {
                let mut lines = lines(conn, names, &finder, kind, row, &zone).await?;
                if !folders.is_empty() {
                    let target = target_of(kind, &row.id);
                    let gap = super::translate::missing(conn, &languages, &target).await?;
                    for line in &mut lines {
                        line.push_str(&format!("  {gap}"));
                    }
                }
                for (seen, line) in lines.into_iter().enumerate() {
                    if !page.add(line) {
                        // With nothing of it in this answer, it is the next.
                        let id = if seen == 0 { &after } else { &row.id };
                        next = Some(Cursor {
                            kind: at,
                            id: id.clone(),
                            seen,
                        });
                        break 'kinds;
                    }
                }
                after.clone_from(&row.id);
                room = room.saturating_sub(LOOK);
            }
            let Some(last) = found.next else {
                break;
            };
            after = last;
            if room == 0 {
                next = Some(Cursor {
                    kind: at,
                    id: after,
                    seen: 0,
                });
                break 'kinds;
            }
        }
    }
    Ok((page.out, next))
}

/// A page or an entry that was found before, if it is there still.
async fn again(
    conn: &mut SqliteConnection,
    site: &str,
    kind: Kind,
    id: &str,
) -> Result<Option<scan::Row>, DbError> {
    let row = |changed| scan::Row {
        id: id.to_owned(),
        changed,
    };
    if kind == Kind::Media {
        return Ok(Some(row(false)));
    }
    let target = target_of(kind, id);
    let there = Doc::get_in_site(conn, site, &target).await?.is_some();
    let settled = standing::settled_in(conn, &target).await?;
    Ok(there.then(|| row(!settled)))
}

fn target_of(kind: Kind, id: &str) -> Target {
    match kind {
        Kind::Item => Target::item(id),
        _ => Target::page(id),
    }
}

/// The matches in the menu, the header, the footer and the redirects.
async fn frame(
    conn: &mut SqliteConnection,
    site: &str,
    finder: &Finder<'_>,
) -> Result<Vec<String>, DbError> {
    let look = appearance::load_in(conn, site).await?;
    let mut spots = Vec::new();
    for entry in &look.links {
        let mut spot = Spot::of(text::MENU, "", &entry.label);
        spot.leads.push(entry.href.clone());
        spot.line = Some(format!("{} -> {}", quoted(&entry.label), entry.href));
        spots.push(spot);
        spots.push(Spot::of(text::MENU, "href", &entry.href));
    }
    // Whether there is a switch is no text of the site.
    let settings = look.settings().into_iter();
    for one in settings.filter(|one| one.name != appearance::SWITCH) {
        let at = one.name.split('.').next().unwrap_or_default();
        if let (Some(value), "header" | "footer") = (one.value, at) {
            let mut spot = Spot::of(&one.name, "", &value);
            spot.leads.push(value);
            spots.push(spot);
        }
    }
    for part in look.parts_around() {
        let mut spot = Spot::of(text::EVERY_PAGE, text::PART_AROUND, "");
        spot.leads.push(part);
        spots.push(spot);
    }
    let mut out: Vec<String> = Vec::new();
    for spot in &spots {
        if let Some(line) = finder.line(spot) {
            out.push(format!("{}  {line}", spot.of));
        }
    }
    if let Some(id) = finder.aim.as_ref().and_then(|aim| aim.id.as_deref()) {
        if finder.query.is_none() {
            let olds = redirects::to_in(conn, site, id).await?;
            out.extend(olds.iter().map(|old| text::redirect(old)));
        }
    }
    Ok(out)
}

/// The matches in one page, entry or file, a line for each.
async fn lines(
    conn: &mut SqliteConnection,
    names: &mut Names,
    finder: &Finder<'_>,
    kind: Kind,
    row: &scan::Row,
    zone: &gesso_core::zone::Zone,
) -> Result<Vec<String>, Problem> {
    if kind == Kind::Media {
        names.learn(conn, &row.id).await?;
        let file = names.file(&row.id);
        return Ok(file
            .map(|file| file_lines(finder, file))
            .unwrap_or_default());
    }
    let target = target_of(kind, &row.id);
    let Some(draft) = Doc::get_in(conn, &target).await? else {
        return Ok(Vec::new());
    };
    let live = match row.changed {
        true => draft.live_in(conn).await?,
        false => None,
    };
    for doc in std::iter::once(&draft).chain(&live) {
        read::learn(conn, names, doc, &doc.node()).await?;
    }
    let address = address::of(conn, &draft).await?;
    let standing = standing::of(conn, &target).await?.unwrap_or_default();
    let state = read::state(&standing, zone);
    if !finder.asks_places() {
        let title = read::called(conn, &target).await?.unwrap_or_default().1;
        return Ok(vec![format!("{address}  {}  {state}", quoted(&title))]);
    }
    let all = |doc: &Doc| -> Vec<(String, String)> {
        let mut seen = BTreeSet::new();
        spots(doc, names)
            .iter()
            .filter_map(|spot| Some((spot, finder.line(spot)?)))
            .map(|(spot, line)| {
                let at = match spot.of.as_str() {
                    "" => address.clone(),
                    of => format!("{address}#{of}"),
                };
                (at, line)
            })
            .filter(|one| seen.insert(one.clone()))
            .collect()
    };
    let drafts = all(&draft);
    let lives = live.as_ref().map(&all);
    let mut out = Vec::new();
    for one in &drafts {
        let only = lives.as_ref().is_some_and(|live| !live.contains(one));
        let only = if only { text::ONLY_DRAFT } else { "" };
        out.push(format!("{}  {}  {state}{only}", one.0, one.1));
    }
    for one in lives.iter().flatten() {
        if !drafts.contains(one) {
            out.push(format!("{}  {}  {state}{}", one.0, one.1, text::ONLY_LIVE));
        }
    }
    Ok(out)
}

fn file_lines(finder: &Finder<'_>, file: &File) -> Vec<String> {
    let mut out = Vec::new();
    // Nothing leads from a file to somewhere else.
    if finder.aim.is_some() || finder.ask.status.is_some() {
        return out;
    }
    let image = file.kind == "image";
    if finder.ask.missing == Some(Missing::Alt) && !(image && file.alt.is_empty()) {
        return out;
    }
    let alt = match (image, file.alt.as_str()) {
        (false, _) => String::new(),
        (true, "") => format!("  {}", say::NO_ALT),
        (true, alt) => format!("  alt={}", quoted(alt)),
    };
    let line = format!(
        "{}  {} {}{alt}",
        file.address,
        file.kind,
        quoted(&file.name)
    );
    match &finder.query {
        None => out.push(line),
        Some(query) => {
            let texts = [&file.name, &file.alt].map(|text| Text {
                text,
                rich: false,
                rank: Rank::Text,
            });
            let place = query.best(texts);
            out.extend(
                place
                    .filter(|(_, place)| place.rank != Rank::Apart)
                    .map(|_| line),
            );
        }
    }
    out
}
