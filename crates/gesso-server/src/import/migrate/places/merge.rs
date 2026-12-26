//! Many exports of one brand as one website.

use super::design::{decide, merge, other_words, signature, Around, Made};
use super::mask::{has_value, Mask};
use super::*;
use crate::import::migrate::markup;
use crate::import::migrate::notes::{Note, NoteKind};
use crate::import::migrate::slug::slugify;
use crate::import::migrate::theme::without_names;
use regex::Regex;
use std::sync::LazyLock;
use url::Url;

/// One website of an archive with many, and the network it belonged to.
pub struct Site {
    pub network: Option<String>,
    pub bundle: ImportBundle,
}

/// Names of pages that say where a place is.
const CONTACT: &[&str] = &[
    "contact",
    "contact-us",
    "contacts",
    "kontakt",
    "contato",
    "contacto",
    "fale-conosco",
    "location",
    "our-location",
    "find-us",
    "visit",
    "visit-us",
    "anfahrt",
    "hours",
    "opening-hours",
    "oeffnungszeiten",
    "directions",
    "impressum-kontakt",
];
/// Names of pages with one page for each service below them.
const OFFERS: &[&str] = &[
    "services",
    "our-services",
    "treatments",
    "leistungen",
    "behandlungen",
    "servicos",
    "nossos-servicos",
    "tratamentos",
    "servicios",
    "tratamientos",
    "prestations",
    "classes",
    "menu",
];

static PRICE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:price|preis|preço|precio|cost|kosten|prix|tarif)s?\s*:\s*(?P<price>.{1,58})$",
    )
    .ok()
});

/// Put the exports of one brand together. The first one alone is itself.
pub fn join(mut sites: Vec<Site>) -> Option<ImportBundle> {
    if sites.len() < 2 {
        let mut one = sites.pop()?.bundle;
        recognise(&mut one);
        return Some(one);
    }
    // The website of the brand itself is the root of the network.
    let key = |url: &str| url.trim_end_matches('/').to_lowercase();
    let at_root = |s: &Site| {
        let (Some(network), Some(url)) = (&s.network, &s.bundle.site.url) else {
            return false;
        };
        key(network) == key(url)
    };
    let networks: BTreeSet<String> = sites
        .iter()
        .filter_map(|s| s.network.as_deref().map(key))
        .collect();
    let main = match networks.len() {
        1 => sites.iter().position(at_root),
        _ => None,
    };
    let main = main.map(|at| sites.remove(at).bundle);
    let mut brand = Brand::new(main, &sites);
    let sites: Vec<ImportBundle> = sites.into_iter().map(|s| s.bundle).collect();
    brand.take(sites);
    Some(brand.finish())
}

struct Brand {
    out: ImportBundle,
    /// Notes by what they say.
    notes: BTreeMap<(NoteKind, String, String), Note>,
    paths: Taken,
    /// The part of an address each website has to itself, by its place in the
    /// list.
    slugs: Vec<String>,
}

fn host_and_path(url: &str) -> (String, String) {
    let Ok(url) = Url::parse(url) else {
        return (String::new(), String::new());
    };
    let host = url.host_str().unwrap_or("").to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    (host, url.path().trim_matches('/').to_lowercase())
}

/// `austin` of `brand.example/austin`, `austin.brand.example` and
/// `brand-austin.example`.
fn slugs(sites: &[Site]) -> Vec<String> {
    let at: Vec<(String, String)> = sites
        .iter()
        .map(|s| host_and_path(s.bundle.site.url.as_deref().unwrap_or("")))
        .collect();
    let names: Vec<&str> = sites.iter().map(|s| s.bundle.site.title.as_str()).collect();
    let common = common_words(&names);
    let hosts: BTreeSet<&str> = at.iter().map(|(h, _)| h.as_str()).collect();
    let words = |host: &str| -> Vec<String> { host.split(['.', '-']).map(str::to_owned).collect() };
    let shared: BTreeSet<String> = match at.split_first() {
        Some(((first, _), rest)) => words(first)
            .into_iter()
            .filter(|w| rest.iter().all(|(host, _)| words(host).contains(w)))
            .collect(),
        None => BTreeSet::new(),
    };
    let mut taken = Taken::default();
    let mut out = Vec::new();
    for ((host, path), name) in at.iter().zip(&names) {
        let own: Vec<&str> = name
            .split_whitespace()
            .filter(|w| !common.iter().any(|c| c == w))
            .collect();
        let own = own.join(" ");
        let last = path.rsplit('/').next().unwrap_or("");
        let of_host: Vec<String> = words(host)
            .into_iter()
            .filter(|w| !shared.contains(w))
            .collect();
        let raw = match (last, hosts.len()) {
            ("", 1) | ("", 0) => own,
            ("", _) => match slugify(&own) {
                name if name.is_empty() => of_host.join("-"),
                name => name,
            },
            (last, _) => last.to_owned(),
        };
        let slug = match slugify(&raw) {
            s if s.is_empty() => slugify(name),
            s => s,
        };
        out.push(taken.unique(if slug.is_empty() { "location" } else { &slug }));
    }
    out
}

