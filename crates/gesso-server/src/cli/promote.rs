//! `gesso promote`: what is different between two installations of a site, and
//! the pages, the design and the menu from one brought to the other.

use super::api::{is_missing, Api, Got, With};
use super::{media, Done, Site};
use crate::brand::thing::{needs, What};
use crate::config::Secret;
use crate::promote::{content, half, renamed, Carried, Line, Manifest, Over, FORMAT};
use gesso_core::changes::{patch_to, Node, Op};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct PromoteArgs {
    #[command(flatten)]
    pub ends: Ends,
    #[command(flatten)]
    pub how: How,
    #[command(subcommand)]
    pub command: Option<PromoteCommand>,
}

#[derive(Debug, Clone, clap::Args)]
pub struct Ends {
    /// Address of the installation to take from.
    #[arg(long, env = "GESSO_FROM_URL")]
    pub from: Option<String>,
    /// Its key. `content:read` and `media:read` are enough. Give it in the
    /// environment. Never printed.
    #[arg(long, env = "GESSO_FROM_KEY", hide_env_values = true)]
    pub from_key: Option<Secret>,
    /// Address of the installation to bring to.
    #[arg(long, global = true, env = "GESSO_TO_URL")]
    pub to: Option<String>,
    /// Its key. Give it in the environment. Never printed.
    #[arg(long, global = true, env = "GESSO_TO_KEY", hide_env_values = true)]
    pub to_key: Option<Secret>,
}

#[derive(Debug, Clone, Default, clap::Args)]
pub struct How {
    /// Only these: `pages/about`, `pages`, `parts`, `layouts`, `menu` or
    /// `design`. Everything without one.
    pub what: Vec<String>,
    /// Only show what is different. Ends with 1 when something is.
    #[arg(long, conflicts_with_all = ["yes", "publish"])]
    pub check: bool,
    /// Do not ask.
    #[arg(long)]
    pub yes: bool,
    /// Put it online too. Without this it waits as a release in the calendar.
    #[arg(long)]
    pub publish: bool,
    /// Take the drafts, and not what is online there.
    #[arg(long)]
    pub drafts: bool,
}

#[derive(Debug, Clone, clap::Subcommand)]
pub enum PromoteCommand {
    /// Take a promotion back: what visitors see, and the drafts.
    Undo {
        /// What `gesso promote` printed.
        id: String,
    },
}

pub(crate) async fn run(args: PromoteArgs, ask: &(dyn Fn(&str) -> bool + Sync)) -> Done<String> {
    let Ends {
        from,
        from_key,
        to,
        to_key,
    } = args.ends;
    let to = end("GESSO_TO", to, to_key)?;
    if let Some(PromoteCommand::Undo { id }) = args.command {
        return undo(&Api::new(&to)?, &id).await;
    }
    let from = end("GESSO_FROM", from, from_key)?;
    let (source, from, to) = (from.url.clone(), Api::new(&from)?, Api::new(&to)?);
    if from.host() == to.host() {
        return Err("Both addresses are the same installation.".into());
    }
    promote(&from, &to, &source, args.how, ask).await
}

/// One of the two, or what is missing about it. The key is never in a message.
fn end(name: &str, url: Option<String>, key: Option<Secret>) -> Done<Site> {
    let url = url.ok_or_else(|| {
        format!("Say which installation, with {name}_URL, like https://www.example.com.")
    })?;
    if key.as_ref().and_then(Secret::expose).is_none() {
        let why = format!(
            "There is no key for {url}. Make one in its editor under Settings, Connections, API keys, and put it into {name}_KEY."
        );
        return Err(why.into());
    }
    Ok(Site { url, key })
}

async fn undo(to: &Api, id: &str) -> Done<String> {
    let path = ["promotions", id, "undo"];
    let said = to.ask("POST", &path, With::default()).await?.data();
    let mut out = "Taken back. The site is as it was before.\n".to_owned();
    for form in said["stay"].as_array().into_iter().flatten() {
        let title = form.as_str().unwrap_or_default();
        out += &format!("The form “{title}” stays, since somebody may have answered it.\n");
    }
    Ok(out)
}

async fn manifest(api: &Api) -> Done<Manifest> {
    let got = api
        .get(&["promotion"])
        .await
        .map_err(|err| match is_missing(err.as_ref()) {
            true => format!(
                "{} has an older Gesso, which has no promotions. Update it first.",
                api.host()
            )
            .into(),
            false => err,
        })?;
    let got: Manifest = serde_json::from_value(got.data())?;
    if got.format != FORMAT {
        let why = format!(
            "{} has Gesso {}, and this is {}. Both need the same version.",
            api.host(),
            got.version,
            env!("CARGO_PKG_VERSION")
        );
        return Err(why.into());
    }
    Ok(got)
}

