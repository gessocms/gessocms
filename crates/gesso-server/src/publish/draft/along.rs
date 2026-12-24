//! What to look at in the drafts that can go out together with another one.
//! They get the same checks as a draft that goes out alone, all on one reading
//! of the site, so twenty of them take hardly longer than one.

use super::super::parallel_by;
use super::*;
use regex::Regex;
use serde_json::Map;
use std::sync::LazyLock;

/// Domains reserved for examples, and one account that an earlier starter
/// embedded. `leftovers.ts` in the editor looks for the same.
static SAMPLE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let hosts = r"(?:[\w.+-]+@|https?://(?:[\w-]+\.)*)(?:[\w-]+\.)*(?:example\.(?:com|net|org)|[\w-]+\.example)\b";
    Regex::new(&format!(r"(?i){hosts}|https://calendly\.com/studio-maya\b")).ok()
});

/// Longest search title that is shown whole.
const MAX_TITLE: usize = 60;

/// What goes out in any case.
pub(super) struct Going<'a> {
    pub site: &'a str,
    pub ids: &'a [String],
    /// Id of the collection they are items of.
    pub collection: Option<&'a str>,
}

/// A draft that is offered, and what is found in it.
struct Read {
    /// Place among the offers.
    at: usize,
    doc: Doc,
    /// Of a page or a design. Nothing when it cannot be read, which is said
    /// when it is opened.
    row: Option<Row>,
    /// Where visitors would find it, without the outer slashes.
    path: Option<String>,
    found: Vec<Finding>,
    dead: Dead,
}

/// The drafts, their items as they would be once published, and what they show.
#[derive(Default)]
struct Batch {
    all: Vec<Read>,
    items: Vec<(String, PublishedItem)>,
    uses: Vec<Uses>,
}

impl Batch {
    async fn read(conn: &mut SqliteConnection, schema: &[Shape], offers: &[Offer]) -> Res<Self> {
        let mut out = Self::default();
        for (at, offer) in offers.iter().enumerate() {
            let id = &offer.id;
            let target = match offer.kind {
                "item" => Target::item(id),
                _ => Target::page(id),
            };
            // Somebody deleted it a moment ago.
            let Some(doc) = Doc::get_in(conn, &target).await? else {
                continue;
            };
            let (mut row, mut path) = (None, None);
            match &doc {
                Doc::Page(page) => {
                    let mut stored = as_row(page)?;
                    parts::place_in(
                        &mut *conn,
                        &page.site_id,
                        std::iter::once(&mut stored),
                        parts::Version::Next,
                    )
                    .await?;
                    row = Row::new(stored).ok();
                    path = (offer.kind == "page").then(|| page.slug.clone());
                    out.uses.extend(row.iter().map(|row| row.uses.clone()));
                }
                Doc::Item { item, .. } => {
                    let of = |s: &&Shape| s.collection.id == item.collection_id;
                    if let Some(Shape { collection, .. }) = schema.iter().find(of) {
                        path = collection.path_of(&item.slug);
                        let draft = bound::sample(conn, collection, Some(id)).await?;
                        let draft = draft.map(|(draft, _)| (collection.id.clone(), draft));
                        out.items.extend(draft);
                        out.uses.push(Uses {
                            collections: vec![collection.slug.clone()],
                            ..Uses::default()
                        });
                    }
                }
            }
            out.all.push(Read {
                at,
                doc,
                row,
                path,
                found: Vec::new(),
                dead: Dead::default(),
            });
        }
        Ok(out)
    }
}