/// What a website says about a service: its number, the words without what is
/// special about the place, the price, and the words.
type Said = (usize, String, Option<String>, Vec<String>);

impl Brand {
    fn new(main: Option<ImportBundle>, sites: &[Site]) -> Self {
        let slugs = slugs(sites);
        let mut out = main.unwrap_or_else(|| {
            let first = &sites[0].bundle;
            let names: Vec<&str> = sites.iter().map(|s| s.bundle.site.title.as_str()).collect();
            ImportBundle {
                site: SiteInfo {
                    title: match common_words(&names).join(" ") {
                        name if name.is_empty() => first.site.title.clone(),
                        name => name,
                    },
                    description: String::new(),
                    ..first.site.clone()
                },
                ..ImportBundle::empty(first.format)
            }
        });
        let mut notes = BTreeMap::new();
        for note in std::mem::take(&mut out.notes) {
            notes.insert((note.kind, note.name.clone(), note.detail.clone()), note);
        }
        let mut paths = Taken::default();
        for page in &out.pages {
            paths.reserve(&page.path);
        }
        Self {
            out,
            notes,
            paths,
            slugs,
        }
    }

    fn note(&mut self, note: Note) {
        let key = (note.kind, note.name.clone(), note.detail.clone());
        let has_room = self.notes.len() < 5_000;
        match self.notes.get_mut(&key) {
            Some(known) => {
                known.count += note.count;
                known.items.extend(note.items);
                known.items.truncate(500);
            }
            None if has_room => {
                self.notes.insert(key, note);
            }
            None => {}
        }
    }

    fn say(&mut self, kind: NoteKind, name: &str, detail: &str, count: usize) {
        self.note(Note {
            kind,
            name: name.to_owned(),
            detail: detail.to_owned(),
            count,
            items: Vec::new(),
        });
    }