async fn carried(api: &Api, line: &Line, live: bool) -> Done<Carried> {
    let path = ["promotion", &line.kind, &line.id];
    let with = With {
        query: &[("live", live.to_string())],
        ..With::default()
    };
    Ok(serde_json::from_value(
        api.ask("GET", &path, with).await?.data(),
    )?)
}

/// What somebody chose, by the words in the help.
struct Chosen(Vec<String>);

impl Chosen {
    fn new(what: Vec<String>) -> Self {
        let trim = |one: String| one.trim_matches('/').to_owned();
        Self(what.into_iter().map(trim).collect())
    }

    fn all(&self) -> bool {
        self.0.is_empty()
    }

    fn has(&self, word: &str) -> bool {
        self.all() || self.0.iter().any(|one| one == word)
    }

    fn takes(&self, line: &Line) -> bool {
        self.has(&format!("{}s", line.kind)) || self.0.contains(&line.name())
    }

    /// A word that names nothing there.
    fn unknown(&self, there: &Manifest) -> Option<&str> {
        let words = ["pages", "parts", "layouts", "forms", "menu", "design"];
        let known = |one: &String| {
            words.contains(&one.as_str()) || there.things.iter().any(|line| line.name() == *one)
        };
        self.0.iter().find(|one| !known(one)).map(String::as_str)
    }
}

/// Something that is not the same on both sides.
struct Different {
    line: Line,
    /// It with its blocks, and the ids that its files have on the other side.
    carried: Carried,
    /// What people read about it.
    about: Vec<String>,
}

/// The same thing on the other side: by its id, or a page by its address.
fn twin<'a>(line: &Line, there: &'a Manifest) -> Option<&'a Line> {
    let same_kind = |other: &&Line| other.kind == line.kind;
    let by_id = there.things.iter().filter(same_kind);
    let by_id = by_id.clone().find(|other| other.id == line.id);
    by_id.or_else(|| {
        let mut pages = there.things.iter().filter(same_kind);
        pages.find(|other| line.kind == "page" && other.slug == line.slug)
    })
}