/// Say in each of `offers` what to look at. `rows` are the live pages, when
/// they are at hand.
pub(super) async fn look(
    state: &AppState,
    going: Going<'_>,
    rows: Option<Vec<Row>>,
    offers: &mut [Offer],
) -> Res<()> {
    if offers.is_empty() {
        return Ok(());
    }
    let pool = &state.pool;
    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    let schema = published::site_schema_in(&mut conn, going.site).await?;
    let site = gesso_db::sites::get_in(&mut conn, going.site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let Batch {
        mut all,
        items,
        uses,
    } = Batch::read(&mut conn, &schema, offers).await?;
    drop(conn);
    for read in &mut all {
        read.found = refusals(state, &read.doc).await?;
        read.found.extend(deleted_files(state, &read.doc).await?);
    }

    let live = match &rows {
        Some(_) => Vec::new(),
        None => published::list_rows(pool, going.site).await?,
    };
    let mut designs = published::template_rows(pool, going.site).await?;
    designs.retain(|(id, _)| items.iter().any(|(collection, _)| collection == id));
    let (rows, designs) = blocking(move || {
        let read = rows_of(&live)?;
        Ok((rows.unwrap_or(read), designs_of(designs)?))
    })
    .await
    .map_err(broken)?;
    let paths = Paths::load(state, going.site, &rows, None).await?;
    let drafts: BTreeSet<String> = items.iter().map(|(_, item)| item.id.clone()).collect();
    let only: Vec<&Uses> = (uses.iter())
        .chain(designs.iter().map(|(_, row)| &row.uses))
        .collect();
    let ask = Ask {
        base_url: None,
        default_url: state.config.site_url.as_deref(),
        pretty: false,
        media_dir: Some(&state.media_dir),
        only: Some(&only),
        drafts: items,
        stand_ins: false,
        out: None,
    };
    let site = Site::load(pool, site, &rows, &designs, ask)
        .await
        .map_err(broken)?;
    let filled = going.collection.map(str::to_owned);
    let mut all = blocking(move || {
        let desk = Desk {
            site: &site,
            paths: &paths,
            drafts: &drafts,
            filled: filled.as_deref(),
        };
        let looked = parallel_by(1, &all, |read| match &read.row {
            Some(row) => desk.page(read, row),
            None => desk.item(read),
        });
        for (read, looked) in all.iter_mut().zip(looked) {
            let (found, dead) = looked?;
            read.found.extend(found);
            read.dead = dead;
        }
        Ok(all)
    })
    .await
    .map_err(broken)?;

    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    for read in &mut all {
        others(&mut conn, &going, &schema, read).await?;
        for f in &mut read.found {
            // Any item of the collection fills its list.
            if f.code == "list_drafts" {
                let of = |offer: &&Offer| f.fields.iter().any(|id| offer.of.as_ref() == Some(id));
                f.drafts = offers.iter().filter(of).map(|o| o.id.clone()).collect();
                f.fields.clear();
            }
        }
        read.found.sort_by_key(|f| f.level);
    }
    for read in all {
        let offer = &mut offers[read.at];
        let keeps = |f: &Finding| f.level == Level::Stop || f.code == "sample_address";
        offer.ready = !read.found.iter().any(keeps);
        offer.findings = read.found;
    }
    Ok(())
}

type Looked = Result<(Vec<Finding>, Dead), PublishError>;

/// Everything that is read to look at the drafts.
struct Desk<'a> {
    site: &'a Site,
    paths: &'a Paths,
    /// Ids of the items among them. They are read with those that are live.
    drafts: &'a BTreeSet<String>,
    /// Id of a collection that gets an item in the same step.
    filled: Option<&'a str>,
}

impl Desk<'_> {
    fn page(&self, read: &Read, row: &Row) -> Looked {
        let mut found = Vec::new();
        let page = row.row.parse()?;
        let tree = render::tree_with_props(&page);
        let template = read.path.is_none();
        let own =
            self.site.schema.iter().find(|s| {
                template && s.collection.template_page_id.as_deref() == Some(&*row.row.id)
            });
        let own = own.map(|s| s.collection.slug.as_str());
        written(&tree, &page.title, &page.seo, template, &mut found);
        broken_bindings(&tree, &self.site.schema, own, &mut found);
        // Where a relative address of a design leads depends on the item.
        let links = tree_paths(&tree, read.path.as_deref());
        if let Some(path) = &read.path {
            self.empty_lists(row, &mut found);
            let resolver = self.resolver();
            let filled = self.site.page(&What::Page(row), path, 1, &resolver)?;
            lists(&self.site.schema, &filled, &mut found);
        }
        Ok((found, Dead::among(links, self.paths, self.site)))
    }

    fn item(&self, read: &Read) -> Looked {
        let mut found = Vec::new();
        let Doc::Item { item, .. } = &read.doc else {
            return Ok((found, Dead::default()));
        };
        let Some(subject) = self.site.find(&item.id) else {
            return Ok((found, Dead::default()));
        };
        quality(&subject, read.path.is_some(), &mut found);
        let samples = sample_values(&subject.shape.fields, &item.data);
        found.extend(sample_note(samples));
        let Some(path) = &read.path else {
            return Ok((found, Dead::default()));
        };
        let base = &self.site.render.base_url;
        let mut own = BTreeSet::new();
        for value in subject.item.data.values() {
            written_paths(value, base, Some(path), &mut own);
        }
        let filled = self
            .site
            .page(&What::Item(subject), path, 1, &self.resolver())?;
        lists(&self.site.schema, &filled, &mut found);
        if !own.is_empty() {
            let html = self.site.html(&filled.page)?;
            let shown = linked_paths(gesso_render::own_part(&html).1, base, Some(path));
            own.retain(|path| shown.contains(path));
        }
        Ok((found, Dead::among(own, self.paths, self.site)))
    }

    fn resolver(&self) -> Resolver<'_> {
        Resolver::new(&self.site.render.collections, &self.site.render.lang)
    }

    /// Lists that stay empty unless some of the other drafts go out too.
    fn empty_lists(&self, row: &Row, out: &mut Vec<Finding>) {
        for slug in &row.uses.collections {
            let Some(shape) = self.site.schema.iter().find(|s| s.collection.slug == *slug) else {
                continue;
            };
            let id = shape.collection.id.as_str();
            let mut read = self.site.render.collections.iter();
            let read = read.find(|c| c.slug == *slug);
            let is_live = |c: &gesso_render::Collection| {
                (c.items.iter()).any(|item| !self.drafts.contains(&item.id))
            };
            if self.filled != Some(id) && !read.is_some_and(is_live) {
                let name = [shape.collection.name.as_str()];
                // Which drafts fill it is known to the caller.
                out.push(nothing_live(name.into_iter()).fields(vec![id.to_owned()]));
            }
        }
    }
}