    fn take(&mut self, mut sites: Vec<ImportBundle>) {
        let slugs = self.slugs.clone();
        let hosts: BTreeSet<String> = sites
            .iter()
            .map(|s| host_and_path(s.site.url.as_deref().unwrap_or("")).0)
            .collect();
        let has_hosts = hosts.len() > 1;
        for (site, slug) in sites.iter_mut().zip(&slugs) {
            self.common(site, slug, has_hosts);
        }
        if has_hosts {
            self.say(
                NoteKind::Address,
                "old web addresses",
                "Each of these had a web address of its own. Its old addresses can only lead here once that web address points at this site.",
                hosts.len(),
            );
        }
        let mut places: Vec<Place> = Vec::new();
        for (site, slug) in sites.iter_mut().zip(&slugs) {
            places.push(self.place(site, slug));
        }
        let masks: Vec<Mask> = places
            .iter()
            .map(|p| Mask::new(&p.facts, p.base.as_deref()))
            .collect();
        // Every page but the first, by its address inside its website.
        let mut by_path: BTreeMap<String, Vec<(usize, BundlePage)>> = BTreeMap::new();
        for (i, site) in sites.iter_mut().enumerate() {
            for page in std::mem::take(&mut site.pages) {
                by_path
                    .entry(page.path.clone())
                    .or_default()
                    .push((i, page));
            }
        }
        let mut moved: BTreeMap<(usize, String), Target> = BTreeMap::new();
        for (i, place) in places.iter().enumerate() {
            moved.insert((i, String::new()), here(place));
        }
        let half = |count: usize| count * 2 >= places.len() && count > 1;
        let mut around = Around::default();
        let mut decisions = Vec::new();

        let contact: Vec<String> = by_path
            .iter()
            .filter(|(path, pages)| {
                let last = path.rsplit('/').next().unwrap_or(path);
                CONTACT.contains(&last) && half(pages.len())
            })
            .map(|(path, _)| path.clone())
            .collect();
        for path in contact {
            let pages = by_path.remove(&path).unwrap_or_default();
            around.links.insert(format!("/{path}/"), "#contact".into());
            around.links.insert(format!("/{path}"), "#contact".into());
            around.contact = around
                .contact
                .or_else(|| pages.first().map(|(_, p)| markup::escape_text(&p.title)));
            let mut words: BTreeMap<String, usize> = BTreeMap::new();
            for (i, page) in &pages {
                moved.insert((*i, path.clone()), here(&places[*i]));
                self.redirect(page, here(&places[*i]));
                for line in other_words(page, &masks[*i]) {
                    *words.entry(line).or_default() += 1;
                }
                if around.hours.is_none() {
                    around.hours = heading_of_hours(page);
                }
            }
            for (line, count) in words {
                match half(count) {
                    true if around.words.len() < 20 => around.words.push(line),
                    _ => self.say(NoteKind::Element, &markup::plain(&line), "A sentence of a contact page that only some of the locations had. It was left out.", count),
                }
            }
        }

        self.services(
            &mut by_path,
            &mut places,
            &masks,
            &mut moved,
            &mut around,
            &mut decisions,
        );
        self.pages(by_path, &places, &masks, &mut moved, &mut decisions);
        self.entries(&mut sites, &slugs, &moved);
        let is_place = places.iter().filter(|p| p.facts.is_somewhere()).count();
        if is_place * 2 < places.len() {
            self.say(
                NoteKind::Address,
                "locations",
                "Most of these websites do not say where they are, so their entries have no address or phone number yet.",
                places.len() - is_place,
            );
        }
        let Made {
            places,
            mut fields,
            template,
            decisions: own,
        } = merge(places, &around);
        decisions.extend(own);
        decisions.truncate(MAX_DECISIONS);
        if places.iter().any(|p| p.values.contains_key(OFFERED)) {
            fields.push(FieldSpec::new(OFFERED, "Services", FieldKind::MultiRef).target(SERVICES));
        }
        if places.iter().any(|p| p.values.contains_key(PRICES)) {
            fields.push(
                FieldSpec::new(PRICES, "Own prices", FieldKind::Repeater).rows(vec![
                    sub("name", "Service", FieldKind::Text),
                    sub("price", "Price", FieldKind::Text),
                ]),
            );
        }
        self.out
            .collections
            .push(collection(places, fields, Some(template)));
        decisions.sort_by(|a, b| (a.kind, &a.what, &a.place).cmp(&(b.kind, &b.what, &b.place)));
        self.out.decisions = decisions;
    }

    fn redirect(&mut self, page: &BundlePage, to: Target) {
        if let Some(from) = &page.old_address {
            self.out.redirects.push(Redirect {
                from: from.clone(),
                to,
            });
        }
    }

    /// The place behind a website, from its first page and its contact page.
    fn place(&mut self, site: &mut ImportBundle, slug: &str) -> Place {
        let home = site.pages.iter().position(|p| p.path.is_empty());
        let home = home.map(|at| site.pages.remove(at));
        let mut facts = Facts::default();
        let last = |p: &&BundlePage| CONTACT.contains(&p.path.rsplit('/').next().unwrap_or(""));
        let first = site.pages.iter().filter(last);
        let rest = site.pages.iter().filter(|p| !last(p));
        for page in first.chain(&home).chain(rest).take(50) {
            facts.read(&lines_of_page(page));
        }
        let base = site.site.url.as_deref().and_then(|u| Url::parse(u).ok());
        let base = base.map(|u| format!("/{}/", u.path().trim_matches('/')).replace("//", "/"));
        if facts.town.is_empty() {
            // `Brand Austin` says it as well.
            let words = slug.replace('-', " ");
            let title = site.site.title.to_lowercase();
            if title.contains(&words) {
                let at = title.find(&words).unwrap_or(0);
                if let Some(town) = site.site.title.get(at..at + words.len()) {
                    town.clone_into(&mut facts.town);
                }
            }
        }
        let mut place = home.as_ref().map(of_page).unwrap_or_default();
        if home.is_none() {
            place.status = Status::Published;
        }
        place.slug = slug.to_owned();
        place.id = format!("{slug}:{}", place.id);
        place.name = match site.site.title.trim() {
            "" => label(slug),
            title => title.to_owned(),
        };
        // The tagline is the one sentence every website has.
        place.intro = some(&site.site.description);
        place.base = base;
        place.facts = facts;
        place
    }

