//! `get_site`: the first thing an app asks.

use super::tools::{told as in_list, Answer, Call, Problem, Tool};
use super::words::site as say;
use crate::publish;
use crate::suggest::read::state;
use crate::suggest::told;
use gesso_core::blocks::Looks;
use gesso_core::content::Field;
use gesso_db::connections::Level;
use gesso_db::{collections, redirects, sites, standing, translations, DbError};
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::fmt::Write;

/// Pages and collections that are listed by name.
const PAGES: i64 = 100;
const COLLECTIONS: usize = 50;
const REDIRECTS: i64 = 30;
const FIELDS: usize = 30;
/// Characters of a name or title.
const NAME: usize = 120;

pub(super) const TOOL: Tool = Tool {
    name: "get_site",
    told: in_list,
    level: Level::Look,
    needs: &[],
    run: |call| Box::pin(run(call)),
};

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    #[default]
    Overview,
    Collections,
    Blocks,
    Design,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    #[serde(default)]
    part: Part,
}

async fn run(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Args = call.args()?;
    Ok(Answer::text(match args.part {
        Part::Overview => overview(&call).await?,
        Part::Collections => fields(&call).await?,
        Part::Blocks => format!(
            "{}\n\n{}{}\n{}\n\n{}\n{}\n{}\n{}",
            say::BLOCKS_HEAD,
            blocks(&call).await?,
            addons(&call).await?,
            say::SECTIONS_HEAD,
            told::sections(),
            say::STYLES_HEAD,
            told::styles(),
            told::moments()
        ),
        Part::Design => design(&call).await?,
    }))
}