/// Paths of this site that the blocks of a page at `at` link to.
pub(super) fn tree_paths(tree: &Value, at: Option<&str>) -> BTreeSet<String> {
    let (hrefs, texts) = render::hrefs(tree);
    let mut paths: BTreeSet<String> = texts
        .iter()
        .flat_map(|html| linked_paths(html, "", at))
        .collect();
    paths.extend(hrefs.iter().filter_map(|href| site_path(href.trim(), "")));
    paths
}

/// What a draft names or links to that visitors do not see. Each of these goes
/// away when the other draft goes out too.
async fn others(
    conn: &mut SqliteConnection,
    going: &Going<'_>,
    schema: &[Shape],
    read: &mut Read,
) -> Res<()> {
    let goes = |id: &str| going.ids.iter().any(|own| own == id);
    if let Doc::Page(page) = &read.doc {
        let mut hidden = part_drafts(conn, page).await?;
        hidden.retain(|(id, _)| !goes(id));
        read.found.extend(hidden_parts(hidden));
    }
    if let Doc::Item { item, .. } = &read.doc {
        let of = |s: &&Shape| s.collection.id == item.collection_id;
        let Some(shape) = schema.iter().find(of) else {
            return Ok(());
        };
        let mut named: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for link in references(&shape.fields, &item.data) {
            if link.id != item.id && !goes(link.id) {
                let keys = named.entry(link.id.to_owned()).or_default();
                keys.insert(key_of(&link.field).to_owned());
            }
        }
        let ids: Vec<String> = named.keys().cloned().collect();
        for choice in listing::choices_in(conn, going.site, &ids).await? {
            if choice.state != "draft" {
                continue;
            }
            let keys = &named[&choice.id];
            let names = shape.fields.iter().filter(|f| keys.contains(&f.key));
            let message = format!(
                "“{}” is a draft. Visitors do not see it under {} until you publish it too.",
                choice.title,
                quoted(names.map(|f| f.name.as_str()))
            );
            let keys = keys.iter().cloned().collect();
            read.found.push(
                Finding::new(Level::Warn, "reference_draft", "References", message)
                    .fields(keys)
                    .drafts(vec![choice.id]),
            );
        }
        if let (Some(_), Some(design)) = (&read.path, &shape.collection.template_page_id) {
            let live: bool =
                sqlx::query_scalar("SELECT published_at IS NOT NULL FROM pages WHERE id = ?")
                    .bind(design)
                    .fetch_optional(&mut *conn)
                    .await
                    .map_err(DbError::from)?
                    .unwrap_or(true);
            if !live && !goes(design) {
                read.found
                    .push(design_is_draft(&shape.collection.name).drafts(vec![design.clone()]));
            }
        }
    }

    let title = "Links and buttons";
    let mut missing = std::mem::take(&mut read.dead.missing);
    for url in std::mem::take(&mut read.dead.hidden) {
        let there = addresses::in_the_way(conn, going.site, url.trim_matches('/'), None).await?;
        let there = there.filter(|there| !there.trashed);
        match there.and_then(|there| Some((there.id?, there.title))) {
            Some((id, _)) if goes(&id) => {}
            Some((id, name)) => {
                let message =
                    format!("It links to “{name}” ({url}), which visitors do not see yet.");
                read.found.push(
                    Finding::new(Level::Warn, "link_draft", title, message)
                        .links(vec![url])
                        .drafts(vec![id]),
                );
            }
            None => missing.push(url),
        }
    }
    read.found.extend(dead_links(missing));
    Ok(())
}

