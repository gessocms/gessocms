//! What to look at in the drafts that can go out together with another one.
//! They get the same checks as a draft that goes out alone, all on one reading
//! of the site, so twenty of them take hardly longer than one.

use super::super::parallel_each;
use super::samples::Trade;
use super::*;
use gesso_core::content::Collection;
use regex::Regex;
use serde_json::Map;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// Domains reserved for examples, and one account that an earlier starter
/// embedded.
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
    row: Option<Arc<Row>>,
    /// Where visitors would find it, without the outer slashes.
    path: Option<String>,
    found: Vec<Finding>,
    /// Paths of the site that it links to.
    links: BTreeSet<String>,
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
                    row = Row::new(stored).ok().map(Arc::new);
                    path = (offer.kind == "page").then(|| page.slug.clone());
                    out.uses.extend(row.iter().map(|row| row.uses.clone()));
                }
                Doc::Item { item, .. } => {
                    let of = |s: &&Shape| s.collection.id == item.collection_id;
                    if let Some(Shape { collection, .. }) = schema.iter().find(of) {
                        path = collection.path_of(&item.slug);
                        let all = &Reach::Everywhere;
                        let draft = bound::sample(conn, all, collection, "", Some(id)).await?;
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
                links: BTreeSet::new(),
            });
        }
        Ok(out)
    }
}

/// Say in each of `offers` what to look at. `next` is the page that goes out in
/// any case, if it is one.
pub(super) async fn look(
    state: &AppState,
    user: &AuthUser,
    going: Going<'_>,
    next: Option<&Row>,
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
    let live = published::filled_in(&mut conn, going.site).await?;
    drop(conn);
    for read in &mut all {
        read.found = refusals(state, &read.doc).await?;
        read.found.extend(deleted_files(state, &read.doc).await?);
    }

    let mut designs = published::template_rows(pool, going.site).await?;
    designs.retain(|(id, _)| items.iter().any(|(collection, _)| collection == id));
    let designs = blocking(move || designs_of(designs))
        .await
        .map_err(broken)?;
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
        all_drafts: false,
        out: Some(&state.public_dir),
        near: Some(Nearby::new(going.site, false, next)),
        part: None,
        instead: crate::publish::Instead::default(),
    };
    let site = Site::load(pool, site, &[], &designs, ask)
        .await
        .map_err(broken)?;
    let trade = site.trade();
    let shown = all.iter().map(|read| {
        let what = match &read.row {
            Some(row) => Which::Page(row.clone()),
            None => Which::Item(read.doc.id().to_owned()),
        };
        let path = read.path.clone().unwrap_or_default();
        Wanted {
            what,
            path,
            number: 1,
        }
    });
    // A design has no page of its own.
    let has_page = |read: &Read| read.path.is_some();
    let shown = shown.zip(&all).filter(|(_, read)| has_page(read));
    let shown = shown.map(|(shown, _)| shown).collect();
    let (site, filled) = site.fill(shown, Vec::new()).await.map_err(broken)?;
    let going_in = going.collection.map(str::to_owned);
    let (mut all, near) = blocking(move || {
        let desk = Desk {
            site: &site,
            live: &live,
            filled: going_in.as_deref(),
        };
        let mut filled = filled.into_iter();
        let pages: Vec<Option<Filled>> = (all.iter())
            .map(|read| has_page(read).then(|| filled.next().flatten()).flatten())
            .collect();
        let each: Vec<(&Read, Option<Filled>)> = all.iter().zip(pages).collect();
        let looked = parallel_each(&each, |(read, filled)| match &read.row {
            Some(row) => desk.page(read, row, filled.as_ref()),
            None => desk.item(read, filled.as_ref()),
        });
        for (read, looked) in all.iter_mut().zip(looked) {
            let (found, links) = looked?;
            read.found.extend(found);
            read.links = links;
        }
        site.texts.check()?;
        Ok((all, site.near))
    })
    .await
    .map_err(broken)?;

    let mut near = near.ok_or_else(ApiError::internal)?;
    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    let links = all.iter().flat_map(|read| &read.links);
    near.look(&mut conn, links.map(String::as_str)).await?;
    for read in &mut all {
        others(&mut conn, &going, &schema, &near, read).await?;
        let open = super::left_open(&mut conn, &read.doc).await?;
        read.found.extend(open);
        let lacks = super::translated::lacks(&mut conn, &read.doc).await?;
        read.found.extend(lacks);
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
    let mut parts = HashMap::new();
    for mut read in all {
        let offer = &mut offers[read.at];
        // The same rule as on the way of a new site to its first visitors. What
        // stands on every page is asked about with the page that takes these
        // along. An item of the example is somebody else's as a whole.
        let made_up = match &read.doc {
            Doc::Page(page) => {
                let mut left = crate::samples::on_page(&mut conn, page, trade, &mut parts).await?;
                let live = match offer.public {
                    true => read.doc.live_in(&mut conn).await?,
                    false => None,
                };
                // Visitors have read what stands there already.
                if let Some(Doc::Page(live)) = live {
                    let known = crate::samples::in_page(&live, trade);
                    left.retain(|one| !known.contains(one));
                    let tree = serde_json::to_value(&live.tree).map_err(DbError::from)?;
                    let tree = gesso_core::changes::merge_extras_into_tree(&tree, &live.seo);
                    let mut seen = Vec::new();
                    let template = read.path.is_none();
                    written(&tree, &live.title, &live.seo, template, trade, &mut seen);
                    for f in &mut read.found {
                        f.known = f.level != Level::Stop && f.is_in(&seen);
                    }
                }
                left.iter().any(|left| left.holds)
            }
            Doc::Item { .. } => {
                (read.found.iter()).any(|f| matches!(&*f.code, "sample_address" | "sample_fact"))
            }
        };
        let keeps = |f: &Finding| f.level == Level::Stop || f.code == "open_place";
        let held = held(&mut conn, &user.0.user_id, &read.doc.target()).await?;
        offer.ready = !held.is_held() && !made_up && !read.found.iter().any(keeps);
        offer.unread_by = held.unread_by;
        offer.waiting = held.waiting;
        offer.review = held.review;
        offer.findings = read.found;
        offer.release = releases::belongs_in(&mut conn, &read.doc.target()).await?;
        offer.suggested &= offer.release.is_none();
    }
    led_to(&mut conn, going.site, offers).await?;
    Ok(())
}