    /// What does not depend on the place: files, writers, forms, menus, looks.
    fn common(&mut self, site: &mut ImportBundle, slug: &str, has_hosts: bool) {
        let out = &mut self.out;
        let known: BTreeSet<String> = out.media.iter().map(|m| m.key.clone()).collect();
        out.media.extend(
            std::mem::take(&mut site.media)
                .into_iter()
                .filter(|m| !known.contains(&m.key)),
        );
        for author in std::mem::take(&mut site.authors) {
            if !out.authors.iter().any(|a| a.slug == author.slug) {
                out.authors.push(author);
            }
        }
        let theme = std::mem::take(&mut site.theme);
        if out.theme.is_empty() {
            out.theme = theme;
        } else if out.theme != theme {
            // The site has one look. What only this website calls so gets the
            // value itself.
            let ours: BTreeMap<String, &str> = out.theme.values().collect();
            let other = |(name, value): &(String, &str)| ours.get(name) != Some(value);
            let plain: BTreeMap<String, String> = theme
                .values()
                .filter(other)
                .map(|(name, value)| (name, value.to_owned()))
                .collect();
            for layout in site.pages.iter_mut().filter_map(|p| p.layout.as_mut()) {
                without_names(&mut layout.tree, &plain);
            }
        }
        out.comments.total += site.comments.total;
        out.comments.approved += site.comments.approved;
        let mut keys: BTreeMap<String, String> = BTreeMap::new();
        for mut form in std::mem::take(&mut site.forms) {
            let same = out
                .forms
                .iter_mut()
                .find(|f| f.title == form.title && f.fields == form.fields);
            let old = form.key.clone();
            let new = match same {
                Some(known) => {
                    known.uses += form.uses;
                    known.key.clone()
                }
                None => {
                    form.key = format!("{slug}:{old}");
                    let key = form.key.clone();
                    out.forms.push(form);
                    key
                }
            };
            keys.insert(old, new);
        }
        for layout in site.pages.iter_mut().filter_map(|p| p.layout.as_mut()) {
            for said in layout.extras.values_mut() {
                let new = said
                    .get("form")
                    .and_then(Value::as_str)
                    .and_then(|k| keys.get(k));
                if let Some(new) = new.cloned() {
                    said.insert("form".into(), Value::String(new));
                }
            }
        }
        if has_hosts {
            // Two websites both have a page `/contact/`.
            apart(site, slug);
        }
        for note in std::mem::take(&mut site.notes) {
            self.note(note);
        }
    }

