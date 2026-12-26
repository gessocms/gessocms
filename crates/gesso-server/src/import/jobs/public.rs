//! Read a WordPress site at its address, the way any visitor can: published
//! pages, posts and pictures. Nothing is changed there and no password is
//! asked for. One question after the other, with a pause, and never more than
//! [`MAX_ASKED`], so that a small server keeps up.

use super::{folder, Stop, SOURCE};
use crate::http::AppState;
use crate::import::html;
use crate::import::migrate::{fetch_document, FetchError};
use gesso_db::imports::{self, Job, State};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use url::Url;

const MAX_ASKED: usize = 1_500;
const MAX_ANSWER: u64 = 32 * 1024 * 1024;
/// Kept in memory while it is read, so less than a file may have.
const MAX_ALL: usize = 128 * 1024 * 1024;
const PER_PAGE: usize = 50;
const PAUSE: Duration = Duration::from_millis(150);
/// Where a page declares its colours.
const MAX_CSS: usize = 256 * 1024;

const POST: &str = "id,slug,link,status,type,title,content,excerpt,date_gmt,modified_gmt,parent,menu_order,featured_media,author,sticky,yoast_head_json,acf";

/// Kinds that are settings of the old site, or that nobody may read.
const NOT_CONTENT: &[&str] = &[
    "attachment",
    "nav_menu_item",
    "wp_block",
    "wp_template",
    "wp_template_part",
    "wp_global_styles",
    "wp_navigation",
    "wp_font_family",
    "wp_font_face",
    "elementor_library",
    "e-floating-buttons",
    "e-landing-page",
];

/// The address where the site answers questions, when the page names one on its
/// own host.
pub(super) fn door(root: &html::Element, at: &Url) -> Option<Url> {
    fn find(el: &html::Element) -> Option<&String> {
        let is_it = el.tag == "link"
            && el
                .attrs
                .get("rel")
                .is_some_and(|r| r.trim() == "https://api.w.org/");
        if is_it {
            return el.attrs.get("href");
        }
        el.children.iter().find_map(|child| match child {
            html::Child::Element(e) => find(e),
            html::Child::Text(_) => None,
        })
    }
    let door = at.join(find(root)?).ok()?;
    let host = |u: &Url| {
        u.host_str()
            .map(|h| h.trim_start_matches("www.").to_owned())
    };
    (host(&door) == host(at) && matches!(door.scheme(), "http" | "https")).then_some(door)
}

struct Visit<'a> {
    state: &'a AppState,
    job: &'a Job,
    dir: PathBuf,
    door: Url,
    file: tokio::fs::File,
    asked: usize,
    bytes: usize,
    is_cut: bool,
}

/// Write everything the site says into the file that the import reads.
pub(super) async fn fetch(state: &AppState, job: &Job, door: Url, page: &str) -> Result<(), Stop> {
    let dir = folder(state, &job.id).join("answers");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| disk(&e))?;
    let part = dir.join("site.part");
    let mut visit = Visit {
        state,
        job,
        file: tokio::fs::File::create(&part).await.map_err(|e| disk(&e))?,
        dir: dir.clone(),
        door,
        asked: 0,
        bytes: 0,
        is_cut: false,
    };
    visit.all(page).await?;
    visit.file.flush().await.map_err(|e| disk(&e))?;
    drop(visit);
    let done = folder(state, &job.id).join(SOURCE);
    tokio::fs::rename(&part, done).await.map_err(|e| disk(&e))?;
    let _ = tokio::fs::remove_dir_all(&dir).await;
    Ok(())
}

fn disk(e: &std::io::Error) -> Stop {
    tracing::error!(error = %e, "what a site says cannot be kept");
    Stop::problem("The site could not be saved on the server.")
}