/// Every block that is of use on this site.
async fn blocks(call: &Call<'_>) -> Result<Cow<'static, str>, DbError> {
    let mut conn = call.state.pool.acquire().await?;
    let all = translations::languages_in(&mut conn, &call.caller.site).await?;
    let told = told::blocks();
    if all.several() {
        return Ok(told.into());
    }
    let some = told.lines().filter(|line| !line.starts_with("languages:"));
    Ok(some
        .fold(String::new(), |out, line| out + line + "\n")
        .into())
}

async fn addons(call: &Call<'_>) -> Result<String, DbError> {
    let mut conn = call.state.pool.acquire().await?;
    crate::suggest::addon::told(&mut conn, &call.caller.site).await
}

/// Every field with what it takes.
async fn fields(call: &Call<'_>) -> Result<String, DbError> {
    let mut conn = call.state.pool.acquire().await?;
    let schema = gesso_db::bindings::schema_in(&mut conn, &call.caller.site).await?;
    let mut out = say::FIELDS_HEAD.to_owned();
    if schema.collections.is_empty() {
        let _ = write!(out, "\n\n{}", say::NO_COLLECTIONS);
    }
    for shape in &schema.collections {
        let kind = &shape.collection;
        let _ = write!(out, "\n\n{} {}", kind.slug, quoted(&kind.name));
        match &kind.route {
            Some(route) => {
                let _ = write!(out, ", at /{route}/...");
            }
            None => out.push_str(say::PRIVATE),
        }
        for field in &shape.fields {
            let title = kind.title_field.as_deref() == Some(&*field.key);
            let _ = write!(out, "\n  {}: {}", field.key, rules(field, title));
        }
    }
    Ok(out)
}

/// `select, required, one of news, event`.
fn rules(field: &Field, title: bool) -> String {
    let options = &field.options;
    let mut out = vec![field.field_type.as_str().to_owned()];
    let mut add = |rule: String| out.push(rule);
    if title {
        add("the title".into());
    }
    if field.required {
        add("required".into());
    }
    if options.unique {
        add("unique".into());
    }
    if let Some(of) = &options.collection {
        add(format!("of {of}"));
    }
    if !options.options.is_empty() {
        let all: Vec<&str> = options.options.iter().map(|one| &*one.value).collect();
        let many = if options.multiple { "any" } else { "one" };
        add(format!("{many} of {}", all.join(" | ")));
    }
    for (name, value) in [("from", &options.min), ("up to", &options.max)] {
        if let Some(value) = value {
            add(format!("{name} {value}"));
        }
    }
    if let Some(pattern) = &options.pattern {
        add(format!("like {pattern}"));
    }
    if !options.fields.is_empty() {
        let rows: Vec<String> = options
            .fields
            .iter()
            .map(|field| format!("{} ({})", field.key, field.field_type.as_str()))
            .collect();
        add(format!("rows of {{{}}}", rows.join(", ")));
    }
    if field.name.to_lowercase() != field.key {
        add(quoted(&field.name));
    }
    if !field.help.is_empty() {
        add(format!("help {}", quoted(&field.help)));
    }
    out.join(", ")
}

/// The names of the look with their values.
async fn design(call: &Call<'_>) -> Result<String, DbError> {
    let mut conn = call.state.pool.acquire().await?;
    let look = crate::appearance::load_in(&mut conn, &call.caller.site).await?;
    let mut out = say::DESIGN_HEAD.to_owned();
    out.push('\n');
    for one in look.settings() {
        let value = match &one.value {
            Some(value) => quoted(value),
            None => say::NO_VALUE.to_owned(),
        };
        let _ = write!(out, "\n{} {} = {value}", one.name, quoted(&one.title));
    }
    out.push('\n');
    for (family, head) in [
        (Looks::Text, say::TEXT_STYLES),
        (Looks::Button, say::BUTTON_STYLES),
        (Looks::Block, say::BLOCK_STYLES),
    ] {
        let all = look.design().all_looks(family).into_iter();
        let all: Vec<&str> = all.map(|one| &*one.id).collect();
        if !all.is_empty() {
            let _ = write!(out, "\n{head} {}", all.join(", "));
        }
    }
    Ok(out)
}

/// A text of the site on one line, in quotes, so that nothing in it can look
/// like a line of the answer.
fn quoted(text: &str) -> String {
    let mut short: String = text.chars().take(NAME).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    Value::String(short).to_string()
}

async fn overview(call: &Call<'_>) -> Result<String, DbError> {
    let site_id = &call.caller.site;
    // One moment of the site, whatever people do meanwhile.
    let mut tx = call.state.pool.begin().await?;
    let site = sites::get_in(&mut tx, site_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let menu = crate::appearance::load_in(&mut tx, site_id).await?;
    let pages = standing::pages_in(&mut tx, site_id, PAGES).await?;
    let all_pages: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pages
         WHERE site_id = ? AND deleted_at IS NULL AND page_kind = 'page'",
    )
    .bind(site_id)
    .fetch_one(&mut *tx)
    .await?;
    let kinds = collections::list_in(&mut tx, site_id).await?;
    let counts = collections::item_counts_in(&mut tx, site_id).await?;
    let fields = collections::list_site_fields_in(&mut tx, site_id).await?;
    let (redirects, all_redirects) = redirects::first_in(&mut tx, site_id, REDIRECTS).await?;
    tx.commit().await?;
    let zone = site.time_zone();

    let address = publish::public_url(&site, None, call.state.config.site_url.as_deref());
    let address = match address.as_str() {
        "" => say::NO_ADDRESS,
        address => address,
    };
    let mut out = String::new();
    // Writing to a string cannot fail.
    let _ = writeln!(out, "site {}", quoted(&site.name));
    let _ = writeln!(out, "public address: {address}");
    let _ = writeln!(out, "language: {}", publish::language(&site));
    let languages = gesso_core::languages::Languages::of(&site.settings);
    if languages.several() {
        let more = languages.more().iter();
        let more: Vec<String> = more
            .map(|lang| say::at_folder(lang, &gesso_core::languages::folder(lang)))
            .collect();
        let _ = writeln!(out, "other languages: {}", more.join(", "));
        let _ = writeln!(out, "{}", say::TRANSLATE);
    }
    let _ = writeln!(out, "this connection may: {}", say::may(call.caller.level));

    out.push_str("\nmenu:\n");
    for entry in menu.links() {
        let indent = "  ".repeat(usize::from(entry.depth) + 1);
        let _ = writeln!(
            out,
            "{indent}{} -> {}",
            quoted(&entry.label),
            quoted(&entry.href)
        );
    }
    if menu.links().is_empty() {
        let _ = writeln!(out, "  {}", say::NO_MENU);
    }

    let _ = writeln!(out, "\npages ({all_pages}):");
    for (slug, title, standing) in &pages {
        let home = if slug.is_empty() { say::HOME } else { "" };
        let state = state(standing, &zone);
        let _ = writeln!(out, "  /{slug}{home} {}: {state}", quoted(title));
    }
    if pages.is_empty() {
        let _ = writeln!(out, "  {}", say::NO_PAGES);
    }
    let rest = all_pages - pages.len() as i64;
    if rest > 0 {
        let _ = writeln!(out, "  {}, {}", say::more(rest), say::FIND_REST);
    }

    let _ = writeln!(out, "\ncollections ({}):", kinds.len());
    for kind in kinds.iter().take(COLLECTIONS) {
        let (count, live) = counts.get(&kind.id).copied().unwrap_or_default();
        let _ = write!(
            out,
            "  {} {}: {}, {live} live",
            kind.slug,
            quoted(&kind.name),
            say::entries(count)
        );
        match &kind.route {
            Some(route) => {
                let _ = write!(out, ", at /{route}/...");
            }
            None => out.push_str(say::PRIVATE),
        }
        out.push('\n');
        let own: Vec<&str> = fields
            .iter()
            .filter(|field| field.collection_id == kind.id)
            .map(|field| field.key.as_str())
            .collect();
        if !own.is_empty() {
            let _ = write!(
                out,
                "    fields: {}",
                own[..own.len().min(FIELDS)].join(", ")
            );
            if own.len() > FIELDS {
                let _ = write!(out, ", {}", say::more((own.len() - FIELDS) as i64));
            }
            out.push('\n');
        }
    }
    if kinds.is_empty() {
        let _ = writeln!(out, "  {}", say::NO_COLLECTIONS);
    } else if kinds.len() > COLLECTIONS {
        let _ = writeln!(out, "  {}", say::more((kinds.len() - COLLECTIONS) as i64));
    }

    if !redirects.is_empty() {
        let _ = writeln!(out, "\nredirects ({all_redirects}):");
    }
    for one in &redirects {
        let to = one.to.as_deref().map(|to| format!("/{to}"));
        let to = to.as_deref().unwrap_or(say::NOWHERE);
        let _ = writeln!(out, "  /{} -> {to}", one.source);
    }
    let rest = all_redirects - redirects.len() as i64;
    if rest > 0 {
        let _ = writeln!(out, "  {}", say::more(rest));
    }
    out.truncate(out.trim_end().len());
    Ok(out)
}