    /// Pages below the page of services: each service is there once.
    fn services(
        &mut self,
        by_path: &mut BTreeMap<String, Vec<(usize, BundlePage)>>,
        places: &mut [Place],
        masks: &[Mask],
        moved: &mut BTreeMap<(usize, String), Target>,
        around: &mut Around,
        decisions: &mut Vec<Decision>,
    ) {
        let total = places.len();
        let parent_of = |path: &str| {
            let (parent, _) = path.rsplit_once('/')?;
            let last = parent.rsplit('/').next().unwrap_or(parent);
            OFFERS.contains(&last).then(|| parent.to_owned())
        };
        let wanted: Vec<String> = by_path
            .iter()
            .filter(|(path, pages)| pages.len() > 1 && parent_of(path).is_some())
            .map(|(path, _)| path.clone())
            .collect();
        if wanted.len() < 2 || self.out.collections.iter().any(|c| c.key == SERVICES) {
            return;
        }
        let mut taken = Taken::default();
        let mut items = Vec::new();
        for path in wanted {
            let pages = by_path.remove(&path).unwrap_or_default();
            around.services = around.services.take().or_else(|| {
                let parent = by_path.get(&parent_of(&path)?)?;
                parent.first().map(|(_, p)| p.title.clone())
            });
            let slug = taken.unique(path.rsplit('/').next().unwrap_or(&path));
            let target = Target::Item {
                collection: SERVICES.into(),
                slug: slug.clone(),
            };
            let read: Vec<Said> = pages
                .iter()
                .map(|(i, page)| {
                    let (price, words) = service_of(page);
                    let masked = words
                        .iter()
                        .map(|w| masks[*i].text(w))
                        .collect::<Vec<_>>()
                        .join("");
                    (*i, masked, price, words)
                })
                .collect();
            let count = |same: &dyn Fn(&Said) -> bool| read.iter().filter(|r| same(r)).count();
            let Some(best) = read.iter().rev().max_by_key(|r| count(&|o| o.1 == r.1)) else {
                continue;
            };
            let price = read
                .iter()
                .rev()
                .filter(|r| r.2.is_some())
                .max_by_key(|r| count(&|o| o.2 == r.2));
            let price = price.and_then(|r| r.2.clone());
            // A sentence about one place cannot stand on a page for all.
            let words = best.3.iter().filter(|w| !has_value(&masks[best.0].text(w)));
            let words: Vec<String> = words.cloned().collect();
            let page = &pages
                .iter()
                .find(|(i, _)| *i == best.0)
                .unwrap_or(&pages[0])
                .1;
            let name = page.title.clone();
            let offers: BTreeSet<usize> = read.iter().map(|r| r.0).collect();
            let mut own_price = BTreeSet::new();
            for (i, masked, own, _) in &read {
                if masked != &best.1 {
                    self.say(NoteKind::Element, &name, "Some locations describe this service in other words. The words of most of them are used.", 1);
                }
                let (Some(own), Some(price)) = (own, &price) else {
                    continue;
                };
                if own != price {
                    own_price.insert(*i);
                    let row = BTreeMap::from([
                        ("name".to_owned(), FieldValue::Text(name.clone())),
                        ("price".to_owned(), FieldValue::Text(own.clone())),
                    ]);
                    let list = places[*i].values.entry(PRICES.to_owned());
                    if let FieldValue::Rows(rows) =
                        list.or_insert_with(|| FieldValue::Rows(Vec::new()))
                    {
                        rows.push(row);
                    }
                    let effect = Effect::Price {
                        slug: slug.clone(),
                        name: name.clone(),
                    };
                    decide(
                        decisions,
                        &places[*i],
                        DecisionKind::Price,
                        &name,
                        own,
                        price,
                        effect,
                    );
                }
            }
            for (i, place) in places.iter_mut().enumerate() {
                // Two prices of one service would leave visitors guessing, so
                // it stands among those with an own price only.
                if own_price.contains(&i) {
                    continue;
                }
                if offers.contains(&i) {
                    let list = place.values.entry(OFFERED.to_owned());
                    if let FieldValue::Refs(list) =
                        list.or_insert_with(|| FieldValue::Refs(Vec::new()))
                    {
                        list.push(slug.clone());
                    }
                } else if offers.len() * 2 >= total {
                    let effect = Effect::Add {
                        key: OFFERED.into(),
                        slug: slug.clone(),
                    };
                    decide(
                        decisions,
                        place,
                        DecisionKind::Service,
                        &name,
                        "",
                        &name,
                        effect,
                    );
                }
            }
            for (i, page) in &pages {
                moved.insert((*i, path.clone()), target.clone());
                self.redirect(page, target.clone());
            }
            let body = words.join("");
            items.push(BundleItem {
                id: format!("service:{slug}"),
                slug,
                title: name,
                status: page.status,
                dates: page.dates,
                seo: page.seo.clone(),
                excerpt: words
                    .first()
                    .map(|w| markup::plain(w))
                    .filter(|w| w.chars().count() <= 300),
                body: some(&body),
                image: page.image.clone(),
                values: price
                    .map(|p| ("price".to_owned(), FieldValue::Text(p)))
                    .into_iter()
                    .collect(),
                old_address: None,
                ..BundleItem::default()
            });
        }
        let named = |key: &str, name: &str, kind| FieldSpec::new(key, name, kind);
        self.out.collections.push(BundleCollection {
            key: SERVICES.into(),
            kind: CollectionKind::Other,
            name: "Services".into(),
            singular: "Service".into(),
            route: Some(SERVICES.into()),
            is_silent: false,
            fields: vec![
                named(TITLE, "Name", FieldKind::Text)
                    .required()
                    .called("name"),
                named(IMAGE, "Photo", FieldKind::Image).called("photo"),
                named(EXCERPT, "Summary", FieldKind::LongText).called("summary"),
                named("price", "Price", FieldKind::Text),
                named(BODY, "Description", FieldKind::RichText),
            ],
            items,
            template: None,
        });
    }

