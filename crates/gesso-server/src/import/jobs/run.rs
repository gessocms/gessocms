//! Carry out a plan, one step after the other.
//!
//! Every batch is one transaction together with the entries it settles. The
//! work before it, such as downloads, can be done again without harm.

use super::layout::{self, Shape};
use super::look;
use super::site::{self, Ids};
use super::write::{self, Draft, File, Writer};
use super::{
    bundle, day_and_time, entries, folder, plan, reason, report, rights, settled, to_json, Rights,
    Stop, SOURCE,
};
use crate::appearance::{Appearance, StarterLook};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::AppState;
use crate::import::migrate::{
    self, Action, BundleItem, BundlePage, Choices, CollectionKind, CollectionTarget, Dates,
    Download, FetchError, FetchOptions, FieldKind, FieldSpec, FieldTarget, ImportBundle,
    ImportPlan, Limits, ListPlace, MaxFile, MediaSource, Publish, Replaces, SiteSnapshot, Stored,
    EXCERPT, IMAGE, LOCATIONS, SERVICES, TITLE,
};
use crate::media::{self, MediaError};
use crate::publish::{self, Owed};
use crate::webhooks::{self, Event};
use gesso_core::content::address::Source;
use gesso_core::content::value::utc_from_ms;
use gesso_core::content::{
    new_id, Choice, Collection, Field, FieldOptions, FieldType, Item, ItemStatus, Node, Page,
    Settings, Site, SortKey, SubField, Target, ValidationError, PUBLISHED_AT,
};
use gesso_db::collections::{MAX_PER_COLLECTION, MAX_PER_SITE};
use gesso_db::imports::{self, Entry, Job, Live, Outcome, State, Step};
use gesso_db::published::{self, Approval};
use gesso_db::revisions::Author;
use gesso_db::targets::Doc;
use gesso_db::{
    addresses, approvals, audit, collections, items, pages, pending, redirects, schedules, sites,
    DbError,
};
use serde_json::json;
use sqlx::{Acquire, SqliteConnection};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Items and pages in one transaction, or fewer when they take long. Others
/// wait for the database meanwhile.
const BATCH: usize = 25;
/// Files fetched before they go into the library.
const FILES: usize = 24;
/// Files that are read, checked and made smaller at the same time.
const WORKERS: usize = 4;
const NEEDS_APPROVAL: &str = "Changes of the live site need approval now, so this was left out.";
/// Begins the reason why something did not go online.
const IS_DRAFT: &str = "It is a draft. ";
/// Memo of a start page that went to the trash.
pub(super) const TRASHED: &str = "trashed";
/// End of the address of a feed.
pub(super) const FEED: &str = "/feed.xml";
/// What was planned for the next minute goes online right away.
const SOON: i64 = 60_000;
/// Bytes of all files of one import.
const MAX_FILES: u64 = 20 * 1024 * 1024 * 1024;
/// How soon a download notices that somebody cancelled.
const POLL: Duration = Duration::from_secs(1);

/// What a site has no room for, or why there is nothing to do.
pub(super) fn problems(plan: &ImportPlan, snapshot: &SiteSnapshot) -> Vec<String> {
    let mut out = Vec::new();
    let new = |c: &&migrate::CollectionPlan| matches!(c.target, CollectionTarget::New(_));
    let total = snapshot.collections.len() + plan.collections.iter().filter(new).count();
    if total as i64 > MAX_PER_SITE {
        out.push(format!(
            "The site would have {total} content types, and {MAX_PER_SITE} are possible. Leave some out."
        ));
    }
    for c in &plan.collections {
        let known = match &c.target {
            CollectionTarget::Existing(key) => {
                let same = snapshot.collections.iter().find(|s| s.key == *key);
                same.map_or(0, |s| s.fields.len())
            }
            _ => 0,
        };
        let is_new = |f: &&migrate::FieldMapping| matches!(f.target, FieldTarget::New { .. });
        let total = known + c.fields.iter().filter(is_new).count();
        if total as i64 > MAX_PER_COLLECTION {
            out.push(format!(
                "\"{}\" would have {total} fields, and {MAX_PER_COLLECTION} are possible. Leave some out.",
                c.name
            ));
        }
    }
    let places = plan.collections.iter().find(|c| c.source == LOCATIONS);
    let into = places.and_then(|c| c.target.key());
    if let (Some(into), Some(known)) = (into, &snapshot.locations) {
        // The texts of the design name fields of the locations of the site.
        if plan.is_network && into != known {
            let same = snapshot.collections.iter().find(|c| c.key == *known);
            out.push(format!(
                "This site has its locations in \"{}\" already. Put these there too.",
                same.map_or(known, |c| &c.name)
            ));
        }
    }
    if plan.counts.items + plan.counts.pages == 0 {
        out.push(match plan.known {
            Some(known) => {
                let day = day_and_time(known.at, &snapshot.zone);
                let day = day.split(',').next().unwrap_or_default();
                format!(
                    "Everything in this export is on the site already, since the import of {day}."
                )
            }
            None => "With these choices there is nothing to import.".into(),
        });
    }
    out
}