impl Visit<'_> {
    /// The answer to a question, or `None` when the site does not give one.
    async fn ask(&mut self, path: &str, query: &[(&str, String)]) -> Result<Option<Value>, Stop> {
        if self.asked >= MAX_ASKED || self.bytes > MAX_ALL {
            self.is_cut = true;
            return Ok(None);
        }
        if self.asked > 0 {
            tokio::time::sleep(PAUSE).await;
        }
        self.asked += 1;
        let job = imports::get(&self.state.pool, &self.job.id).await?;
        if job.is_none_or(|j| j.state != State::Reading) {
            return Err(Stop::Cancelled);
        }
        let mut url = self.door.clone();
        // `/wp-json/` and `/?rest_route=/` are the same door.
        let route = url
            .query_pairs()
            .find(|(k, _)| k == "rest_route")
            .map(|(_, v)| v.into_owned());
        match route {
            Some(route) => {
                url.query_pairs_mut().clear().append_pair(
                    "rest_route",
                    &format!("{}/{path}", route.trim_end_matches('/')),
                );
            }
            None => {
                let own = format!("{}/{path}", url.path().trim_end_matches('/'));
                url.set_path(&own);
            }
        }
        for (key, value) in query {
            url.query_pairs_mut().append_pair(key, value);
        }
        let allow = self.state.config.import_test_allow_loopback;
        let path = match fetch_document(url.as_str(), &self.dir, MAX_ANSWER, allow).await {
            Ok(path) => path,
            // A door that is closed for some things, or behind the last page.
            Err(FetchError::Status(_)) => return Ok(None),
            Err(e) => return Err(Stop::problem(format!("The site stopped answering. {e}"))),
        };
        let bytes = read(&path).await?;
        self.bytes += bytes.len();
        Ok(serde_json::from_slice(&bytes).ok())
    }

    async fn write(&mut self, line: &Value) -> Result<(), Stop> {
        let mut text = line.to_string();
        text.push('\n');
        self.file
            .write_all(text.as_bytes())
            .await
            .map_err(|e| disk(&e))
    }

    /// Every entry of a list, page after page.
    async fn list(&mut self, base: &str, fields: &str, head: &Value) -> Result<Vec<u64>, Stop> {
        let mut files = Vec::new();
        for page in 1..=MAX_ASKED {
            let query = [
                ("per_page", PER_PAGE.to_string()),
                ("page", page.to_string()),
                ("orderby", "id".to_owned()),
                ("order", "asc".to_owned()),
                ("_fields", fields.to_owned()),
            ];
            let Some(Value::Array(list)) = self.ask(&format!("wp/v2/{base}"), &query).await? else {
                break;
            };
            let count = list.len();
            files.extend(
                list.iter()
                    .filter_map(|p| p["featured_media"].as_u64())
                    .filter(|id| *id > 0),
            );
            let mut line = head.clone();
            line["list"] = Value::Array(list);
            if count > 0 {
                self.write(&line).await?;
            }
            if count < PER_PAGE {
                break;
            }
        }
        Ok(files)
    }

    async fn all(&mut self, page: &str) -> Result<(), Stop> {
        let about = [("_fields", "name,description,url,home,gmt_offset".to_owned())];
        let about = self.ask("", &about).await?.unwrap_or_default();
        let css = css_of(page);
        let mut home = self.door.clone();
        home.set_query(None);
        let home = about["home"].as_str().map_or_else(
            || home.join("/").map(String::from).unwrap_or_default(),
            str::to_owned,
        );
        // The first line: what the file is, and the site itself.
        let first = format!(
            "{{\"gesso_site\":1,\"part\":\"site\",\"name\":{},\"description\":{},\"home\":{},\"language\":{},\"css\":{}}}\n",
            about["name"], about["description"], json!(home), json!(language(page)), json!(css),
        );
        self.file
            .write_all(first.as_bytes())
            .await
            .map_err(|e| disk(&e))?;

        let kinds = [("_fields", "slug,rest_base,taxonomies".to_owned())];
        let kinds = self.ask("wp/v2/types", &kinds).await?;
        let mut bases: Vec<String> = Vec::new();
        for kind in kinds
            .as_ref()
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(_, k)| k)
            .take(60)
        {
            let slug = kind["slug"].as_str().unwrap_or("");
            if let Some(base) = kind["rest_base"]
                .as_str()
                .filter(|b| is_name(b) && !NOT_CONTENT.contains(&slug))
            {
                bases.push(base.to_owned());
            }
        }
        // A blog with many posts must not push out the pages.
        bases.sort_by_key(|base| base != "pages");
        if bases.is_empty() {
            bases = vec!["pages".into(), "posts".into()];
        }
        let groups = [("_fields", "slug,rest_base".to_owned())];
        let groups = self.ask("wp/v2/taxonomies", &groups).await?;
        let groups: Vec<Value> = groups
            .as_ref()
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(_, g)| g.clone())
            .take(60)
            .collect();
        self.write(&json!({ "part": "taxonomies", "list": groups }))
            .await?;
        let mut fields = POST.to_owned();
        for group in &groups {
            let (Some(slug), Some(base)) = (group["slug"].as_str(), group["rest_base"].as_str())
            else {
                continue;
            };
            if is_name(base) && slug != "nav_menu" {
                fields.push(',');
                fields.push_str(base);
                let head = json!({ "part": "terms", "taxonomy": slug });
                self.list(base, "id,slug,name,description,parent", &head)
                    .await?;
            }
        }
        self.list("users", "id,slug,name", &json!({ "part": "users" }))
            .await?;
        let mut files: BTreeSet<u64> = BTreeSet::new();
        for base in &bases {
            files.extend(
                self.list(base, &fields, &json!({ "part": "posts" }))
                    .await?,
            );
        }
        let files: Vec<u64> = files.into_iter().collect();
        for some in files.chunks(PER_PAGE) {
            let ids: Vec<String> = some.iter().map(u64::to_string).collect();
            let query = [
                ("include", ids.join(",")),
                ("per_page", PER_PAGE.to_string()),
                ("_fields", "id,source_url,alt_text,title".to_owned()),
            ];
            if let Some(list @ Value::Array(_)) = self.ask("wp/v2/media", &query).await? {
                self.write(&json!({ "part": "media", "list": list }))
                    .await?;
            }
        }
        if self.is_cut {
            self.write(&json!({ "part": "cut" })).await?;
        }
        Ok(())
    }
}