    /// Pages that are the same everywhere come once. The others stay with
    /// their place.
    fn pages(
        &mut self,
        by_path: BTreeMap<String, Vec<(usize, BundlePage)>>,
        places: &[Place],
        masks: &[Mask],
        moved: &mut BTreeMap<(usize, String), Target>,
        decisions: &mut Vec<Decision>,
    ) {
        for (path, pages) in by_path {
            let says: Vec<String> = pages
                .iter()
                .map(|(i, p)| signature(p, &masks[*i]))
                .collect();
            let count = |s: &String| says.iter().filter(|o| *o == s).count();
            let best = says
                .iter()
                .rev()
                .max_by_key(|s| count(s))
                .cloned()
                .unwrap_or_default();
            let is_shared =
                count(&best) > 1 && count(&best) * 2 >= pages.len() && !has_value(&best);
            let mut shared: Option<(String, String)> = None;
            if is_shared {
                let known = self.out.pages.iter().find(|p| p.path == path);
                let is_known = known.is_some_and(|p| signature(p, &Mask::default()) == best);
                let new = match is_known {
                    true => path.clone(),
                    false => self.path(&path),
                };
                if !is_known {
                    let from = says.iter().position(|s| *s == best).unwrap_or(0);
                    let mut page = pages[from].1.clone();
                    page.path = new.clone();
                    page.id = format!("shared:{}", page.id);
                    self.out.pages.push(page);
                }
                let title = pages
                    .first()
                    .map(|(_, p)| p.title.clone())
                    .unwrap_or_default();
                shared = Some((new, title));
            }
            for ((i, page), says) in pages.into_iter().zip(&says) {
                let place = &places[i];
                if let Some((new, _)) = shared.as_ref().filter(|_| *says == best) {
                    let to = Target::Page(new.clone());
                    moved.insert((i, path.clone()), to.clone());
                    let is_itself = self
                        .out
                        .pages
                        .iter()
                        .any(|p| p.path == *new && p.old_address == page.old_address);
                    if !is_itself {
                        self.redirect(&page, to);
                    }
                    continue;
                }
                let new = self.path(&format!("{}/{path}", place.slug));
                moved.insert((i, path.clone()), Target::Page(new.clone()));
                if let Some((common, title)) = &shared {
                    let words = |p: &BundlePage| {
                        let lines: Vec<String> =
                            lines_of_page(p).into_iter().map(|l| l.text).collect();
                        lines.join(" ")
                    };
                    let theirs = self.out.pages.iter().find(|p| p.path == *common).map(words);
                    let effect = Effect::Page {
                        path: new.clone(),
                        shared: common.clone(),
                    };
                    decide(
                        decisions,
                        place,
                        DecisionKind::Page,
                        title,
                        &words(&page),
                        &theirs.unwrap_or_default(),
                        effect,
                    );
                }
                self.out.pages.push(BundlePage {
                    id: format!("{}:{}", place.slug, page.id),
                    path: new,
                    ..page
                });
            }
        }
    }

    fn path(&mut self, wanted: &str) -> String {
        if super::super::slug::is_path(wanted) {
            return self.paths.unique(wanted);
        }
        let last: Vec<&str> = wanted.rsplit('/').take(2).collect();
        let last: Vec<&str> = last.into_iter().rev().collect();
        self.paths.unique(&last.join("/"))
    }