/// The menu of another language is the one of the main language, translated: it
/// leads to a page when that one leads to what the page translates.
async fn led_to(conn: &mut SqliteConnection, site: &str, offers: &mut [Offer]) -> Res<()> {
    let all = translations::languages_in(conn, site).await?;
    for offer in offers.iter_mut().filter(|offer| offer.kind == "page") {
        let path = offer.path.as_deref().unwrap_or_default().trim_matches('/');
        if all.folder(all.at(path)).is_none() {
            continue;
        }
        let group = translations::group_in(conn, &offer.id).await?;
        let main = group.iter().find(|one| one.lang == all.main());
        let main = match main {
            Some(main) => gesso_db::pages::get_in(conn, &main.target.id).await?,
            None => None,
        };
        let led = match main {
            Some(main) => crate::appearance::in_menu(conn, site, &main.slug).await? == Some(true),
            None => false,
        };
        offer.in_menu |= led || all.bare(path).is_empty();
    }
    Ok(())
}

type Looked = Result<(Vec<Finding>, BTreeSet<String>), PublishError>;

/// Everything that is read to look at the drafts.
struct Desk<'a> {
    site: &'a Site,
    /// Ids of the collections that visitors see something of.
    live: &'a HashSet<String>,
    /// Id of a collection that gets an item in the same step.
    filled: Option<&'a str>,
}