async fn promote(
    from: &Api,
    to: &Api,
    source: &str,
    how: How,
    ask: &(dyn Fn(&str) -> bool + Sync),
) -> Done<String> {
    let (here, there) = (manifest(from).await?, manifest(to).await?);
    let chosen = Chosen::new(how.what);
    if let Some(word) = chosen.unknown(&here) {
        let why = format!("There is no {word} at {}. Pages are written like pages/about, and the home page is pages/index.", from.host());
        return Err(why.into());
    }
    let live = !how.drafts;
    let wanted = |line: &&Line| !live || line.live.is_some();
    let offline = here.things.iter().filter(|line| !wanted(line)).count();
    let mut queue: Vec<&Line> = here
        .things
        .iter()
        .filter(|line| line.kind != "form" && wanted(line) && chosen.takes(line))
        .collect();
    // Named by hand, and nobody sees it there.
    if let Some(line) = (here.things.iter())
        .find(|line| !chosen.all() && !wanted(line) && chosen.0.contains(&line.name()))
    {
        let why = format!(
            "{} is not online at {}. Publish it there, or take the draft with --drafts.",
            line.name(),
            from.host()
        );
        return Err(why.into());
    }

    let mut all: Vec<Different> = Vec::new();
    let mut looked: BTreeSet<String> = BTreeSet::new();
    let mut also: BTreeSet<String> = BTreeSet::new();
    let mut files = Files {
        known: there.files.clone(),
        fresh: BTreeMap::new(),
    };
    while let Some(line) = queue.pop() {
        if !looked.insert(line.id.clone()) {
            continue;
        }
        let name = if live {
            line.live.as_ref()
        } else {
            Some(&line.draft)
        };
        let over = twin(line, &there);
        let same = |over: &Line| {
            name == Some(&over.draft) && (over.live.as_ref() == name || line.kind == "form")
        };
        if over.is_some_and(same) {
            continue;
        }
        let mut one = carried(from, line, live).await?;
        for file in &one.thing.files {
            files.look(to, &file.id).await?;
        }
        one = renamed(&one, &files.known)?;
        let new = content(&one.thing);
        if over.is_some_and(|over| over.draft == new && over.live.as_ref() == Some(&new)) {
            continue;
        }
        // What it cannot be without goes along when it is not there.
        let (ids, slugs) = needs(&one.thing);
        if let Some(slug) = slugs.iter().find(|slug| !there.collections.contains(*slug)) {
            let why = format!("{} shows the content type “{slug}”, which is not at {}. Bring the content types first, with gesso schema pull and push.", line.name(), to.host());
            return Err(why.into());
        }
        for id in ids {
            let Some(needed) = here.things.iter().find(|line| line.id == id) else {
                continue;
            };
            match twin(needed, &there) {
                None => queue.push(needed),
                Some(_) if chosen.takes(needed) || looked.contains(&id) => {}
                Some(other) if other.live != needed.live => drop(also.insert(needed.name())),
                Some(_) => {}
            }
        }
        let about = match over {
            None => vec!["new".to_owned()],
            Some(over) if over.draft == new => vec!["there already, but not online".to_owned()],
            Some(over) => {
                let now = carried(to, over, false).await?;
                let mut about = described(&now, &one);
                if over.live.as_ref().is_some_and(|live| *live != over.draft) {
                    about.push(
                        "the draft there has changes that are not online; they go into its history"
                            .to_owned(),
                    );
                }
                if let Some(release) = &over.release {
                    about.push(format!("it is in the release “{release}” there"));
                }
                about
            }
        };
        one.over = over.map(|over| Over {
            id: over.id.clone(),
            revision: over.revision,
        });
        all.push(Different {
            line: line.clone(),
            carried: one,
            about,
        });
    }
    all.sort_by_key(|one| (one.line.kind.clone(), one.line.name()));

    let mut theirs = here.look.clone();
    for file in hashes(&theirs) {
        files.look(to, &file).await?;
    }
    theirs = renamed(&theirs, &files.known)?;
    let differs = |menu: bool| {
        let (new, now) = (half(&theirs, menu), half(&there.look, menu));
        let keys: Vec<String> = different(&new, &now);
        (!keys.is_empty()).then_some((new, keys))
    };
    let menu = differs(true).filter(|_| chosen.has("menu"));
    let design = differs(false).filter(|_| chosen.has("design"));

    let mut out = format!("{} → {}\n\n", from.host(), to.host());
    for one in &all {
        out += &format!("{}: {}\n", one.line.name(), one.about.join(", "));
    }
    if let Some((new, _)) = &menu {
        out += &format!("menu: {}\n", menu_in_words(new, &there.look));
    }
    if let Some((_, keys)) = &design {
        let words: Vec<&str> = keys.iter().map(|key| part_in_words(key)).collect();
        out += &format!("design: {}\n", words.join(", "));
    }
    let count = all.len() + usize::from(menu.is_some()) + usize::from(design.is_some());
    let mut notes = String::new();
    if !also.is_empty() {
        let names: Vec<String> = also.into_iter().collect();
        notes += &format!(
            "Also different, and not taken along: {}\n",
            names.join(", ")
        );
    }
    if chosen.all() {
        let only = there.things.iter().filter(|line| {
            line.kind == "page"
                && !here
                    .things
                    .iter()
                    .any(|one| twin(one, &there).is_some_and(|t| t.id == line.id))
        });
        let only: Vec<String> = only.map(Line::name).collect();
        if !only.is_empty() {
            notes += &format!("Only at {}, and it stays: {}\n", to.host(), short(&only));
        }
        if live && offline > 0 {
            notes += &format!(
                "Not online at {}, and left out: {offline}. --drafts takes them along.\n",
                from.host()
            );
        }
    }
    if count == 0 {
        return Ok(format!("{} is as {}.\n{notes}", to.host(), from.host()));
    }
    out += &notes;
    if how.check {
        print(&out);
        let many = if count == 1 {
            "One difference."
        } else {
            "There are differences."
        };
        return Err(many.into());
    }

    // The other side tries all of it before anybody is asked. Pictures are not
    // there yet, so they cannot be in the way.
    let mut body = json!({
        "source": source_of(source),
        "things": all.iter().map(|one| &one.carried).collect::<Vec<_>>(),
        "look": there.look,
        "check": true,
    });
    if let Some((new, _)) = &menu {
        body["menu"] = json!(new);
    }
    if let Some((new, _)) = &design {
        body["design"] = json!(new);
    }
    to.send("POST", &["promotions"], &body).await?;
    print(&out);
    let new = files.fresh.len();
    if new > 0 {
        print(&format!("Pictures and files that go along: {new}\n"));
    }
    let question = match how.publish {
        true => format!("Bring this to {} and put it online?", to.host()),
        false => format!("Bring this to {}? Visitors do not see it yet.", to.host()),
    };
    if !how.yes && !ask(&question) {
        return Err("Nothing was changed. Say yes, or use --yes where nobody can answer.".into());
    }

    files.bring(from, to).await?;
    let sent: Vec<Carried> = all.iter().map(|one| one.carried.clone()).collect();
    body["things"] = json!(renamed(&sent, &files.known)?);
    for key in ["menu", "design"] {
        if body.get(key).is_some() {
            body[key] = renamed(&body[key].clone(), &files.known)?;
        }
    }
    let used: BTreeMap<&String, &String> = files
        .known
        .iter()
        .filter(|(theirs, _)| files.fresh.contains_key(*theirs))
        .collect();
    body["files"] = json!(used);
    body["check"] = json!(false);
    let done = to.send("POST", &["promotions"], &body).await?.data();
    let id = done["id"].as_str().unwrap_or_default();
    let back = format!("To take all of it back: gesso promote undo {id}\n");
    let release = done["release"]["name"].as_str().unwrap_or_default();
    if done["seen"].as_array().is_none_or(Vec::is_empty) {
        return Ok(format!("Stored. {back}"));
    }
    if !how.publish {
        return Ok(format!(
            "Waits in the calendar as the release “{release}”. Look at it there and publish it.\n{back}"
        ));
    }
    let seen = json!({ "seen": done["seen"] });
    match to.send("POST", &["promotions", id, "publish"], &seen).await {
        Ok(said) => Ok(online(&said, &back)),
        Err(err) => Err(format!(
            "Not online yet: {err}\nIt waits in the calendar as the release “{release}”.\n{}",
            back.trim_end()
        )
        .into()),
    }
}