/// A name of the site goes into the address of the next question.
fn is_name(raw: &str) -> bool {
    (1..=80).contains(&raw.len())
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

async fn read(path: &Path) -> Result<Vec<u8>, Stop> {
    let bytes = tokio::fs::read(path).await.map_err(|e| disk(&e))?;
    let _ = tokio::fs::remove_file(path).await;
    Ok(bytes)
}

fn css_of(page: &str) -> String {
    let mut out = String::new();
    let mut rest = page;
    while let Some(at) = rest.find("<style") {
        rest = &rest[at..];
        let end = rest.find("</style").unwrap_or(rest.len());
        let one = &rest[..end];
        if (one.contains("--wp--preset--") || one.contains("--e-global-color-"))
            && out.len() + one.len() <= MAX_CSS
        {
            out.push_str(one);
        }
        rest = &rest[end..];
        rest = rest.strip_prefix("</style").unwrap_or(rest);
    }
    out
}

fn language(page: &str) -> String {
    let at = page.find("<html").map(|at| &page[at..]);
    let tag = at.and_then(|t| Some(&t[..t.find('>')?]));
    let raw = tag
        .and_then(|t| t.split_once("lang=\""))
        .and_then(|(_, r)| r.split_once('"'));
    raw.map(|(lang, _)| lang.chars().take(20).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_door_of_the_site_itself_is_used() {
        let at = Url::parse("https://www.old.example/").unwrap();
        let page = |href: &str| {
            html::parse_document(&format!(
                "<head><link rel=\"https://api.w.org/\" href=\"{href}\"></head>"
            ))
        };
        assert_eq!(
            door(&page("https://old.example/wp-json/"), &at)
                .unwrap()
                .as_str(),
            "https://old.example/wp-json/"
        );
        assert_eq!(
            door(&page("/?rest_route=/"), &at).unwrap().as_str(),
            "https://www.old.example/?rest_route=/"
        );
        assert!(door(&page("http://10.0.0.1/wp-json/"), &at).is_none());
        assert!(door(&page("file:///etc/passwd"), &at).is_none());
        assert!(is_name("wp_pages-2") && !is_name("../users") && !is_name(""));
    }
}