impl Desk<'_> {
    fn page(&self, read: &Read, row: &Row, filled: Option<&Filled>) -> Looked {
        let mut found = Vec::new();
        let page = row.row.parse()?;
        let tree = render::tree_with_props(&page);
        let template = read.path.is_none();
        let own =
            self.site.schema.iter().find(|s| {
                template && s.collection.template_page_id.as_deref() == Some(&*row.row.id)
            });
        let own = own.map(|s| s.collection.slug.as_str());
        let trade = self.site.trade();
        written(&tree, &page.title, &page.seo, template, trade, &mut found);
        code_gone(&tree, &self.site.render, &mut found);
        broken_bindings(&tree, &self.site.schema, own, &mut found);
        // Where a relative address of a design leads depends on the item.
        let links = tree_paths(&tree, read.path.as_deref());
        if let Some(filled) = filled {
            self.empty_lists(row, &mut found);
            lists(&self.site.schema, filled, &mut found);
        }
        Ok((found, links))
    }

    fn item(&self, read: &Read, filled: Option<&Filled>) -> Looked {
        let mut found = Vec::new();
        let Doc::Item { item, .. } = &read.doc else {
            return Ok((found, BTreeSet::new()));
        };
        let Some(subject) = self.site.find(&item.id) else {
            return Ok((found, BTreeSet::new()));
        };
        quality(&subject, read.path.is_some(), filled, &mut found);
        let samples = sample_values(&subject.shape.fields, &item.data);
        found.extend(sample_note(samples));
        found.extend(made_up(
            &subject.shape.collection,
            &item.data,
            self.site.trade(),
        ));
        let (Some(path), Some(filled)) = (&read.path, filled) else {
            return Ok((found, BTreeSet::new()));
        };
        let base = &self.site.render.base_url;
        let mut own = BTreeSet::new();
        for value in subject.item.data.values() {
            written_paths(value, base, Some(path), &mut own);
        }
        lists(&self.site.schema, filled, &mut found);
        if !own.is_empty() {
            let html = self.site.html(&filled.page)?;
            let shown = linked_paths(gesso_render::own_part(&html).1, base, Some(path));
            own.retain(|path| shown.contains(path));
        }
        Ok((found, own))
    }

    /// Lists that stay empty unless some of the other drafts go out too.
    fn empty_lists(&self, row: &Row, out: &mut Vec<Finding>) {
        for slug in &row.uses.collections {
            let Some(shape) = self.site.schema.iter().find(|s| s.collection.slug == *slug) else {
                continue;
            };
            let id = shape.collection.id.as_str();
            if self.filled != Some(id) && !self.live.contains(id) {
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
    near: &Nearby,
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
        for choice in listing::choices_in(conn, going.site, &ids, &Reach::Everywhere).await? {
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
    let Dead {
        mut missing,
        hidden,
    } = Dead::among(std::mem::take(&mut read.links), near);
    for url in hidden {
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

/// Code from another service that an owner switched off or took away since.
pub(super) fn code_gone(tree: &Value, site: &gesso_render::RenderSite, out: &mut Vec<Finding>) {
    let gone = render::code_gone(tree, site);
    let message = match gone.len() {
        0 => return,
        1 => "1 block shows code from another service that is switched off or no longer in the settings, so visitors do not see it.".to_owned(),
        n => format!("{n} blocks show code from another service that is switched off or no longer in the settings, so visitors do not see them."),
    };
    let title = "Code from other services";
    out.push(Finding::new(Level::Warn, "code_gone", title, message).nodes(gone));
}

/// What the blocks and the search settings of a page say by themselves.
pub(super) fn written(
    tree: &Value,
    title: &str,
    seo: &Map<String, Value>,
    template: bool,
    trade: Trade,
    out: &mut Vec<Finding>,
) {
    let mut add = |level, code, title, message: String, nodes: Vec<String>| {
        out.push(Finding::new(level, code, title, message).nodes(nodes));
    };
    let google = "Google and sharing";
    if !template {
        let text = |key: &str| seo.get(key).and_then(Value::as_str).unwrap_or("").trim();
        let name = Some(text("title")).filter(|t| !t.is_empty());
        let name = name.unwrap_or(title.trim());
        let long = name.encode_utf16().count();
        if name.is_empty() {
            let message = "This page has no name yet.".to_owned();
            add(Level::Note, "title", google, message, vec![]);
        } else if long > MAX_TITLE {
            let message =
                format!("The name of this page has {long} characters. Google shows about 60.");
            add(Level::Note, "title", google, message, vec![]);
        }
        if text("description").is_empty() {
            let message = "Write a short description. Google shows it below the name.".to_owned();
            add(Level::Note, "description", google, message, vec![]);
        }
        if seo.get("noindex") == Some(&Value::Bool(true)) {
            let message = "This page asks Google not to show it.".to_owned();
            add(Level::Note, "noindex", google, message, vec![]);
        }
    }
    let marks = render::marks(tree);
    let one = |of: &[String], one: &'static str, many: &'static str| match of.len() {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    if marks.headings.len() != 1 {
        let message = match marks.headings.len() {
            0 => "This page has no main heading.".to_owned(),
            n => format!("This page has {n} main headings. One is enough."),
        };
        let title = "Main heading";
        add(Level::Note, "heading", title, message, marks.headings);
    }
    if !marks.no_image.is_empty() {
        let message = one(
            &marks.no_image,
            "picture has no file yet, so visitors do not see it.",
            "pictures have no file yet, so visitors do not see them.",
        );
        add(
            Level::Warn,
            "image_missing",
            "Pictures",
            message,
            marks.no_image,
        );
    }
    if let Some(first) = marks.no_words.first() {
        let short = |text: &str| samples::shown(text, 40);
        let (entry, like) = (short(&first.entry), short(&first.like));
        let mut message = format!("“{entry}” has nothing where others say “{like}”.");
        match marks.no_words.len() - 1 {
            0 => {}
            1 => message += " 1 more text is empty.",
            n => message += &format!(" {n} more texts are empty."),
        }
        let nodes = marks.no_words.into_iter().map(|text| text.id).collect();
        add(Level::Warn, "text_empty", "Empty text", message, nodes);
    }
    if !marks.no_alt.is_empty() {
        let message = format!(
            "{} People who cannot see it miss what it shows. Pictures that only decorate need none.",
            one(&marks.no_alt, "picture has no description.", "pictures have no description.")
        );
        add(
            Level::Warn,
            "alt",
            "Describe the picture",
            message,
            marks.no_alt,
        );
    }
    if !marks.no_link.is_empty() {
        let message = one(
            &marks.no_link,
            "link or button leads nowhere yet.",
            "links or buttons lead nowhere yet.",
        );
        let title = "Links and buttons";
        add(Level::Warn, "link_empty", title, message, marks.no_link);
    }
    if !marks.no_list.is_empty() {
        let message = one(
            &marks.no_list,
            "list does not say what it shows yet, so visitors do not see it.",
            "lists do not say what they show yet, so visitors do not see them.",
        );
        add(Level::Warn, "list_unset", "Lists", message, marks.no_list);
    }
    if !marks.no_embed.is_empty() {
        let message = one(
            &marks.no_embed,
            "map, film or booking has no address yet, so visitors do not see it.",
            "maps, films or bookings have no address yet, so visitors do not see them.",
        );
        // Visitors miss nothing, and whoever left the map of a starter out
        // wants none. It waits below, for somebody who forgot it.
        let title = "Maps, films and bookings";
        add(Level::Note, "embed_empty", title, message, marks.no_embed);
    }
    if !marks.bad_embed.is_empty() {
        let message = format!(
            "{} Use a link of YouTube, Vimeo, Google Maps or Calendly.",
            one(
                &marks.bad_embed,
                "map, film or booking has an address that cannot be shown.",
                "maps, films or bookings have an address that cannot be shown.",
            )
        );
        let title = "Maps, films and bookings";
        add(Level::Warn, "embed", title, message, marks.bad_embed);
    }
    if !marks.no_video.is_empty() {
        let message = one(
            &marks.no_video,
            "video has no file yet, so visitors do not see it.",
            "videos have no file yet, so visitors do not see them.",
        );
        let title = "Videos";
        add(Level::Warn, "video_missing", title, message, marks.no_video);
    }
    if !marks.no_form.is_empty() {
        let message = one(
            &marks.no_form,
            "place for a form has no form yet, so visitors do not see it.",
            "places for a form have no form yet, so visitors do not see them.",
        );
        add(Level::Warn, "form_unset", "Forms", message, marks.no_form);
    }
    let holds = |text: &str| !samples(std::iter::once(text)).is_empty();
    let mut nodes: Vec<String> = Vec::new();
    for (id, _) in marks.words.iter().filter(|(_, text)| holds(text)) {
        if !nodes.contains(id) {
            nodes.push(id.clone());
        }
    }
    let texts = marks.words.iter().map(|(_, text)| text.as_str());
    out.extend(sample_note(samples(texts)).map(|found| found.nodes(nodes)));
    let words = marks.words.iter().map(|(id, text)| (&**id, &**text));
    // What search engines read has no block.
    let told = seo.iter().filter(|(key, _)| *key != "import");
    let told = told.filter_map(|(_, value)| Some(("", value.as_str()?)));
    let words: Vec<_> = words.chain(told).collect();
    let (found, nodes) = samples::find(words.iter().copied(), None, trade);
    out.extend((found.as_ref()).and_then(|found| samples::two_hours(found, &words)));
    out.extend(found.map(|found| found.nodes(nodes)));
}

/// What a starter made up in the fields of an item of this collection.
pub(super) fn made_up(
    collection: &Collection,
    data: &Map<String, Value>,
    trade: Trade,
) -> Option<Finding> {
    let text = |key| Some((key, data.get(key)?.as_str()?));
    let title = text(collection.title_field.as_deref().unwrap_or(samples::TITLE));
    let texts = data.keys().filter_map(|key| text(key.as_str()));
    let (found, keys) = samples::find(texts, title, trade);
    found.map(|found| found.fields(keys))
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

    #[test]
    fn a_page_is_checked_by_itself() {
        let cases = include_str!("pageChecks.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();
        for case in cases {
            let mut out = Vec::new();
            let seo = case["metadata"].as_object().unwrap();
            let template = case["template"] == true;
            let title = case["title"].as_str().unwrap();
            let trade = Trade::default();
            written(&case["root"], title, seo, template, trade, &mut out);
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