fn online(said: &Got, back: &str) -> String {
    match said.body["data"]["siteError"].as_str() {
        Some(why) => {
            format!("Published, but the files of the site could not be written: {why}\n{back}")
        }
        None => format!("Online.\n{back}"),
    }
}

/// Before a question, where the answer of the command is not known yet.
fn print(text: &str) {
    // Tests read the result, and a reader that has enough is no failure.
    let _ = super::say(text);
}

/// Without what stands behind the host, and without a name or a password that
/// somebody wrote into the address.
fn source_of(url: &str) -> String {
    let url = url::Url::parse(url).ok();
    let host = url.and_then(|url| {
        let port = url
            .port()
            .map(|port| format!(":{port}"))
            .unwrap_or_default();
        Some(format!("{}{port}", url.host_str()?))
    });
    host.unwrap_or_else(|| "another installation".to_owned())
        .chars()
        .take(90)
        .collect()
}

fn short(names: &[String]) -> String {
    let first = names.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(8) {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

// ---- Files ---------------------------------------------------------------

#[derive(Default)]
struct Files {
    /// What each is called on the other side, when that is another name.
    known: BTreeMap<String, String>,
    /// Those that have to go along.
    fresh: BTreeMap<String, ()>,
}

fn hashes(look: &Map<String, Value>) -> Vec<String> {
    let text = Value::Object(look.clone()).to_string();
    let runs = text.split(|c: char| !(c.is_ascii_digit() || ('a'..='f').contains(&c)));
    let all: BTreeSet<&str> = runs
        .filter(|run| crate::media::store::is_hash(run))
        .collect();
    all.into_iter().map(str::to_owned).collect()
}

impl Files {
    /// Ask whether the other side has this file, once.
    async fn look(&mut self, to: &Api, id: &str) -> Done {
        if self.known.contains_key(id) || self.fresh.contains_key(id) {
            return Ok(());
        }
        match to.get(&["media", id]).await {
            // Under the same id, so that nobody asks again.
            Ok(_) => drop(self.known.insert(id.to_owned(), id.to_owned())),
            Err(err) if is_missing(err.as_ref()) => drop(self.fresh.insert(id.to_owned(), ())),
            Err(err) => return Err(err),
        }
        Ok(())
    }

    /// Bring those that are missing, one after the other.
    async fn bring(&mut self, from: &Api, to: &Api) -> Done {
        for id in self.fresh.keys() {
            let file = from.get(&["media", id]).await?.data();
            let src = file["src"].as_str().unwrap_or_default();
            let bytes = from.file(src).await?;
            let name = file["name"].as_str().unwrap_or("file");
            let (kind, body) = media::form(name, &bytes);
            let with = With {
                raw: Some((&kind, &body)),
                ..With::default()
            };
            let sent = to.ask("POST", &["media"], with).await;
            let sent = sent.map_err(|err| format!("{name}: {err}"))?.data();
            let ours = sent["id"].as_str().unwrap_or_default().to_owned();
            if let Some(alt) = file["alt"].as_str().filter(|alt| !alt.is_empty()) {
                if sent["alt"].as_str().unwrap_or_default().is_empty() {
                    let body = json!({ "alt": alt });
                    to.send("PATCH", &["media", &ours], &body).await?;
                }
            }
            self.known.insert(id.clone(), ours);
        }
        Ok(())
    }
}

// ---- Differences in words ------------------------------------------------

fn tree(one: &Carried) -> Option<Node> {
    match &one.thing.what {
        What::Page { tree, .. } | What::Part { tree } | What::Layout { tree, .. } => {
            let mut tree = tree.clone();
            tree.id.clear();
            Some(tree)
        }
        _ => None,
    }
}

fn described(now: &Carried, new: &Carried) -> Vec<String> {
    let mut out = Vec::new();
    if now.thing.title != new.thing.title {
        out.push(format!(
            "name “{}” → “{}”",
            now.thing.title, new.thing.title
        ));
    }
    if let (
        What::Page { slug, seo, .. },
        What::Page {
            slug: to,
            seo: next,
            ..
        },
    ) = (&now.thing.what, &new.thing.what)
    {
        if slug != to {
            out.push(format!("address /{slug} → /{to}"));
        }
        if seo != next {
            out.push("search settings".to_owned());
        }
    }
    if let (Some(now), Some(new)) = (tree(now), tree(new)) {
        let (mut added, mut gone, mut changed) = (0, 0, BTreeSet::new());
        for op in patch_to(&now, &new) {
            match op {
                Op::Insert { .. } => added += 1,
                Op::Remove { .. } => gone += 1,
                op => drop(changed.insert(id_of(&op).to_owned())),
            }
        }
        let count = |n: usize, word: &str| match n {
            1 => format!("1 block {word}"),
            n => format!("{n} blocks {word}"),
        };
        for (n, word) in [(changed.len(), "changed"), (added, "new"), (gone, "gone")] {
            if n > 0 {
                out.push(count(n, word));
            }
        }
    }
    if out.is_empty() {
        out.push("changed".to_owned());
    }
    out
}

fn id_of(op: &Op) -> &str {
    match op {
        Op::Insert { parent, .. } => parent,
        Op::Remove { id }
        | Op::Move { id, .. }
        | Op::Set { id, .. }
        | Op::Unset { id, .. }
        | Op::SetStyle { id, .. }
        | Op::UnsetStyle { id, .. }
        | Op::SetBinding { id, .. }
        | Op::SetContent { id, .. } => id,
    }
}

/// Keys that say something else. What the other side says nothing about and
/// what is empty is no difference.
fn different(new: &Map<String, Value>, now: &Map<String, Value>) -> Vec<String> {
    let empty = |value: Option<&Value>| match value {
        None | Some(Value::Null) => true,
        Some(Value::Object(all)) => all
            .values()
            .all(|one| one.is_null() || one.as_array().is_some_and(Vec::is_empty)),
        Some(Value::Array(all)) => all.is_empty(),
        Some(Value::String(text)) => text.is_empty(),
        Some(_) => false,
    };
    let keys: BTreeSet<&String> = new.keys().chain(now.keys()).collect();
    let differs = |key: &&String| {
        let (new, now) = (new.get(*key), now.get(*key));
        // A site from before these cannot take them away from a newer one.
        let older = new.is_none() && matches!(key.as_str(), "header" | "footer" | "look");
        !older && new != now && !(empty(new) && empty(now))
    };
    keys.into_iter().filter(differs).cloned().collect()
}

fn part_in_words(key: &str) -> &str {
    match key {
        "theme" => "colors and fonts",
        "design" => "names and styles",
        "header" => "header",
        "footer" => "footer",
        "around" => "shared parts around every page",
        "favicon" => "icon",
        "webfont_url" | "webfont_family" => "web font",
        "look" => "version of the look",
        other => other,
    }
}

fn menu_in_words(new: &Map<String, Value>, now: &Map<String, Value>) -> String {
    let labels = |look: &Map<String, Value>| -> Vec<String> {
        let links = look.get("links").and_then(Value::as_array);
        let links = links.into_iter().flatten();
        links
            .map(|link| link["label"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let (new, now) = (labels(new), labels(now));
    let only = |a: &[String], b: &[String]| -> Vec<String> {
        a.iter().filter(|one| !b.contains(one)).cloned().collect()
    };
    let (added, gone) = (only(&new, &now), only(&now, &new));
    let mut out = Vec::new();
    if !added.is_empty() {
        out.push(format!("new: {}", short(&added)));
    }
    if !gone.is_empty() {
        out.push(format!("gone: {}", short(&gone)));
    }
    match out.is_empty() {
        true => "changed".to_owned(),
        false => out.join(", "),
    }
}