    /// Posts and other entries, together, each with the place it is from.
    fn entries(
        &mut self,
        sites: &mut [ImportBundle],
        slugs: &[String],
        moved: &BTreeMap<(usize, String), Target>,
    ) {
        for (i, (site, slug)) in sites.iter_mut().zip(slugs).enumerate() {
            let mut names: BTreeMap<(String, String), String> = BTreeMap::new();
            for c in &site.collections {
                let known = self.out.collections.iter().find(|o| o.key == c.key);
                let is_group = matches!(c.kind, CollectionKind::Terms | CollectionKind::Authors);
                for item in &c.items {
                    let is_there =
                        known.is_some_and(|k| k.items.iter().any(|o| o.slug == item.slug));
                    let new = match is_there && !is_group {
                        true => format!("{}-{slug}", item.slug),
                        false => item.slug.clone(),
                    };
                    names.insert((c.key.clone(), item.slug.clone()), new);
                }
            }
            for mut c in std::mem::take(&mut site.collections) {
                let targets: BTreeMap<String, String> = c
                    .fields
                    .iter()
                    .filter_map(|f| Some((f.key.clone(), f.target.clone()?)))
                    .collect();
                let is_group = matches!(c.kind, CollectionKind::Terms | CollectionKind::Authors);
                let mut items = std::mem::take(&mut c.items);
                for item in &mut items {
                    item.id = format!("{slug}:{}", item.id);
                    if let Some(new) = names.get(&(c.key.clone(), item.slug.clone())) {
                        item.slug.clone_from(new);
                    }
                    for (key, value) in &mut item.values {
                        if let (FieldValue::Refs(list), Some(target)) = (value, targets.get(key)) {
                            for one in list {
                                if let Some(new) = names.get(&(target.clone(), one.clone())) {
                                    one.clone_from(new);
                                }
                            }
                        }
                    }
                    if !is_group {
                        item.values
                            .insert("location".into(), FieldValue::Refs(vec![slug.clone()]));
                    }
                }
                if !is_group && !c.fields.iter().any(|f| f.key == "location") {
                    c.fields.push(
                        FieldSpec::new("location", "Location", FieldKind::Ref).target(LOCATIONS),
                    );
                }
                match self.out.collections.iter_mut().find(|o| o.key == c.key) {
                    Some(known) => together(known, c.fields, items, is_group),
                    None => {
                        c.items = items;
                        self.out.collections.push(c);
                    }
                }
            }
            for mut one in std::mem::take(&mut site.redirects) {
                one.to = match one.to {
                    Target::Page(path) => match moved.get(&(i, path)) {
                        Some(to) => to.clone(),
                        None => continue,
                    },
                    Target::Item { collection, slug } => {
                        let new = names.get(&(collection.clone(), slug.clone())).cloned();
                        Target::Item {
                            collection,
                            slug: new.unwrap_or(slug),
                        }
                    }
                    to => to,
                };
                self.out.redirects.push(one);
            }
            // The brand's own menu, or the first one there is.
            if self.out.menus.is_empty() {
                fn walk(
                    items: Vec<MenuItem>,
                    to: &dyn Fn(Target) -> Option<Target>,
                ) -> Vec<MenuItem> {
                    let entries = items.into_iter().filter_map(|m| {
                        Some(MenuItem {
                            target: to(m.target)?,
                            children: walk(m.children, to),
                            label: m.label,
                        })
                    });
                    entries.collect()
                }
                let to = |target: Target| match target {
                    // The menu is on every page, so nothing of one place is in it.
                    Target::Page(path) => match moved.get(&(i, path)) {
                        Some(Target::Page(path)) if !path.starts_with(&format!("{slug}/")) => {
                            Some(Target::Page(path.clone()))
                        }
                        _ => None,
                    },
                    Target::Url(url) => Some(Target::Url(url)),
                    Target::Item { .. } => None,
                };
                for menu in std::mem::take(&mut site.menus) {
                    self.out.menus.push(Menu {
                        name: menu.name,
                        items: walk(menu.items, &to),
                    });
                }
            }
        }
    }

    fn finish(mut self) -> ImportBundle {
        let out = &mut self.out;
        for c in &mut out.collections {
            if c.key != LOCATIONS {
                super::super::build::drop_unused_fields(c);
            }
        }
        out.collections.retain(|c| !c.items.is_empty());
        let rank = |k: CollectionKind| match k {
            CollectionKind::Posts => 0,
            CollectionKind::Other => 1,
            CollectionKind::Terms => 2,
            CollectionKind::Authors => 3,
        };
        out.collections
            .sort_by(|a, b| (rank(a.kind), &a.key).cmp(&(rank(b.kind), &b.key)));
        out.pages
            .sort_by(|a, b| (&a.path, &a.id).cmp(&(&b.path, &b.id)));
        out.redirects.sort();
        out.redirects.dedup();
        out.media.sort_by(|a, b| a.key.cmp(&b.key));
        out.notes = self.notes.into_values().collect();
        self.out
    }
}

fn here(place: &Place) -> Target {
    Target::Item {
        collection: LOCATIONS.into(),
        slug: place.slug.clone(),
    }
}