/// Write down what the job will make and hand it to the writer. `None` when
/// somebody else was faster.
pub(super) async fn begin(
    state: &AppState,
    job: &Job,
    (user, ip): (&AuthUser, &str),
    made: (&ImportBundle, &ImportPlan, &site::Current, &Choices),
    rights: &Rights,
) -> Result<bool, Stop> {
    let (bundle, plan, current, choices) = made;
    let publish = rights.publish && !rights.approval && choices.publish == Publish::AsBefore;
    let menu = look::menu(bundle, plan);
    let allowed = entries::Allowed {
        publish,
        schedule: choices.schedule,
        look: look::is_wanted(&menu, choices, current, rights),
        theme: look::is_worn(bundle, choices, rights),
        forms: look::forms(choices, rights),
    };
    let list = entries::entries(bundle, plan, current, &choices.skip_hosts, allowed);
    let snapshot = to_json(&current.snapshot)?;
    let actor = user.0.user_id.as_str();
    let mut tx = user.begin(&state.pool).await?;
    if imports::other_at_work_in(&mut tx, &job.site_id, &job.id).await?
        || !imports::go(&mut tx, &job.id, &[State::Review], State::Running, None).await?
    {
        return Ok(false);
    }
    imports::set_user(&mut tx, &job.id, actor).await?;
    imports::set_snapshot(&mut tx, &job.id, &snapshot).await?;
    imports::write_entries_in(&mut tx, &job.id, &list).await?;
    let detail = format!(
        "{}: {} items, {} pages, {} files",
        bundle.format.label(),
        plan.counts.items,
        plan.counts.pages,
        plan.media.files.len()
    );
    audit::record(
        &mut *tx,
        "import.start",
        Some(actor),
        Some(&job.id),
        Some(ip),
        Some(&detail),
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

struct Run<'a> {
    state: &'a AppState,
    job: Job,
    /// Who started it. Content without a known writer is theirs.
    user: String,
    bundle: Arc<ImportBundle>,
    plan: ImportPlan,
    choices: Choices,
    replaces: Option<Replaces>,
    site: Site,
    rights: Rights,
    entries: Vec<Entry>,
    files: HashMap<String, File>,
    items: Ids,
    /// Forms on the site, by their key in the export.
    forms: BTreeMap<String, String>,
    /// What to write for names of the old theme that the site does not have.
    plain: BTreeMap<String, String>,
    /// Collections of the site this import writes to, by their key in the
    /// export.
    collections: HashMap<String, (Collection, Vec<Field>)>,
    public_url: String,
    /// Look of a page on a site without a theme.
    style: &'static [(&'static str, &'static str)],
    bytes: u64,
    /// Hosts that did not answer.
    silent: HashSet<String>,
    /// One rebuild for all of it, also when it ends before its end.
    owed: Owed,
}

type Tx = gesso_db::Tx;

mod fill;
mod places;

pub(super) async fn run(state: &AppState, job: Job) -> Result<(), Stop> {
    let mut run = Run::load(state, job).await?;
    run.schema().await?;
    run.fetch_files().await?;
    run.fill().await?;
    run.make_forms().await?;
    run.wear().await?;
    run.make_room().await?;
    run.make_items().await?;
    run.link_items().await?;
    run.make_pages().await?;
    run.make_layouts().await?;
    run.say_offers().await?;
    run.lead_old_addresses().await?;
    run.publish().await?;
    run.make_look().await?;
    run.take_front().await?;
    run.finish().await
}

fn choice(value: &str, spec: &FieldSpec) -> Choice {
    Choice {
        value: value.to_owned(),
        label: spec.labels.get(value).cloned().unwrap_or_default(),
    }
}

/// A field in the rows of a repeater.
fn sub_field(spec: &FieldSpec) -> SubField {
    let is_choice = spec.kind == FieldKind::Select && !spec.choices.is_empty();
    let kind = match spec.kind {
        FieldKind::Select if !is_choice => FieldKind::Text,
        // What it leads to is not known in a row.
        FieldKind::Ref | FieldKind::MultiRef | FieldKind::Repeater => FieldKind::Json,
        kind => kind,
    };
    let choices = spec.choices.iter().filter(|_| is_choice);
    SubField {
        key: spec.key.clone(),
        name: write::title(&spec.name),
        field_type: site::type_of(kind),
        required: false,
        help: String::new(),
        options: FieldOptions {
            multiple: is_choice && spec.multiple,
            options: choices.map(|value| choice(value, spec)).collect(),
            ..FieldOptions::default()
        },
    }
}

impl<'a> Run<'a> {
    async fn load(state: &'a AppState, job: Job) -> Result<Self, Stop> {
        let mut conn = state.pool.acquire().await?;
        let rights = rights(&mut conn, &job).await?;
        drop(conn);
        let user = job.user_id.clone().ok_or(Stop::Cancelled)?;
        let snapshot = job.snapshot.as_deref().ok_or(Stop::Cancelled)?;
        let snapshot: SiteSnapshot = serde_json::from_str(snapshot).map_err(DbError::from)?;
        let choices: Choices = serde_json::from_str(&job.choices).map_err(DbError::from)?;
        let replaces = snapshot.replaces.clone();
        let bundle = settled(bundle(state, &job).await?, &choices).await?;
        let plan = plan(&bundle, snapshot, choices.clone()).await?;
        let entries = imports::entries(&state.pool, &job.id).await?;
        let mut conn = state.pool.acquire().await?;
        let site = sites::get_in(&mut conn, &job.site_id)
            .await?
            .ok_or(Stop::Cancelled)?;
        let themed = crate::appearance::has_font_in(&mut conn, &site.id).await?
            || entries
                .iter()
                .any(|e| e.step == Step::Look && e.outcome == Outcome::Pending && rights.look);
        drop(conn);
        let public_url = crate::publish::public_url(&site, None, state.config.site_url.as_deref());
        let mut run = Self {
            state,
            user,
            bundle,
            plan,
            choices,
            replaces,
            site,
            rights,
            entries,
            files: HashMap::new(),
            items: Ids::new(),
            forms: BTreeMap::new(),
            plain: BTreeMap::new(),
            collections: HashMap::new(),
            public_url,
            style: match themed {
                true => &[],
                false => &[("font-family", "system-ui, sans-serif")],
            },
            bytes: 0,
            silent: HashSet::new(),
            owed: publish::owe_if(state, false),
            job,
        };
        run.recall().await?;
        Ok(run)
    }

    /// What earlier rounds made.
    async fn recall(&mut self) -> Result<(), Stop> {
        let there = |e: &&Entry| matches!(e.outcome, Outcome::Done | Outcome::Reused);
        let files: Vec<(&str, &str)> = self
            .of(Step::File)
            .filter(there)
            .filter_map(|e| Some((e.source.as_str(), e.target_id.as_deref()?)))
            .collect();
        let (mut found, mut bytes) = (HashMap::new(), 0);
        for chunk in files.chunks(500) {
            let ids: Vec<&str> = chunk.iter().map(|(_, id)| *id).collect();
            let rows = gesso_db::media::get_many(&self.state.pool, &ids).await?;
            for (key, id) in chunk {
                if let Some(row) = rows.get(*id) {
                    bytes += u64::try_from(row.bytes).unwrap_or(0);
                    found.insert((*key).to_owned(), file_of(row));
                }
            }
        }
        self.files = found;
        self.bytes = bytes;
        let known = self.of(Step::Item).filter(|e| e.outcome != Outcome::Failed);
        let known = known.filter(|e| e.outcome != Outcome::Pending);
        self.items = known.filter_map(item_id).collect();
        let forms = self.of(Step::Form).filter(there);
        let forms = forms.filter_map(|e| Some((e.source.clone(), e.target_id.clone()?)));
        self.forms = forms.collect();
        let mut conn = self.state.pool.acquire().await?;
        let now = crate::appearance::load_in(&mut conn, &self.site.id).await?;
        self.plain = now.stand_ins(&self.bundle.theme);
        Ok(())
    }

    fn of(&self, step: Step) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |e| e.step == step)
    }

    fn pending(&self, step: Step) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            if e.step == step && e.outcome == Outcome::Pending {
                out.push(i);
            }
        }
        out
    }

    /// A transaction for the next piece of work, unless somebody cancelled.
    /// Rights and rules can change while a long import runs, or before it goes
    /// on.
    async fn begin(&mut self) -> Result<Tx, Stop> {
        let mut tx = super::begin(self.state, &self.job.id, State::Running).await?;
        self.rights = rights(&mut tx, &self.job).await?;
        Ok(tx)
    }

    /// Go on with the piece of work, or store what is settled of it and let
    /// others write first.
    async fn pass(&mut self, tx: Tx) -> Result<Tx, Stop> {
        if !tx.is_long() {
            return Ok(tx);
        }
        tx.commit().await?;
        self.begin().await
    }

    async fn settle(&self, tx: &mut Tx, at: usize) -> Result<(), Stop> {
        let e = &self.entries[at];
        // Pages may be waiting for a file, which is looked up at the end.
        if is_seen(e) || (e.step == Step::File && e.outcome == Outcome::Done) {
            self.owed.note();
        }
        Ok(imports::settle_in(tx, &self.job.id, e).await?)
    }

    /// The sentence that ends a step nothing can go on without.
    fn blocked(&self, what: &str, why: &str) -> Stop {
        Stop::problem(format!(
            "{what} could not be made. {why} Take back what was imported so far, and start again with other choices."
        ))
    }

    /// Collections and fields, all at once.
    async fn schema(&mut self) -> Result<(), Stop> {
        let (new, fields) = (self.pending(Step::Collection), self.pending(Step::Field));
        let mut tx = self.begin().await?;
        for &at in &new {
            let e = &self.entries[at];
            let Some(plan) = self
                .plan
                .collections
                .iter()
                .find(|c| c.source == e.collection)
            else {
                continue;
            };
            let collection = Collection {
                id: e.target_id.clone().unwrap_or_else(new_id),
                site_id: self.site.id.clone(),
                name: write::title(&plan.name),
                slug: e.source.clone(),
                route: plan.route.clone(),
                singular_name: write::title(&plan.singular),
                ..Collection::default()
            };
            if let Err(err) = collections::create_in(&mut tx, collection).await {
                let what = format!("The content type \"{}\"", plan.name);
                return Err(self.blocked(&what, &reason(err)?));
            }
        }
        for &at in &fields {
            let e = &self.entries[at];
            let field = self.field(&mut tx, e).await?;
            if let Err(err) = collections::create_field_in(&mut tx, field).await {
                let what = format!("The field \"{}\"", e.title);
                return Err(self.blocked(&what, &reason(err)?));
            }
        }
        for &at in &new {
            self.dress(&mut tx, at).await?;
        }
        for at in new.into_iter().chain(fields) {
            self.entries[at].outcome = Outcome::Done;
            self.settle(&mut tx, at).await?;
        }
        let mut found = HashMap::new();
        for e in self.of(Step::Collection) {
            let Some(id) = &e.target_id else { continue };
            let Some(collection) = collections::get_in(&mut tx, id).await? else {
                if self.job.finished_at.is_some() {
                    continue;
                }
                return Err(self.blocked(
                    &format!("The items of \"{}\"", e.title),
                    "The content type is not there any more.",
                ));
            };
            let fields = collections::list_fields_on(&mut tx, id).await?;
            found.insert(e.collection.clone(), (collection, fields));
        }
        self.collections = found;
        self.open_places(&mut tx).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn field(&self, tx: &mut Tx, e: &Entry) -> Result<Field, Stop> {
        let plan = self
            .plan
            .collections
            .iter()
            .find(|c| c.source == e.collection);
        let mapping = plan.and_then(|c| {
            let is_it = |f: &&migrate::FieldMapping| {
                matches!(&f.target, FieldTarget::New { key, .. } if *key == e.source)
            };
            c.fields.iter().find(is_it)
        });
        let source = self
            .bundle
            .collections
            .iter()
            .find(|c| c.key == e.collection);
        let spec = mapping.and_then(|m| source?.fields.iter().find(|s| s.key == m.source));
        let owner = self
            .of(Step::Collection)
            .find(|c| c.collection == e.collection);
        let (Some(mapping), Some(spec), Some(owner)) = (mapping, spec, owner) else {
            return Err(Stop::problem(
                "The plan of this import does not fit its file any more.",
            ));
        };
        let id = owner.target_id.clone().unwrap_or_default();
        let known = collections::list_fields_on(tx, &id).await?;
        let last = known.iter().map(|f| f.position).max();
        let (field_type, options) = self.shape(mapping, spec);
        Ok(Field {
            id: e.target_id.clone().unwrap_or_else(new_id),
            collection_id: id,
            name: write::title(&mapping.name),
            key: e.source.clone(),
            field_type,
            // Items of the site do not have a value for it yet.
            required: spec.required && owner.outcome != Outcome::Reused,
            position: last.map_or(0, |p| p + 1),
            options,
            ..Field::default()
        })
    }

    fn shape(
        &self,
        mapping: &migrate::FieldMapping,
        spec: &FieldSpec,
    ) -> (FieldType, FieldOptions) {
        let kind = mapping.kind;
        const MAX_CHOICES: usize = 200;
        const MAX_CHOICE: usize = 200;
        let mut options = FieldOptions::default();
        match kind {
            FieldKind::Select => {
                let choices: BTreeSet<&String> = mapping.choices.iter().collect();
                let fit = |c: &&String| !c.trim().is_empty() && c.len() <= MAX_CHOICE;
                if choices.is_empty() || choices.len() > MAX_CHOICES || !choices.iter().all(fit) {
                    return (FieldType::Text, options);
                }
                options.multiple = spec.multiple;
                options.options = choices
                    .into_iter()
                    .map(|value| choice(value, spec))
                    .collect();
            }
            FieldKind::Ref | FieldKind::MultiRef => {
                let into = spec.target.as_deref();
                let plan = self
                    .plan
                    .collections
                    .iter()
                    .find(|c| Some(c.source.as_str()) == into);
                options.collection = plan.and_then(|c| c.target.key()).map(str::to_owned);
            }
            FieldKind::Repeater => {
                options.fields = spec.fields.iter().map(sub_field).collect();
                if options.fields.is_empty() {
                    return (FieldType::Json, options);
                }
            }
            _ => {}
        }
        (site::type_of(kind), options)
    }

    /// Settings that name fields, once there are fields.
    async fn dress(&self, tx: &mut Tx, at: usize) -> Result<(), Stop> {
        let e = &self.entries[at];
        let id = e.target_id.as_deref().unwrap_or_default();
        let plan = self
            .plan
            .collections
            .iter()
            .find(|c| c.source == e.collection);
        let (Some(plan), Some(mut collection)) = (plan, collections::get_in(tx, id).await?) else {
            return Ok(());
        };
        let fields = collections::list_fields_on(tx, id).await?;
        let key = |source: &str, types: &[FieldType]| {
            let mapping = plan.fields.iter().find(|f| f.source == source)?;
            let FieldTarget::New { key, .. } = &mapping.target else {
                return None;
            };
            let field = fields.iter().find(|f| f.key == *key)?;
            types.contains(&field.field_type).then(|| key.clone())
        };
        let texts = [FieldType::Text, FieldType::LongText];
        let title = key(TITLE, &texts);
        let is_group = matches!(plan.kind, CollectionKind::Terms | CollectionKind::Authors);
        collection.settings = Settings {
            feed: plan.kind == CollectionKind::Posts && plan.route.is_some(),
            sort: match &title {
                Some(title) if is_group => vec![SortKey::asc(title)],
                _ => Vec::new(),
            },
            ..Settings::default()
        };
        collection.settings.seo.description =
            key(EXCERPT, &texts).or_else(|| key("description", &texts));
        collection.settings.seo.image = key(IMAGE, &[FieldType::Image]);
        collection.title_field = title.or(collection.title_field);
        collections::update_in(tx, &collection).await?;
        Ok(())
    }

    /// Bring the files into the library, a few at a time.
    async fn fetch_files(&mut self) -> Result<(), Stop> {
        let sources: HashMap<String, MediaSource> = self
            .bundle
            .media
            .iter()
            .map(|m| (m.key.clone(), m.source.clone()))
            .collect();
        let waiting = self.pending(Step::File);
        for &at in &waiting {
            let e = &mut self.entries[at];
            // A person who goes on without the files does not wait for them
            // once more. Otherwise the host may be back.
            if e.memo.take_if(|m| m == imports::SILENT).is_some() && self.job.skip_missing {
                if let Some(MediaSource::Url(url)) = sources.get(&e.source) {
                    self.silent.insert(host_of(url));
                }
            }
        }
        for chunk in waiting.chunks(FILES) {
            self.state.switch.writable().await;
            let mut stored: Vec<(usize, Result<Stored, FetchError>)> = Vec::new();
            let (mut web, mut packed) = (Vec::new(), Vec::new());
            for &at in chunk {
                let key = &self.entries[at].source;
                match sources.get(key) {
                    Some(MediaSource::Url(url)) => {
                        if self.silent.contains(&host_of(url)) {
                            stored.push((at, Err(FetchError::Connection)));
                        } else {
                            web.push((at, url.clone()));
                        }
                    }
                    Some(_) => packed.push((at, key.clone())),
                    None => stored.push((at, Err(FetchError::Archive))),
                }
            }
            stored.extend(self.unpack(packed).await?);
            stored.extend(self.download(web).await?);
            self.keep_files(stored).await?;
        }
        Ok(())
    }

    fn options(&self) -> FetchOptions {
        let mut hosts = BTreeSet::new();
        let from_site = self.bundle.site.url.as_deref().map(host_of);
        let known = self.plan.media.hosts.iter().map(|h| h.name.clone());
        for host in known.chain(from_site).filter(|h| !h.is_empty()) {
            if self.choices.skip_hosts.contains(&host) {
                continue;
            }
            // Most sites send visitors from one of these to the other.
            hosts.insert(match host.strip_prefix("www.") {
                Some(bare) => bare.to_owned(),
                None => format!("www.{host}"),
            });
            hosts.insert(host);
        }
        let config = &self.state.config;
        FetchOptions {
            hosts,
            allow_loopback: config.import_test_allow_loopback,
            max_file: MaxFile {
                image: config.media_max_bytes as u64,
                document: config.media_max_document_bytes as u64,
                av: config.media_max_av_bytes as u64,
            },
            max_total: match config.demo {
                true => crate::demo::MAX_IMPORT,
                false => MAX_FILES,
            }
            .saturating_sub(self.bytes),
            ..FetchOptions::default()
        }
    }

    async fn unpack(
        &self,
        files: Vec<(usize, String)>,
    ) -> Result<Vec<(usize, Result<Stored, FetchError>)>, Stop> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let dir = folder(self.state, &self.job.id);
        let (bundle, options) = (Arc::clone(&self.bundle), self.options());
        let task = tokio::task::spawn_blocking(move || {
            let archive = std::fs::File::open(dir.join(SOURCE))
                .ok()
                .map(std::io::BufReader::new);
            let keys: Vec<&str> = files.iter().map(|(_, key)| key.as_str()).collect();
            let limits = Limits::default();
            let done = migrate::unpack(
                &bundle,
                &keys,
                archive,
                &dir.join("media"),
                &limits,
                &options,
            )?;
            let mut done: HashMap<String, _> =
                done.into_iter().map(|r| (r.key, r.result)).collect();
            let each = files.into_iter().map(|(at, key)| {
                let result = done.remove(&key).unwrap_or(Err(FetchError::Archive));
                (at, result)
            });
            Ok::<_, std::io::Error>(each.collect())
        });
        match task.await {
            Ok(Ok(done)) => Ok(done),
            Ok(Err(e)) => Err(disk(&e)),
            Err(e) => Err(disk(&std::io::Error::other(e))),
        }
    }

    async fn download(
        &mut self,
        files: Vec<(usize, String)>,
    ) -> Result<Vec<(usize, Result<Stored, FetchError>)>, Stop> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let dir = folder(self.state, &self.job.id).join("media");
        let fetched = loop {
            let list = files.iter().map(|(at, url)| Download {
                key: self.entries[*at].source.clone(),
                url: url.clone(),
            });
            let fetched = migrate::fetch(list.collect(), &dir, self.options(), Arc::new(|_| {}));
            tokio::select! {
                done = fetched => break done.map_err(|e| disk(&e))?,
                stop = self.interrupted() => match stop {
                    Some(stop) => return Err(stop),
                    None => self.state.switch.writable().await,
                },
            }
        };
        // A site that is down would turn every picture into a loss. That is
        // for a person to decide.
        let mut by_host: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for ((_, url), result) in files.iter().zip(&fetched) {
            let count = by_host.entry(host_of(url)).or_default();
            count.0 += 1;
            count.1 += usize::from(matches!(
                result.result,
                Err(FetchError::Connection | FetchError::Timeout | FetchError::Dns)
            ));
        }
        for (host, (all, failed)) in by_host {
            if all != failed {
                continue;
            }
            // The question was answered when the import was done without them.
            if !self.job.skip_missing && self.job.finished_at.is_none() {
                let mut tx = self.begin().await?;
                for (at, _) in files.iter().filter(|(_, url)| host_of(url) == host) {
                    self.entries[*at].memo = Some(imports::SILENT.to_owned());
                    self.settle(&mut tx, *at).await?;
                }
                tx.commit().await?;
                return Err(Stop::problem(format!(
                    "{host} does not answer, and {all} or more files have to come from there. Go on when it is back, or go on without the files that are missing."
                )));
            }
            self.silent.insert(host);
        }
        let results = fetched.into_iter().map(|f| f.result);
        Ok(files.iter().map(|(at, _)| *at).zip(results).collect())
    }

    /// Ends when somebody cancels the job, or with `None` when nobody can
    /// change anything from now on.
    async fn interrupted(&self) -> Option<Stop> {
        loop {
            tokio::time::sleep(POLL).await;
            if self.state.switch.now().read_only() {
                return None;
            }
            match imports::get(&self.state.pool, &self.job.id).await {
                Ok(Some(job)) if job.state == State::Running => {}
                Ok(_) => return Some(Stop::Cancelled),
                Err(e) => return Some(e.into()),
            }
        }
    }

    /// Put fetched files into the library, a few at the same time.
    async fn keep_files(
        &mut self,
        files: Vec<(usize, Result<Stored, FetchError>)>,
    ) -> Result<(), Stop> {
        let bundle = Arc::clone(&self.bundle);
        let about: HashMap<&str, (&str, &str)> = bundle
            .media
            .iter()
            .map(|m| (m.key.as_str(), (m.file_name.as_str(), m.alt.as_str())))
            .collect();
        let mut waiting = Vec::new();
        for (at, result) in files {
            let stored = match result {
                Ok(stored) => stored,
                Err(FetchError::Total) => {
                    return Err(Stop::problem(
                        "The files of this import take more than 20 GB. Leave out one of the places they come from.",
                    ))
                }
                Err(FetchError::Disk(e)) => {
                    return Err(Stop::problem(format!(
                        "The server could not save a file: {e}. Check that there is free space, then go on."
                    )))
                }
                Err(e) => {
                    let mut tx = self.begin().await?;
                    self.entries[at].outcome = Outcome::Failed;
                    self.entries[at].detail = Some(e.to_string());
                    self.settle(&mut tx, at).await?;
                    tx.commit().await?;
                    continue;
                }
            };
            self.bytes += stored.size;
            let entry = &self.entries[at];
            let (name, alt) = about
                .get(entry.source.as_str())
                .copied()
                .unwrap_or_default();
            waiting.push(Incoming {
                at,
                entry: entry.clone(),
                stored,
                name: media::clean_name(name),
                alt: alt
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(media::MAX_ALT_CHARS)
                    .collect(),
                user: self.user.clone(),
            });
        }
        let mut tasks = tokio::task::JoinSet::new();
        let mut waiting = waiting.into_iter();
        loop {
            while tasks.len() < WORKERS {
                let Some(file) = waiting.next() else { break };
                tasks.spawn(file.keep(self.state.clone()));
            }
            let Some(done) = tasks.join_next().await else {
                return Ok(());
            };
            let (at, entry, file) = done.map_err(|e| {
                tracing::error!(error = %e, "import file stopped");
                Stop::problem("A file made the import stop.")
            })??;
            if let Some(file) = file {
                self.files.insert(entry.source.clone(), file);
            }
            self.entries[at] = entry;
        }
    }

    fn writer<'b>(&'b self, files: &'b HashMap<String, File>) -> Writer<'b> {
        Writer {
            bundle: &self.bundle,
            plan: &self.plan,
            files,
            items: &self.items,
            forms: &self.forms,
            plain: &self.plain,
            public_url: &self.public_url,
            zone: self.site.time_zone(),
        }
    }

    fn page_of(&self, e: &Entry) -> Option<&BundlePage> {
        self.bundle.pages.iter().find(|p| p.path == e.source)
    }

    fn draft(&self, e: &Entry, item: &BundleItem, files: &HashMap<String, File>) -> Option<Draft> {
        let at = self
            .plan
            .collections
            .iter()
            .position(|c| c.source == e.collection)?;
        let (_, fields) = self.collections.get(&e.collection)?;
        let (plan, source) = (&self.plan.collections[at], &self.bundle.collections[at]);
        Some(self.writer(files).item(plan, source, item, fields))
    }

    /// Move drafts of the site away from what people know at the old one.
    async fn make_room(&mut self) -> Result<(), Stop> {
        let waiting = self.pending(Step::Aside);
        if waiting.is_empty() {
            return Ok(());
        }
        let mut tx = self.begin().await?;
        for at in waiting {
            tx = self.pass(tx).await?;
            let mut e = self.entries[at].clone();
            let by = Author::user(&self.user);
            let moved = imports::move_aside_in(&mut tx, &self.site.id, &e.source, &by).await?;
            match moved {
                Some((target, title, now)) => {
                    e.outcome = Outcome::Done;
                    e.target_id = Some(target.id);
                    e.title = title;
                    e.detail = Some(format!(
                        "It was not public, so it made room for the import. It is at /{now}/ now."
                    ));
                    e.memo = Some(now);
                }
                None => e.outcome = Outcome::Skipped,
            }
            self.entries[at] = e;
            self.settle(&mut tx, at).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn make_items(&mut self) -> Result<(), Stop> {
        let members: HashSet<String> = imports::members(&self.state.pool)
            .await?
            .into_iter()
            .map(|m| m.id)
            .collect();
        // Finding each item by its slug would read the export again and again.
        let bundle = Arc::clone(&self.bundle);
        let index = index(&bundle);
        // By their old address: another collection may use the same ids.
        let slugs: HashMap<(String, String), String> = self
            .plan
            .collections
            .iter()
            .flat_map(|c| c.items.iter().map(|i| (&c.source, i)))
            .map(|(c, i)| ((c.clone(), i.source.clone()), i.slug.clone()))
            .collect();
        let room = self.room_for_parts().await?;
        for chunk in self.pending(Step::Item).chunks(BATCH) {
            let mut tx = self.begin().await?;
            for &at in chunk {
                tx = self.pass(tx).await?;
                let mut e = self.entries[at].clone();
                let source = index.get(&(e.collection.as_str(), e.source.as_str()));
                let made = match source {
                    Some(item) => {
                        let at = (e.collection.clone(), e.source.clone());
                        let slug = slugs.get(&at).unwrap_or(&item.slug);
                        let person = item
                            .author
                            .as_ref()
                            .and_then(|a| self.choices.people.get(a));
                        let person = person.filter(|id| members.contains(*id));
                        self.make_item(&mut tx, &e, item, (slug, person), &room)
                            .await?
                    }
                    None => Err("It is not in the file any more.".into()),
                };
                match made {
                    Ok((revision, detail)) => {
                        e.outcome = Outcome::Done;
                        e.revision = Some(revision);
                        e.detail = detail;
                        self.items.extend(item_id(&e));
                    }
                    Err(why) => fail(&mut e, why),
                }
                self.entries[at] = e;
                self.settle(&mut tx, at).await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    /// Its dates, and the one it is published on when that is only a day.
    fn dates_of(&self, e: &Entry, item: &BundleItem) -> (Dates, Option<i64>) {
        let pairs = self.plan.collections.iter().zip(&self.bundle.collections);
        let mut own = pairs.filter(|(plan, _)| plan.source == e.collection);
        let dates = own
            .next()
            .map_or(item.dates, |(plan, source)| plan.dates(source, item));
        let first = first_day(&dates, is_public(e));
        let is_day = first.is_some_and(migrate::dates::is_day);
        let dates = self.dates_here(dates);
        let whole = first_day(&dates, is_public(e)).filter(|_| is_day);
        (dates, whole)
    }

    /// Days without a time begin where the site is.
    fn dates_here(&self, dates: Dates) -> Dates {
        let zone = self.site.time_zone();
        let at = |ms: Option<i64>| ms.map(|ms| migrate::dates::in_zone(ms, &zone));
        Dates {
            created: at(dates.created),
            updated: at(dates.updated),
            published: at(dates.published),
            scheduled: at(dates.scheduled),
        }
    }

    /// Store one item as a draft. The inner error is for the report.
    async fn make_item(
        &self,
        tx: &mut Tx,
        e: &Entry,
        source: &BundleItem,
        (slug, person): (&str, Option<&String>),
        room: &places::Room,
    ) -> Result<Result<(i64, Option<String>), String>, Stop> {
        let (Some(mut draft), Some((collection, fields))) = (
            self.draft(e, source, &self.files),
            self.collections.get(&e.collection),
        ) else {
            return Ok(Err("Its content type is missing.".into()));
        };
        self.put_parts(e, source, room, &mut draft)?;
        let (dates, whole) = self.dates_of(e, source);
        let (dates, mut slug) = (&dates, slug.to_owned());
        let zone = self.site.time_zone();
        draft.days.extend(whole.map(|day| (String::new(), day)));
        let creator = person.unwrap_or(&self.user);
        let id = e.target_id.clone().unwrap_or_else(new_id);
        // It keeps this day whoever publishes it, and whenever.
        if let Some(day) = first_day(dates, is_public(e)).filter(|day| *day <= gesso_db::now_ms()) {
            draft
                .seo
                .insert(PUBLISHED_AT.into(), utc_from_ms(day).into());
        }
        // Each round leaves something out or takes another address.
        for _ in 0..8 {
            let item = Item {
                id: id.clone(),
                collection_id: collection.id.clone(),
                slug: slug.clone(),
                data: draft.data.clone(),
                seo: draft.seo.clone(),
                status: ItemStatus::Draft,
                created_at: past(dates.created.or(dates.published)),
                updated_at: past(dates.updated.or(dates.published).or(dates.created)),
                created_by: Some(creator.clone()),
                ..Item::default()
            };
            let mut part = tx.begin().await?;
            match items::create_in(&mut part, item).await {
                Ok(item) => {
                    gesso_db::days::mark_in(&mut part, &item.id, &draft.days, &zone).await?;
                    if creator != &self.user {
                        approvals::note_editor(&mut part, &Target::item(&item.id), &self.user)
                            .await?;
                    }
                    part.commit().await?;
                    return Ok(Ok((
                        item.revision,
                        draft.lost.sentence(e.detail.as_deref()),
                    )));
                }
                Err(DbError::Address(_)) => {
                    part.rollback().await?;
                    let free = items::free_slug_in(tx, collection, &slug).await?;
                    draft.lost.part(format!(
                        "\"{slug}\" was taken in the meantime, so its address ends in \"{free}\"."
                    ));
                    slug = free;
                }
                Err(err) => {
                    part.rollback().await?;
                    let fixed = match &err {
                        DbError::Validation(ValidationError::Item(problems)) => {
                            draft.without(problems, fields)
                        }
                        _ => false,
                    };
                    if !fixed {
                        return Ok(Err(reason(err)?));
                    }
                }
            }
        }
        Ok(Err("Too many of its values do not fit.".into()))
    }

    /// Complete items that point at items made after them.
    async fn link_items(&mut self) -> Result<(), Stop> {
        let bundle = Arc::clone(&self.bundle);
        let index = index(&bundle);
        // The entries that made the items, by what they made.
        let made: HashMap<String, usize> = (self.entries.iter().enumerate())
            .filter(|(_, e)| e.step == Step::Item && e.outcome == Outcome::Done)
            .filter_map(|(at, e)| Some((e.target_id.clone()?, at)))
            .collect();
        for chunk in self.pending(Step::Link).chunks(BATCH) {
            let mut tx = self.begin().await?;
            for &at in chunk {
                tx = self.pass(tx).await?;
                let mut e = self.entries[at].clone();
                e.outcome = Outcome::Done;
                let own = e.target_id.as_ref().and_then(|id| made.get(id)).copied();
                let source = index.get(&(e.collection.as_str(), e.source.as_str()));
                let stored = match &e.target_id {
                    Some(id) if own.is_some() => items::get_in(&mut tx, id).await?,
                    _ => None,
                };
                if let (Some(own), Some(source), Some(mut item)) = (own, source, stored) {
                    let (_, fields) = &self.collections[&e.collection];
                    let draft = self.draft(&e, source, &self.files);
                    let mut changed = false;
                    // Only what is still empty: somebody may have edited it.
                    for (key, value) in draft.into_iter().flat_map(|d| d.data) {
                        let is_ref = fields.iter().any(|f| f.key == key && f.field_type.refers());
                        let grows = |old: &serde_json::Value| {
                            old.as_array()
                                .zip(value.as_array())
                                .is_some_and(|(old, new)| {
                                    old.len() < new.len() && old.iter().all(|id| new.contains(id))
                                })
                        };
                        if is_ref && item.data.get(&key).is_none_or(grows) {
                            item.data.insert(key, value);
                            changed = true;
                        }
                    }
                    if changed {
                        let was = self.entries[own].revision == Some(item.revision);
                        let mut part = tx.begin().await?;
                        match items::complete_in(&mut part, &item, &Author::user(&self.user)).await
                        {
                            Ok(item) => {
                                part.commit().await?;
                                if was {
                                    self.entries[own].revision = Some(item.revision);
                                    self.settle(&mut tx, own).await?;
                                }
                            }
                            Err(err) => {
                                part.rollback().await?;
                                fail(&mut e, reason(err)?);
                            }
                        }
                    }
                }
                self.entries[at] = e;
                self.settle(&mut tx, at).await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    /// A page of the export, with these files in it.
    fn tree(&self, source: &BundlePage, files: &HashMap<String, File>) -> write::Tree {
        let here = ListPlace::Page(source.path.clone());
        let here = self.plan.lists.iter().find(|l| l.place == here);
        let shapes = Shape::all(&self.bundle, &self.plan);
        let list = here.and_then(|l| shapes.iter().find(|s| s.key() == l.collection));
        let writer = self.writer(files);
        let mut tree = writer.page(source, list.map(Shape::list), self.style);
        if let Some(shape) = list {
            let text = format!("The list of \"{}\" is at its end.", shape.name);
            tree.lost.part(text);
        }
        tree
    }

    async fn make_pages(&mut self) -> Result<(), Stop> {
        let paths: HashMap<&str, &str> = self
            .plan
            .pages
            .iter()
            .map(|p| (p.source.as_str(), p.path.as_str()))
            .collect();
        let paths: HashMap<String, String> = paths
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        for chunk in self.pending(Step::Page).chunks(BATCH) {
            let mut tx = self.begin().await?;
            for &at in chunk {
                tx = self.pass(tx).await?;
                let mut e = self.entries[at].clone();
                let Some(source) = self.page_of(&e) else {
                    fail(&mut e, "It is not in the file any more.".into());
                    self.entries[at] = e;
                    self.settle(&mut tx, at).await?;
                    continue;
                };
                let tree = self.tree(source, &self.files);
                let page = Page {
                    id: e.target_id.clone().unwrap_or_else(new_id),
                    site_id: self.site.id.clone(),
                    slug: paths.get(&e.source).unwrap_or(&source.path).clone(),
                    title: tree.title,
                    tree: tree.tree,
                    seo: tree.seo,
                    updated_at: past(source.dates.updated.or(source.dates.published)),
                };
                let detail = tree.lost.sentence(e.detail.as_deref());
                let made = self.make_page(&mut tx, page, None).await?;
                self.settle_page(&mut e, made, detail);
                self.entries[at] = e;
                self.settle(&mut tx, at).await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    fn settle_page(
        &self,
        e: &mut Entry,
        made: Result<(i64, Option<String>), String>,
        detail: Option<String>,
    ) {
        match made {
            Ok((revision, moved)) => {
                e.outcome = Outcome::Done;
                e.revision = Some(revision);
                let parts: Vec<String> = detail.into_iter().chain(moved).collect();
                e.detail = (!parts.is_empty()).then(|| parts.join(" "));
            }
            Err(why) => fail(e, why),
        }
    }

    /// Store a page, or the template of a collection, as a draft. Returns its
    /// revision and, when its address was taken, where it is instead.
    async fn make_page(
        &self,
        tx: &mut Tx,
        mut page: Page,
        collection: Option<&str>,
    ) -> Result<Result<(i64, Option<String>), String>, Stop> {
        // The editor knows the root of a page by the id of the page.
        if page.tree.kind == "page" {
            page.tree.id.clone_from(&page.id);
        }
        let right = self.rights.pages;
        let mut moved = None;
        for _ in 0..3 {
            let mut part = tx.begin().await?;
            let made = match collection {
                Some(id) => pages::create_template_in(&mut part, id, page.clone(), right).await,
                None => crate::templates::create_page_in(&mut part, page.clone(), right).await,
            };
            match made {
                Ok(page) => {
                    let target = Target::page(&page.id);
                    approvals::note_editor(&mut part, &target, &self.user).await?;
                    let now = imports::present_in(&mut part, &page.id).await?;
                    part.commit().await?;
                    return Ok(Ok((now.map_or(0, |p| p.revision), moved)));
                }
                Err(DbError::Address(_)) => {
                    part.rollback().await?;
                    let base = match page.slug.as_str() {
                        "" => "home",
                        slug => slug,
                    };
                    let free = addresses::free_path_in(tx, &self.site.id, base).await?;
                    moved = Some(format!(
                        "/{}/ was taken in the meantime. It is at /{free}/ now.",
                        page.slug
                    ));
                    page.slug = free;
                }
                Err(err) => {
                    part.rollback().await?;
                    return Ok(Err(reason(err)?));
                }
            }
        }
        Ok(Err("Its address is in use.".into()))
    }

    /// Templates, lists and the start page.
    async fn make_layouts(&mut self) -> Result<(), Stop> {
        for step in [Step::Template, Step::List, Step::Home] {
            for at in self.pending(step) {
                let mut tx = self.begin().await?;
                let mut e = self.entries[at].clone();
                let shapes = Shape::all(&self.bundle, &self.plan);
                let own = shapes.iter().find(|s| s.key() == e.collection);
                let block = match (step, own) {
                    (Step::Template, Some(own)) => match own.old_design(&shapes) {
                        Some(design) => {
                            let mut lost = Default::default();
                            let (node, extras) =
                                self.writer(&self.files).blocks(&design, &mut lost);
                            Some(layout::Block { node, extras })
                        }
                        None => Some(layout::template(own, &shapes, self.style)),
                    },
                    (Step::List, Some(own)) => Some(own.list_page(self.style)),
                    (Step::Home, _) => {
                        let about = &self.bundle.site.description;
                        Some(layout::start_page(&e.title, about, &shapes, self.style))
                    }
                    _ => None,
                };
                let Some(block) = block else {
                    fail(&mut e, "Its content type is missing.".into());
                    self.entries[at] = e;
                    self.settle(&mut tx, at).await?;
                    tx.commit().await?;
                    continue;
                };
                let mut seo = serde_json::Map::new();
                gesso_core::changes::extras_into_seo(&mut seo, &block.extras);
                let page = Page {
                    id: e.target_id.clone().unwrap_or_else(new_id),
                    site_id: self.site.id.clone(),
                    slug: match step {
                        Step::List | Step::Home => e.source.clone(),
                        _ => String::new(),
                    },
                    title: write::title(&e.title),
                    tree: block.node,
                    seo,
                    updated_at: 0,
                };
                let collection = self
                    .collections
                    .get(&e.collection)
                    .map(|(c, _)| c.id.clone());
                let collection = collection.filter(|_| step == Step::Template);
                let made = self.make_page(&mut tx, page, collection.as_deref()).await?;
                let detail = e.detail.clone();
                self.settle_page(&mut e, made, detail);
                self.entries[at] = e;
                self.settle(&mut tx, at).await?;
                tx.commit().await?;
            }
        }
        Ok(())
    }

    /// Lead old addresses to the new pages.
    async fn lead_old_addresses(&mut self) -> Result<(), Stop> {
        let waiting = self.pending(Step::Redirect);
        if waiting.is_empty() {
            return Ok(());
        }
        let ids: HashMap<(Step, &str, &str), &str> = self
            .entries
            .iter()
            .filter(|e| e.outcome == Outcome::Done)
            .filter_map(|e| {
                let at = (e.step, e.collection.as_str(), e.source.as_str());
                Some((at, e.target_id.as_deref()?))
            })
            .collect();
        let mut targets: HashMap<String, Target> = HashMap::new();
        for p in &self.plan.pages {
            if let Some(id) = ids.get(&(Step::Page, "", p.source.as_str())) {
                targets.insert(p.path.clone(), Target::page(*id));
            }
        }
        for c in &self.plan.collections {
            for i in c.items.iter().filter(|i| i.action != Action::Skip) {
                let id = ids.get(&(Step::Item, c.source.as_str(), i.source.as_str()));
                if let (Some(id), Some(address)) = (id, &i.address) {
                    targets.insert(address.trim_matches('/').to_owned(), Target::item(*id));
                }
            }
        }
        for chunk in waiting.chunks(100) {
            let mut tx = self.begin().await?;
            for &at in chunk {
                tx = self.pass(tx).await?;
                let mut e = self.entries[at].clone();
                if e.title.ends_with(FEED) {
                    self.lead_feed(&mut tx, &mut e).await?;
                    self.entries[at] = e;
                    self.settle(&mut tx, at).await?;
                    continue;
                }
                let target = match targets.get(&e.title) {
                    Some(target) => Some(target.clone()),
                    // Something of the site stands in for what was left out.
                    None => {
                        let there =
                            addresses::in_the_way(&mut tx, &self.site.id, &e.title, None).await?;
                        there.and_then(|t| match (t.kind, t.id) {
                            ("page", Some(id)) => Some(Target::page(&id)),
                            ("item", Some(id)) => Some(Target::item(&id)),
                            _ => None,
                        })
                    }
                };
                match (target, Source::parse(&e.source)) {
                    (Some(target), Ok(source)) => {
                        let way =
                            addresses::source_in_the_way(&mut tx, &self.site.id, &source, &target)
                                .await?;
                        match way {
                            Some(found) => {
                                e.outcome = Outcome::Skipped;
                                e.detail = Some(found.message());
                            }
                            None => {
                                redirects::add_in(&mut tx, &self.site.id, &source.text(), &target)
                                    .await?;
                                e.outcome = Outcome::Done;
                                e.target_id = Some(target.id);
                            }
                        }
                    }
                    _ => fail(&mut e, "What it leads to was not imported.".into()),
                }
                self.entries[at] = e;
                self.settle(&mut tx, at).await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    /// Lead the readers of the old feed to the new one.
    async fn lead_feed(&self, tx: &mut Tx, e: &mut Entry) -> Result<(), Stop> {
        let nobody = Target::page("");
        let way = match Source::parse(&e.source) {
            Ok(source) => addresses::source_in_the_way(tx, &self.site.id, &source, &nobody).await?,
            Err(why) => {
                fail(e, why.to_owned());
                return Ok(());
            }
        };
        match way {
            Some(found) => {
                e.outcome = Outcome::Skipped;
                e.detail = Some(found.message());
            }
            None => {
                let site = &self.site.id;
                match redirects::add_feed_in(tx, site, &e.source, &e.title).await? {
                    true => e.outcome = Outcome::Done,
                    false => fail(
                        e,
                        "The content type of this feed is not on the site.".into(),
                    ),
                }
            }
        }
        Ok(())
    }

    /// Put online what was public at the old site.
    async fn publish(&mut self) -> Result<(), Stop> {
        let order = [
            Step::Template,
            Step::Item,
            Step::Page,
            Step::List,
            Step::Home,
        ];
        let mut waiting = Vec::new();
        for step in order {
            for (at, e) in self.entries.iter().enumerate() {
                if e.step == step && e.outcome == Outcome::Done && e.live == Live::Wanted {
                    waiting.push(at);
                }
            }
        }
        if waiting.is_empty() {
            return Ok(());
        }
        let bundle = Arc::clone(&self.bundle);
        let pairs = bundle.collections.iter().zip(&self.plan.collections);
        let items = pairs.flat_map(|(c, plan)| {
            c.items
                .iter()
                .map(move |i| ((c.key.as_str(), i.slug.as_str()), plan.dates(c, i)))
        });
        let pages = bundle
            .pages
            .iter()
            .map(|p| (("", p.path.as_str()), p.dates));
        let dates: HashMap<(&str, &str), Dates> = items
            .chain(pages)
            .map(|(of, dates)| (of, self.dates_here(dates)))
            .collect();
        for chunk in waiting.chunks(BATCH) {
            let mut tx = self.begin().await?;
            for &at in chunk {
                tx = self.pass(tx).await?;
                let mut e = self.entries[at].clone();
                // What an earlier round said about it.
                if let Some(at) = e.detail.as_ref().and_then(|d| d.find(IS_DRAFT)) {
                    let before = e.detail.take().map(|d| d[..at].trim().to_owned());
                    e.detail = before.filter(|d| !d.is_empty());
                }
                let id = e.target_id.clone().unwrap_or_default();
                let now = gesso_db::now_ms();
                let known = match e.step {
                    Step::Item | Step::Page => {
                        dates.get(&(e.collection.as_str(), e.source.as_str()))
                    }
                    _ => None,
                };
                let of = known.copied().unwrap_or_default();
                let day = of.scheduled.filter(|day| *day > now + SOON);
                let target = match e.step {
                    Step::Item => Target::item(&id),
                    _ => Target::page(&id),
                };
                let others = self.written_since(&mut tx, &e, &target).await?;
                let mut part = tx.begin().await?;
                let done = if !self.rights.publish {
                    Err(DbError::Refused {
                        field: "status",
                        message: "You may not publish any more.".into(),
                    })
                } else if self.rights.approval {
                    Err(DbError::ApprovalRequired)
                } else if !others.is_empty() {
                    let others = others.join(", ");
                    Err(DbError::Refused {
                        field: "status",
                        message: format!(
                            "It also holds changes by {others}. Look at them and publish it there."
                        ),
                    })
                } else if let Some(day) = day {
                    self.schedule(&mut part, &target, day).await
                } else if e.step == Step::Item {
                    let first = first_day(&of, is_public(&e)).unwrap_or(now).min(now);
                    let changed = of.updated.unwrap_or(first).min(now);
                    published::publish_item_since(&mut part, &id, first, changed).await
                } else {
                    published::publish_page_in(&mut part, &id, Approval::Required)
                        .await
                        .map(drop)
                };
                match done {
                    Ok(()) => {
                        part.commit().await?;
                        e.live = Live::Yes;
                        if let Some(day) = day {
                            e.live = Live::No;
                            let day = day_and_time(day, &self.site.time_zone());
                            add_detail(
                                &mut e,
                                &format!("It goes online on {day}, as planned at the old site."),
                            );
                        }
                    }
                    Err(err) => {
                        part.rollback().await?;
                        let why = match err {
                            // Deleted while the import ran.
                            DbError::NotFound => "It was deleted.".to_owned(),
                            other => reason(other)?,
                        };
                        e.live = Live::No;
                        add_detail(&mut e, &format!("{IS_DRAFT}{why}"));
                    }
                }
                self.entries[at] = e;
                self.settle(&mut tx, at).await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    /// Who has written in this since the import made it, besides the person who
    /// publishes the import: nobody has shown that text to them.
    async fn written_since(
        &self,
        conn: &mut SqliteConnection,
        e: &Entry,
        target: &Target,
    ) -> Result<Vec<String>, DbError> {
        let now = imports::present_in(conn, &target.id).await?;
        if now.is_none_or(|now| Some(now.revision) == e.revision) {
            return Ok(Vec::new());
        }
        let all = pending::authors_in(conn, target).await?;
        let others = publish::but_me_in(conn, &self.user, all).await?;
        let names = others.into_iter().map(|who| who.name);
        Ok(names
            .map(|name| name.unwrap_or_else(|| "somebody else".to_owned()))
            .collect())
    }

    /// Publish something on the day the old site would have.
    async fn schedule(
        &self,
        conn: &mut SqliteConnection,
        target: &Target,
        day: i64,
    ) -> Result<(), DbError> {
        let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
        published::check_ready(conn, &doc).await?;
        let text = utc_from_ms(day);
        let text = format!(
            "{}.{:03}Z",
            text.trim_end_matches('Z'),
            day.rem_euclid(1000)
        );
        schedules::set_in(conn, target, &self.user, &text, day).await
    }

    /// Show the menu, on a site without one with a header and a footer.
    /// The forms of the old site, before the pages that show them.
    async fn make_forms(&mut self) -> Result<(), Stop> {
        for at in self.pending(Step::Form) {
            let mut tx = self.begin().await?;
            let mut e = self.entries[at].clone();
            let form = self.bundle.forms.iter().find(|f| f.key == e.source);
            let why_not = look::forms(&self.choices, &self.rights).err();
            match (form, e.target_id.clone(), why_not) {
                (Some(form), Some(id), None) => {
                    let actor = Actor {
                        user: &self.user,
                        ip: None,
                    };
                    let made = json!({ "title": form.title, "fields": form.fields });
                    let site = &self.site.id;
                    match crate::forms::create_proposed(&mut tx, actor, site, &id, &made).await {
                        Ok(()) => {
                            e.outcome = Outcome::Done;
                            e.memo = Some(made.to_string());
                            self.forms.insert(e.source.clone(), id);
                        }
                        Err(error) => {
                            fail(
                                &mut e,
                                error.body().1["error"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .to_owned(),
                            );
                        }
                    }
                }
                (_, _, why) => {
                    e.outcome = Outcome::Skipped;
                    e.target_id = None;
                    e.detail = Some(why.unwrap_or("It is not in this export.").to_owned());
                }
            }
            self.entries[at] = e;
            self.settle(&mut tx, at).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// Take over the colours, fonts and sizes of the old site, before the pages
    /// that use them.
    async fn wear(&mut self) -> Result<(), Stop> {
        for at in self.pending(Step::Look) {
            if self.entries[at].source != imports::THEME {
                continue;
            }
            let mut tx = self.begin().await?;
            let mut e = self.entries[at].clone();
            if self.rights.look {
                let mut look = crate::appearance::load_in(&mut tx, &self.site.id).await?;
                let was = look.worn();
                look.take_on(&self.bundle.theme);
                self.plain = look.stand_ins(&self.bundle.theme);
                e.memo = Some(to_json(&(was, look.worn()))?);
                let actor = Actor {
                    user: &self.user,
                    ip: None,
                };
                e.revision = Some(store_look(&mut tx, actor, &self.site.id, look).await?);
                e.outcome = Outcome::Done;
                e.detail = look::other_font(&self.bundle.theme);
            } else {
                e.outcome = Outcome::Skipped;
                e.detail = Some("You may not change the look of this site any more.".to_owned());
            }
            self.entries[at] = e;
            self.settle(&mut tx, at).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    async fn make_look(&mut self) -> Result<(), Stop> {
        for at in self.pending(Step::Look) {
            if self.entries[at].source == imports::THEME {
                continue;
            }
            let mut tx = self.begin().await?;
            let mut e = self.entries[at].clone();
            let bundle = Arc::clone(&self.bundle);
            let menu = look::menu(&bundle, &self.plan);
            let mut links = Vec::new();
            for link in menu.links {
                // A page can fail, or land at another address than planned.
                let path = crate::appearance::page_slug(&link.href);
                let path = path.filter(|path| !path.is_empty());
                let is_there = match path {
                    Some(path) => addresses::in_the_way(&mut tx, &self.site.id, path, None)
                        .await?
                        .is_some(),
                    None => true,
                };
                if is_there {
                    links.push(link);
                }
            }
            let was = crate::appearance::load_in(&mut tx, &self.site.id).await?;
            let is_as_before = |then: &Replaces| then.menu == was.links;
            let why_not = if self.rights.approval {
                Some(NEEDS_APPROVAL)
            } else if !self.rights.look {
                Some("You may not change the menu of this site any more.")
            } else if links.is_empty() {
                Some("There was nothing for a menu to lead to.")
            } else if !self.replaces.as_ref().is_none_or(is_as_before) {
                Some("Somebody changed the menu since the import began, so it stays.")
            } else {
                None
            };
            if let Some(why) = why_not {
                e.outcome = Outcome::Skipped;
                e.detail = Some(why.to_owned());
            } else {
                let memo = to_json(&was)?;
                let mut next = was;
                let footer = match self.bundle.site.description.trim() {
                    "" => self.site.name.as_str(),
                    about => about,
                };
                next.frame(links, footer, &starter("blog")?, &starter("blank")?);
                let actor = Actor {
                    user: &self.user,
                    ip: None,
                };
                let now = store_look(&mut tx, actor, &self.site.id, next).await?;
                e.revision = Some(now);
                e.memo = Some(memo);
                e.outcome = Outcome::Done;
                e.detail = look::missing(&menu.left_out);
            }
            self.entries[at] = e;
            self.settle(&mut tx, at).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// Let the start page of the import take the place of the site's own.
    async fn take_front(&mut self) -> Result<(), Stop> {
        for at in self.pending(Step::Front) {
            let mut tx = self.begin().await?;
            let mut e = self.entries[at].clone();
            let is_it = |p: &Entry| match p.step {
                Step::Home => true,
                Step::Page => p.source.is_empty(),
                _ => false,
            };
            let mut new = None;
            for (i, p) in self.entries.iter().enumerate().filter(|(_, p)| is_it(p)) {
                let Some(id) = &p.target_id else { continue };
                let now = imports::present_in(&mut tx, id).await?;
                if now.is_some_and(|now| now.live && !now.trashed) {
                    new = Some((i, id.clone()));
                    break;
                }
            }
            let old = pages::front_in(&mut tx, &self.site.id).await?;
            let is_as_before = |then: &Replaces| {
                let now = old.as_ref().map(|(id, _)| id);
                now.is_none() || now == then.front.as_ref()
            };
            let why_not = if self.rights.approval {
                Some(NEEDS_APPROVAL)
            } else if !self.rights.publish {
                Some("You may not publish any more.")
            } else if !self.replaces.as_ref().is_none_or(is_as_before) {
                Some("Somebody chose another start page since the import began, so it stays.")
            } else {
                None
            };
            if let Some(why) = why_not {
                e.outcome = Outcome::Skipped;
                e.detail = Some(why.to_owned());
            } else if let Some((new, id)) = new {
                let empty = match &old {
                    Some((id, false)) => is_placeholder(&mut tx, id, &self.site.name).await?,
                    _ => false,
                };
                let actor = Actor {
                    user: &self.user,
                    ip: None,
                };
                crate::publish::set_home(&mut tx, actor, &id).await?;
                let now = imports::present_in(&mut tx, &id).await?;
                self.entries[new].revision = now.map(|p| p.revision);
                // It is not at the address it had until now.
                if let Some(own) = self.plan.pages.iter().find(|p| p.source.is_empty()) {
                    let moved = entries::renamed("", &own.path);
                    let detail = self.entries[new].detail.take();
                    let rest = detail.map(|d| d.replace(&moved, "").trim().to_owned());
                    self.entries[new].detail = rest.filter(|d| !d.is_empty());
                }
                self.settle(&mut tx, new).await?;
                e.outcome = Outcome::Done;
                e.target_id = old.map(|(id, _)| id);
                if let (true, Some(id)) = (empty, &e.target_id) {
                    pages::trash_in(&mut tx, id).await?;
                    e.memo = Some(TRASHED.to_owned());
                    e.detail = Some("The empty start page of the site is in the trash.".into());
                }
            } else {
                e.outcome = Outcome::Skipped;
                e.detail = Some(
                    "The imported start page is not online yet. Publish it, then make it the home page."
                        .into(),
                );
            }
            self.entries[at] = e;
            self.settle(&mut tx, at).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    async fn finish(mut self) -> Result<(), Stop> {
        let mut tx = self.begin().await?;
        let report = report::report(&self.bundle, &self.plan, &self.entries, &self.choices, {
            match (self.rights.publish, self.rights.approval) {
                (false, _) => Some("permission"),
                (_, true) => Some("approval"),
                _ => None,
            }
        });
        let made = |step: Step| {
            let done = self.of(step).filter(|e| e.outcome == Outcome::Done);
            done.count()
        };
        let detail = format!(
            "{} items, {} pages, {} files",
            made(Step::Item),
            made(Step::Page) + made(Step::List) + made(Step::Home),
            made(Step::File)
        );
        imports::set_report(&mut tx, &self.job.id, &to_json(&report)?).await?;
        if !imports::go(&mut tx, &self.job.id, &[State::Running], State::Done, None).await? {
            return Err(Stop::Cancelled);
        }
        audit::record(
            &mut *tx,
            "import.finish",
            Some(&self.user),
            Some(&self.job.id),
            None,
            Some(&detail),
        )
        .await?;
        announce(&mut tx, &self.site.id).await?;
        tx.commit().await?;
        // The export stays for a while when something can still come out of it.
        let failed = |e: &Entry| {
            let away = e.source.starts_with("http://") || e.source.starts_with("https://");
            away && e.step == Step::File && e.outcome == Outcome::Failed
        };
        let is_open = self.entries.iter().any(failed)
            || imports::unpublished(&self.state.pool, &self.job.id).await? > 0;
        if is_open {
            self.state.imports.forget(&self.job.id);
            webhooks::wake(self.state);
        } else {
            close(self.state, &self.job.id).await;
        }
        let new = self.of(Step::File).filter(|e| e.outcome == Outcome::Done);
        let new: Vec<&str> = new.filter_map(|e| e.target_id.as_deref()).collect();
        let seen = self.entries.iter().any(is_seen) || media::is_awaited(self.state, &new).await;
        if seen {
            self.owed.note();
            self.owed.pay().await;
        } else {
            self.owed.waive();
        }
        Ok(())
    }
}

/// Whether visitors notice what came of an entry: something is live, a new
/// collection came with a feed, or old addresses, the front of the site or the
/// menu lead somewhere else.
fn is_seen(e: &Entry) -> bool {
    let seen = matches!(
        e.step,
        Step::Collection | Step::Redirect | Step::Look | Step::Front
    );
    e.live == Live::Yes || (seen && e.outcome == Outcome::Done)
}

/// Whether a draft is still what a new site begins with: one heading that says
/// its name, and nobody plans to publish it.
async fn is_placeholder(tx: &mut Tx, id: &str, site: &str) -> Result<bool, DbError> {
    fn texts<'a>(node: &'a Node, count: &mut usize, out: &mut Vec<&'a str>) {
        *count += 1;
        out.extend(node.text.as_deref());
        node.children.iter().for_each(|n| texts(n, count, out));
    }
    let Some(page) = pages::get_in(tx, id).await? else {
        return Ok(false);
    };
    if imports::is_waiting(tx, &Target::page(id)).await? {
        return Ok(false);
    }
    let (mut count, mut found) = (0, Vec::new());
    texts(&page.tree, &mut count, &mut found);
    let known = |text: &&str| [site, page.title.as_str(), ""].contains(&text.trim());
    Ok(count <= 3 && found.iter().all(known))
}

fn starter(id: &str) -> Result<StarterLook, Stop> {
    crate::templates::load(id).map(|t| t.look).map_err(|e| {
        tracing::error!(error = ?e, "starter cannot be read");
        Stop::problem("The look of the site could not be set up.")
    })
}

/// Write the look of a site and return its new revision.
pub(super) async fn store_look(
    tx: &mut Tx,
    actor: Actor<'_>,
    site: &str,
    doc: Appearance,
) -> Result<i64, Stop> {
    let stored = crate::appearance::write_in(tx, actor, site, doc).await;
    let stored = stored.map_err(|e| {
        tracing::error!(answer = %e.body().1, "the look of a site cannot be stored");
        Stop::problem("The look of the site could not be set up.")
    })?;
    Ok(stored.revision().into())
}

/// Tell the webhooks once that much of a site is new or gone.
pub(super) async fn announce(tx: &mut Tx, site: &str) -> Result<(), DbError> {
    let event = Event::ContentUpdated {
        kind: "site".into(),
        id: site.to_owned(),
        collection_id: None,
        site_id: Some(site.to_owned()),
    };
    webhooks::queue_in(tx, &event).await
}

/// The file has done its work.
pub(super) async fn close(state: &AppState, job: &str) {
    state.imports.forget(job);
    super::remove_folder(state, job).await;
    webhooks::wake(state);
}

/// A date of the old site, which cannot be later than now. 0 stands for now.
fn past(ms: Option<i64>) -> i64 {
    ms.unwrap_or(0).clamp(0, gesso_db::now_ms())
}

/// Whether it was public at the old site, or was going to be.
fn is_public(e: &Entry) -> bool {
    e.memo.as_deref() == Some(imports::PUBLIC)
}

/// The day an entry went online at the old site. What never did has only the
/// day somebody wrote down for it, and not the one it was made on.
fn first_day(dates: &Dates, was_public: bool) -> Option<i64> {
    let made = dates.created.filter(|_| was_public);
    dates.scheduled.or(dates.published).or(made)
}

/// The items of an export by their collection and slug.
fn index(bundle: &ImportBundle) -> HashMap<(&str, &str), &BundleItem> {
    let mut out = HashMap::new();
    for c in &bundle.collections {
        for item in &c.items {
            out.insert((c.key.as_str(), item.slug.as_str()), item);
        }
    }
    out
}

/// Say one more thing about an entry.
fn add_detail(e: &mut Entry, text: &str) {
    let before = e.detail.take().map(|d| d + " ").unwrap_or_default();
    e.detail = Some(before + text);
}

fn fail(e: &mut Entry, why: String) {
    e.outcome = Outcome::Failed;
    e.live = Live::No;
    e.target_id = None;
    e.detail = Some(why);
}

fn item_id(e: &Entry) -> Option<((String, String), String)> {
    let id = e.target_id.clone()?;
    Some(((e.collection.clone(), e.source.clone()), id))
}

fn file_of(row: &gesso_db::media::Media) -> File {
    File {
        id: row.id.clone(),
        ext: row.ext.clone(),
        is_image: row.kind == "image",
    }
}

pub(super) fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_lowercase))
        .unwrap_or_default()
}

fn disk(e: &std::io::Error) -> Stop {
    tracing::error!(error = %e, "import file cannot be written");
    Stop::problem("The server could not save a file. Check that there is free space, then go on.")
}

/// Why the library does not take a file.
fn refused(e: MediaError) -> String {
    match e {
        MediaError::Unsupported => "The library does not take this type of file.",
        MediaError::Invalid(why) => return format!("It could not be read: {why}."),
        MediaError::TooLarge => "It is larger than the library allows.",
        MediaError::TooManyPixels => "The picture has too many pixels.",
        MediaError::TooMuchMemory => "It takes more memory than the server has for pictures.",
        MediaError::NoRoom => {
            "There is no room for it: pictures and files have reached the limit of this server."
        }
        MediaError::Busy | MediaError::Internal => "The server could not store it.",
    }
    .to_owned()
}

/// A fetched file on its way into the library.
struct Incoming {
    at: usize,
    entry: Entry,
    stored: Stored,
    name: String,
    alt: String,
    user: String,
}

impl Incoming {
    async fn keep(self, state: AppState) -> Result<(usize, Entry, Option<File>), Stop> {
        let job = {
            let dir = self.stored.path.parent().and_then(|p| p.parent());
            let name = dir.and_then(|d| d.file_name()).and_then(|n| n.to_str());
            name.unwrap_or_default().to_owned()
        };
        let (at, mut entry) = (self.at, self.entry);
        state.switch.writable().await;
        let kept =
            media::ingest_file(&state, &self.stored.path, &self.name, &self.alt, &self.user).await;
        let mut tx = match super::begin(&state, &job, State::Running).await {
            Ok(tx) => tx,
            Err(stop) => {
                if let Ok(kept) = kept {
                    media::rollback_ingested(&state, vec![kept]).await;
                }
                return Err(stop);
            }
        };
        let mut file = None;
        match &kept {
            Ok(kept) => {
                // Only a file that is new here goes away with the import.
                let is_new = match kept.new_row() {
                    Some(row) => gesso_db::media::insert_in(&mut tx, &row).await?,
                    None => false,
                };
                entry.outcome = match is_new {
                    true => Outcome::Done,
                    false => Outcome::Reused,
                };
                entry.target_id = Some(kept.row.id.clone());
                file = Some(file_of(&kept.row));
            }
            Err(e) => fail(&mut entry, refused(*e)),
        }
        imports::settle_in(&mut tx, &job, &entry).await?;
        tx.commit().await?;
        if let Ok(kept) = kept {
            kept.settled().await;
        }
        let _ = tokio::fs::remove_file(&self.stored.path).await;
        Ok((at, entry, file))
    }
}