/// What the blocks and the search settings of a page say by themselves.
/// `inspectPage` in the editor says the same of the page that is open, and
/// `pageChecks.json` holds both to it.
fn written(
    tree: &Value,
    title: &str,
    seo: &Map<String, Value>,
    template: bool,
    out: &mut Vec<Finding>,
) {
    let mut add = |level, code, title, message: String| {
        out.push(Finding::new(level, code, title, message));
    };
    if !template {
        let text = |key: &str| seo.get(key).and_then(Value::as_str).unwrap_or("").trim();
        let name = Some(text("title")).filter(|t| !t.is_empty());
        let name = name.unwrap_or(title.trim());
        let long = name.encode_utf16().count() > MAX_TITLE;
        if name.is_empty() || long {
            let message = if long {
                "Consider a shorter title."
            } else {
                "Add a title."
            };
            add(Level::Note, "title", "Search title", message.into());
        }
        if text("description").is_empty() {
            let message = "Add a search summary.".to_owned();
            add(Level::Note, "description", "Meta description", message);
        }
        if seo.get("noindex") == Some(&Value::Bool(true)) {
            let message = "This page asks search engines to exclude it.".to_owned();
            add(Level::Note, "noindex", "Search visibility", message);
        }
    }
    let marks = render::marks(tree);
    let one = |n: usize, one: &'static str, many: &'static str| if n == 1 { one } else { many };
    if marks.headings != 1 {
        let message = match marks.headings {
            0 => "Add one descriptive H1.",
            _ => "Review multiple H1 headings.",
        };
        add(Level::Note, "heading", "Main heading", message.into());
    }
    if marks.no_image > 0 {
        let n = marks.no_image;
        let message = format!("{n} {} a source.", one(n, "image needs", "images need"));
        add(Level::Warn, "image_missing", "Images", message);
    } else if marks.no_alt > 0 {
        let n = marks.no_alt;
        let message = format!(
            "Review missing alt text on {n} {}. Decorative images may stay blank.",
            one(n, "image", "images")
        );
        add(Level::Warn, "alt", "Images", message);
    }
    if marks.no_link > 0 {
        let n = marks.no_link;
        let are = one(n, "destination is", "destinations are");
        let message = format!("{n} {are} missing or set to #.");
        add(Level::Warn, "link_empty", "Links and buttons", message);
    }
    let mut embeds = Vec::new();
    if marks.no_embed > 0 {
        let n = marks.no_embed;
        embeds.push(format!(
            "{n} {} no link yet and will not be published.",
            one(n, "embed has", "embeds have")
        ));
    }
    if marks.bad_embed > 0 {
        let n = marks.bad_embed;
        embeds.push(format!(
            "{n} {} that cannot be shown and will not be published. Use a YouTube, Vimeo, Google Maps or Calendly link.",
            one(n, "embed has a link", "embeds have links")
        ));
    }
    if !embeds.is_empty() {
        add(Level::Warn, "embed", "Embeds", embeds.join(" "));
    }
    out.extend(sample_note(samples(marks.words.iter().map(String::as_str))));
}

/// Addresses in `texts` that came with a starter, once each.
fn samples<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Some(sample) = &*SAMPLE else { return out };
    for text in texts {
        for found in sample.find_iter(text) {
            if !out.iter().any(|known| known == found.as_str()) {
                out.push(found.as_str().to_owned());
            }
        }
    }
    out
}

/// Those in the fields that hold an address. A text may well speak of one.
fn sample_values(fields: &[gesso_core::content::Field], data: &Map<String, Value>) -> Vec<String> {
    use gesso_core::content::FieldType::{Email, Text, Url};
    let own = fields
        .iter()
        .filter(|f| matches!(f.field_type, Email | Text | Url));
    samples(own.filter_map(|f| data.get(&f.key)?.as_str()))
}

fn sample_note(found: Vec<String>) -> Option<Finding> {
    let message = format!("Replace {} with your own.", found.join(", "));
    let title = "Sample addresses";
    (!found.is_empty()).then(|| Finding::new(Level::Warn, "sample_address", title, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The editor reads the same file: what is said about a page does not
    /// depend on whether it is the one that is open.
    #[test]
    fn a_page_is_checked_as_in_the_editor() {
        let cases = include_str!("../../../../../editor/src/pages/pageChecks.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();
        for case in cases {
            let mut out = Vec::new();
            let seo = case["metadata"].as_object().unwrap();
            let template = case["template"] == true;
            let title = case["title"].as_str().unwrap();
            written(&case["root"], title, seo, template, &mut out);
            let rows: Vec<[&str; 2]> = out.iter().map(|f| [f.title, &*f.message]).collect();
            assert_eq!(json!(rows), case["rows"], "{}", case["name"]);
        }
    }

    #[test]
    fn an_address_of_a_starter_is_not_ones_own() {
        let found = |text| samples([text].into_iter());
        assert_eq!(found("Write to Hello@Example.com."), ["Hello@Example.com"]);
        assert_eq!(
            found("https://www.shop.example/x"),
            ["https://www.shop.example"]
        );
        assert_eq!(
            found("https://calendly.com/studio-maya"),
            ["https://calendly.com/studio-maya"]
        );
        for own in [
            "ida@examples.com",
            "for example.com",
            "https://calendly.com/studio-mayan",
        ] {
            assert!(found(own).is_empty(), "{own}");
        }
    }
}