/// Entries of the same content type at another place.
fn together(
    known: &mut BundleCollection,
    fields: Vec<FieldSpec>,
    items: Vec<BundleItem>,
    is_group: bool,
) {
    let mut kinds: BTreeMap<String, FieldKind> = BTreeMap::new();
    for field in fields {
        match known.fields.iter_mut().find(|f| f.key == field.key) {
            Some(f) => {
                f.multiple |= field.multiple;
                f.choices.extend(field.choices);
                f.choices.sort();
                f.choices.dedup();
                if f.kind != field.kind {
                    kinds.insert(f.key.clone(), f.kind);
                }
            }
            None => known.fields.push(field),
        }
    }
    for mut item in items {
        if is_group && known.items.iter().any(|i| i.slug == item.slug) {
            continue;
        }
        for (key, kind) in &kinds {
            if let Some(value) = item.values.remove(key) {
                if let Some(value) = value.into_kind(*kind) {
                    item.values.insert(key.clone(), value);
                }
            }
        }
        known.items.push(item);
    }
}

/// The heading right above the first line with opening hours.
fn heading_of_hours(page: &BundlePage) -> Option<String> {
    let lines = lines_of_page(page);
    let at = lines
        .iter()
        .position(|l| !hours(std::iter::once(l.text.as_str())).is_empty())?;
    let above = lines.get(at.checked_sub(1)?)?;
    above.is_heading.then(|| markup::escape_text(&above.text))
}

/// The price of a service and its other words, each a block of HTML.
fn service_of(page: &BundlePage) -> (Option<String>, Vec<String>) {
    let mut lines = Vec::new();
    match &page.layout {
        None => {
            for piece in super::super::pieces::pieces(&page.body) {
                lines.push(piece.to_owned());
            }
        }
        Some(layout) => {
            for line in lines_in(layout) {
                // The title is the name of the entry.
                if line.text == page.title {
                    continue;
                }
                let text = markup::escape_text(&line.text);
                lines.push(match line.is_heading {
                    true => format!("<h2>{text}</h2>"),
                    false => format!("<p>{text}</p>"),
                });
            }
        }
    }
    let mut price = None;
    lines.retain(|html| {
        let plain = markup::plain(html);
        let found = PRICE.as_ref().and_then(|r| r.captures(plain.trim()));
        let found = found.and_then(|c| Some(c.name("price")?.as_str().trim().to_owned()));
        let is_price = price.is_none() && found.is_some();
        if is_price {
            price = found;
        }
        !is_price
    });
    (price, lines)
}

/// Give everything inside one website addresses that no other website has.
fn apart(site: &mut ImportBundle, slug: &str) {
    use crate::import::migrate::{rewrite, Change};
    let own: BTreeSet<String> = site.media.iter().map(|m| m.key.clone()).collect();
    let is_page =
        |href: &str| href.starts_with('/') && !href.starts_with("//") && !own.contains(href);
    let to = |href: &str| format!("/{slug}{href}");
    let text = |html: &str| {
        rewrite(
            html,
            &mut |href| {
                if is_page(href) {
                    Change::To(to(href))
                } else {
                    Change::Keep
                }
            },
            &mut |_| Change::Keep,
        )
    };
    for page in &mut site.pages {
        page.body = text(&page.body);
        page.old_address = page.old_address.take().map(|a| to(&a));
        if let Some(layout) = &mut page.layout {
            fn walk(node: &mut gesso_core::content::Node, text: &dyn Fn(&str) -> String) {
                if let Some(own) = node.text.as_mut().filter(|t| t.contains('<')) {
                    *own = text(own);
                }
                node.children.iter_mut().for_each(|c| walk(c, text));
            }
            walk(&mut layout.tree, &text);
            for said in layout.extras.values_mut() {
                let new = said
                    .get("href")
                    .and_then(Value::as_str)
                    .filter(|h| is_page(h))
                    .map(to);
                if let Some(new) = new {
                    said.insert("href".into(), Value::String(new));
                }
            }
        }
    }
    for item in site.collections.iter_mut().flat_map(|c| &mut c.items) {
        item.body = item.body.take().map(|b| text(&b));
        item.old_address = item.old_address.take().map(|a| to(&a));
    }
    for one in &mut site.redirects {
        one.from = to(&one.from);
    }
    site.site.url = site
        .site
        .url
        .take()
        .map(|u| format!("{}/{slug}", u.trim_end_matches('/')));
}
