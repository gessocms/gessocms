//! Which generator a folder belongs to, and where it would have put each file.

use super::front;
use crate::import::migrate::build::some;
use crate::import::migrate::dates;
use crate::import::migrate::slug::slugify;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generator {
    Hugo,
    Jekyll,
    Astro,
    /// Eleventy and folders without a sign of their maker.
    Plain,
}

/// Folder names that hold articles whatever the front matter says.
const ARTICLES: &[&str] = &[
    "posts", "post", "blog", "articles", "article", "news", "writing", "journal", "notes",
    "stories",
];

pub struct Site {
    pub generator: Generator,
    /// Settings of the site, keys in lowercase.
    pub config: Map<String, Value>,
    /// Folder all content is in, with a trailing slash, or empty.
    content: &'static str,
}

/// One text file of the folder.
#[derive(Debug, Default)]
pub struct File {
    /// Path in the archive.
    pub path: String,
    pub front: Map<String, Value>,
    pub body: String,
    /// Folders below the content folder.
    pub dirs: Vec<String>,
    /// File name without date and ending.
    pub stem: String,
    pub is_index: bool,
    /// Hugo's `_index.md`: about the folder, not in it.
    pub is_section: bool,
    pub draft_folder: bool,
    /// Day named at the start of the file name.
    pub day: Option<i64>,
    /// Astro keeps pages and collections apart.
    pub is_page: bool,
}

impl File {
    /// The first of `keys` that holds something, compared in lowercase.
    pub fn get(&self, keys: &[&str]) -> Option<&Value> {
        keys.iter().find_map(|k| {
            self.front
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(k))
                .map(|(_, v)| v)
                .filter(|v| !v.is_null() && v.as_str() != Some(""))
        })
    }

    pub fn text(&self, keys: &[&str]) -> Option<String> {
        match self.get(keys)? {
            Value::String(s) => some(s),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }

    pub fn moment(&self, keys: &[&str]) -> Option<i64> {
        dates::millis(&self.text(keys)?)
    }

    pub fn date(&self) -> Option<i64> {
        self.moment(&[
            "date",
            "pubDate",
            "publishDate",
            "published",
            "publishedAt",
            "published_at",
            "datePublished",
            "created",
            "createdAt",
        ])
        .or(self.day)
    }

    /// Name of the file, or of its folder when it is an index.
    pub fn name(&self) -> &str {
        match self.is_index || self.is_section {
            true => self.dirs.last().map_or("", String::as_str),
            false => &self.stem,
        }
    }
}

impl Site {
    /// `configs` are the settings files found, by path.
    pub fn detect(paths: &[&str], configs: &BTreeMap<String, String>) -> Self {
        let has = |p: &str| paths.iter().any(|x| x.eq_ignore_ascii_case(p));
        let under = |p: &str| paths.iter().any(|x| x.starts_with(p));
        let generator = if has("_config.yml") || has("_config.yaml") || under("_posts/") {
            Generator::Jekyll
        } else if under("src/content/") && !under("content/") {
            Generator::Astro
        } else if under("content/")
            && (under("config/_default/")
                || configs
                    .keys()
                    .any(|k| k.starts_with("hugo.") || k.starts_with("config.")))
        {
            Generator::Hugo
        } else {
            Generator::Plain
        };
        let content = match generator {
            Generator::Hugo => "content/",
            Generator::Astro => "src/",
            Generator::Jekyll => "",
            Generator::Plain => ["src/content/", "content/", "src/pages/", "src/", "docs/"]
                .into_iter()
                .find(|dir| {
                    paths
                        .iter()
                        .filter(|p| is_markdown(p) && p.contains('/'))
                        .all(|p| p.starts_with(dir))
                })
                .unwrap_or(""),
        };
        let mut config = Map::new();
        for (name, text) in configs {
            if let Some(Value::Object(map)) = front::config(name, text) {
                // `config/_default/menus.toml` holds the key `menus`.
                let split = name
                    .strip_prefix("config/_default/")
                    .and_then(|n| n.split('.').next())
                    .filter(|n| !matches!(*n, "hugo" | "config"));
                match split {
                    Some(key) => {
                        config.insert(key.to_lowercase(), Value::Object(map));
                    }
                    None => config.extend(map.into_iter().map(|(k, v)| (k.to_lowercase(), v))),
                }
            }
        }
        Self {
            generator,
            config,
            content,
        }
    }

    pub fn text(&self, keys: &[&str]) -> Option<String> {
        keys.iter()
            .find_map(|k| self.config.get(*k)?.as_str().and_then(some))
    }

    /// Folders whose files were served from the root of the site.
    pub fn roots(&self) -> Vec<String> {
        let list: &[&str] = match self.generator {
            Generator::Hugo => &["static", "assets", "content"],
            Generator::Jekyll => &[""],
            Generator::Astro => &["public", "src"],
            Generator::Plain => &["public", "static", "src", "assets", ""],
        };
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// Place a file, or `None` when it is not content.
    pub fn place(&self, path: &str) -> Option<File> {
        let rest = path.strip_prefix(self.content)?;
        let (dirs, name) = rest.rsplit_once('/').unwrap_or(("", rest));
        let mut dirs: Vec<String> = dirs
            .split('/')
            .filter(|d| !d.is_empty())
            .map(str::to_owned)
            .collect();
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let ignored = [
            "readme",
            "license",
            "changelog",
            "contributing",
            "code_of_conduct",
            "security",
        ];
        if dirs.is_empty() && ignored.contains(&stem.to_lowercase().as_str()) {
            return None;
        }
        let mut file = File {
            path: path.to_owned(),
            ..File::default()
        };
        match self.generator {
            Generator::Jekyll => {
                let special = dirs.iter().position(|d| d.starts_with('_'));
                if let Some(at) = special {
                    let known = dirs[at].trim_start_matches('_').to_owned();
                    if matches!(
                        known.as_str(),
                        "includes" | "layouts" | "site" | "sass" | "data"
                    ) {
                        return None;
                    }
                    file.draft_folder = known == "drafts";
                    dirs[at] = if file.draft_folder {
                        "posts".into()
                    } else {
                        known
                    };
                    // `news/_posts/x.md` puts the category in front.
                    if at > 0 {
                        dirs.swap(0, at);
                    }
                }
            }
            Generator::Astro => {
                let first = (!dirs.is_empty()).then(|| dirs.remove(0));
                match first.as_deref() {
                    Some("content") if !dirs.is_empty() => {}
                    Some("pages") => file.is_page = true,
                    _ => return None,
                }
            }
            Generator::Hugo | Generator::Plain => {}
        }
        let (day, stem) = split_day(stem);
        file.day = day;
        file.is_section = stem == "_index";
        file.is_index = stem.eq_ignore_ascii_case("index");
        file.stem = stem.to_owned();
        file.dirs = dirs;
        Some(file)
    }

    /// Whether the files of a folder are entries of one kind, not pages.
    pub fn is_collection(&self, folder: &str, files: &[&File]) -> bool {
        match self.generator {
            Generator::Astro => files.iter().any(|f| !f.is_page),
            Generator::Jekyll if self.jekyll_collection(folder).is_some() => true,
            _ => {
                let dated = files.iter().filter(|f| f.date().is_some()).count();
                let known = ARTICLES.contains(&folder.to_lowercase().as_str());
                known || (files.len() > 1 && dated * 2 >= files.len())
            }
        }
    }

    /// Whether a folder holds the articles of the site.
    pub fn is_articles(folder: &str) -> bool {
        ARTICLES.contains(&folder.to_lowercase().as_str())
    }

    fn jekyll_collection(&self, name: &str) -> Option<&Value> {
        self.config.get("collections")?.get(name)
    }

    /// Where the file was at the old site, as far as the folder tells.
    pub fn address(&self, file: &File) -> Option<String> {
        let fixed = match self.generator {
            Generator::Hugo => file.text(&["url"]),
            _ => file.text(&["permalink", "url"]),
        };
        if let Some(fixed) = fixed.filter(|f| !f.contains(['{', ':']) && !f.contains("..")) {
            return Some(format!("/{}", fixed.trim_start_matches('/')));
        }
        let slug = file
            .text(&["slug"])
            .unwrap_or_else(|| file.name().to_owned());
        let mut dirs: Vec<String> = file.dirs.clone();
        if file.is_index || file.is_section {
            dirs.pop();
        }
        match self.generator {
            Generator::Hugo => {
                let section = file.dirs.first().map_or("", String::as_str);
                let pattern = self
                    .config
                    .get("permalinks")
                    .and_then(|p| {
                        p.get("page")
                            .and_then(|p| p.get(section))
                            .or_else(|| p.get(section))
                    })
                    .and_then(Value::as_str)
                    .filter(|_| !file.is_section);
                if let Some(pattern) = pattern {
                    return self.filled(pattern, file, &slug, &dirs);
                }
                Some(joined(dirs.iter().chain([&slug]).map(|p| hugo_name(p))))
            }
            Generator::Jekyll => {
                let is_post = file.dirs.first().is_some_and(|d| d == "posts") && file.day.is_some();
                let own = file.dirs.first().and_then(|d| self.jekyll_collection(d));
                let style = own
                    .and_then(|c| c.get("permalink"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| self.text(&["permalink"]))
                    .unwrap_or_else(|| "date".into());
                if is_post {
                    let pattern = match style.as_str() {
                        "date" => "/:categories/:year/:month/:day/:title.html",
                        "pretty" => "/:categories/:year/:month/:day/:title/",
                        "none" => "/:categories/:title.html",
                        "ordinal" => "/:categories/:year/:y_day/:title.html",
                        other => other,
                    };
                    return self.filled(pattern, file, &slug, &dirs);
                }
                if let Some(own) = own {
                    // Without `output` Jekyll never made pages of them.
                    own.get("output").filter(|o| **o == Value::Bool(true))?;
                    if style.contains(':') {
                        return self.filled(&style, file, &slug, &dirs);
                    }
                }
                let mut path = joined(dirs.iter().chain([&slug]).cloned());
                if !(style == "pretty" || style.ends_with('/') || file.is_index) {
                    path.pop();
                    path.push_str(".html");
                }
                Some(path)
            }
            Generator::Astro => Some(joined(dirs.iter().chain([&slug]).map(
                |p| match file.is_page {
                    true => p.clone(),
                    false => slugify(p),
                },
            ))),
            Generator::Plain => Some(joined(dirs.iter().chain([&slug]).cloned())),
        }
    }

    /// `/:year/:month/:slug/` with values.
    fn filled(&self, pattern: &str, file: &File, slug: &str, dirs: &[String]) -> Option<String> {
        let day = file.date().map(dates::iso_day);
        let part = |range: std::ops::Range<usize>| day.as_deref().and_then(|d| d.get(range));
        let mut out = String::new();
        let mut rest = pattern;
        while let Some(at) = rest.find(':') {
            out.push_str(&rest[..at]);
            let name = &rest[at + 1..];
            let len = name
                .bytes()
                .take_while(|b| b.is_ascii_lowercase() || *b == b'_')
                .count();
            let title = || match self.generator {
                Generator::Hugo => file.text(&["title"]).map(|t| hugo_name(&t)),
                _ => Some(slug.to_owned()),
            };
            let value = match &name[..len] {
                "year" => part(0..4)?.to_owned(),
                "month" => part(5..7)?.to_owned(),
                "day" => part(8..10)?.to_owned(),
                "i_month" => part(5..7)?.trim_start_matches('0').to_owned(),
                "i_day" => part(8..10)?.trim_start_matches('0').to_owned(),
                "short_year" => part(2..4)?.to_owned(),
                "slug" | "slugorfilename" | "slugorcontentbasename" => {
                    hugo_or(self.generator, slug)
                }
                "title" => title()?,
                "name" | "filename" | "contentbasename" => file.name().to_owned(),
                "section" => dirs.first().cloned().unwrap_or_default(),
                "sections" => dirs.join("/"),
                "collection" => file.dirs.first().cloned().unwrap_or_default(),
                "path" => dirs
                    .iter()
                    .skip(1)
                    .map(String::as_str)
                    .chain([slug])
                    .collect::<Vec<_>>()
                    .join("/"),
                "output_ext" => ".html".into(),
                "categories" => {
                    let mut list: Vec<String> = dirs.iter().skip(1).cloned().collect();
                    match file.get(&["categories", "category"]) {
                        Some(Value::Array(own)) => {
                            list.extend(own.iter().filter_map(|v| Some(v.as_str()?.to_lowercase())))
                        }
                        Some(Value::String(own)) => {
                            list.extend(own.split_whitespace().map(str::to_lowercase))
                        }
                        _ => {}
                    }
                    list.join("/")
                }
                _ => return None,
            };
            out.push_str(&value);
            rest = &name[len..];
        }
        out.push_str(rest);
        let mut path = format!("/{out}");
        while path.contains("//") {
            path = path.replace("//", "/");
        }
        if !path.ends_with('/') && !path.ends_with(".html") {
            path.push('/');
        }
        Some(path)
    }
}

fn hugo_or(generator: Generator, name: &str) -> String {
    match generator {
        Generator::Hugo => hugo_name(name),
        _ => name.to_owned(),
    }
}

/// How Hugo spells a name in an address.
fn hugo_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_alphanumeric() || matches!(c, '.' | '_' | '+' | '~') {
            out.push(c);
        } else if (c.is_whitespace() || c == '-') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

fn joined(parts: impl Iterator<Item = String>) -> String {
    let mut out = String::from("/");
    for part in parts.filter(|p| !p.is_empty()) {
        out.push_str(&part);
        out.push('/');
    }
    out
}

/// `2024-01-02-title` → the day and `title`.
fn split_day(stem: &str) -> (Option<i64>, &str) {
    let day = stem.get(..10).and_then(|d| {
        let mut parts = d.split('-');
        let (y, m, day) = (parts.next()?, parts.next()?, parts.next()?);
        if y.len() != 4 || m.len() != 2 || day.len() != 2 {
            return None;
        }
        dates::whole_day(y.parse().ok()?, m.parse().ok()?, day.parse().ok()?)
    });
    let rest = stem.get(10..).and_then(|r| r.strip_prefix(['-', '_']));
    match (day, rest) {
        (Some(day), Some(rest)) if !rest.is_empty() => (Some(day), rest),
        _ => (None, stem),
    }
}

pub fn is_markdown(path: &str) -> bool {
    let ext = path.rsplit('/').next().and_then(|n| n.rsplit_once('.'));
    ext.is_some_and(|(_, e)| {
        ["md", "markdown", "mdx", "mdown", "mkd"]
            .iter()
            .any(|m| e.eq_ignore_ascii_case(m))
    })
}

/// Settings files worth reading.
pub fn is_config(path: &str) -> bool {
    let ext = |s: &str| matches!(s, "toml" | "yaml" | "yml" | "json");
    match path.split_once('.') {
        Some(("_config" | "hugo" | "config", e)) => ext(e),
        Some((name, e)) => {
            name.starts_with("config/_default/") && name.matches('/').count() == 2 && ext(e)
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(paths: &[&str], config: &[(&str, &str)]) -> Site {
        let configs = config
            .iter()
            .map(|(n, t)| ((*n).to_owned(), (*t).to_owned()))
            .collect();
        let all: Vec<&str> = paths
            .iter()
            .copied()
            .chain(config.iter().map(|c| c.0))
            .collect();
        Site::detect(&all, &configs)
    }

    fn at(site: &Site, path: &str, front: &str) -> Option<String> {
        let mut file = site.place(path)?;
        file.front = front::split(&format!("---\n{front}\n---\n")).values;
        site.address(&file)
    }

    #[test]
    fn hugo_addresses() {
        let s = site(
            &["content/posts/a.md"],
            &[(
                "hugo.toml",
                "baseURL = 'https://x.example/'\n[permalinks]\nposts = '/:year/:month/:slug/'\n",
            )],
        );
        assert_eq!(s.generator, Generator::Hugo);
        for (path, front, want) in [
            ("content/_index.md", "", "/"),
            ("content/about.md", "", "/about/"),
            ("content/docs/Get Started.md", "", "/docs/get-started/"),
            ("content/docs/setup/index.md", "", "/docs/setup/"),
            ("content/docs/_index.md", "", "/docs/"),
            ("content/posts/a.md", "date: 2024-03-05", "/2024/03/a/"),
            (
                "content/posts/a.md",
                "date: 2024-03-05\nslug: b",
                "/2024/03/b/",
            ),
            (
                "content/posts/a.md",
                "url: /fixed/here.html",
                "/fixed/here.html",
            ),
        ] {
            assert_eq!(at(&s, path, front).as_deref(), Some(want), "{path} {front}");
        }
    }

    #[test]
    fn jekyll_addresses() {
        let s = site(&["_posts/2024-01-02-a.md"], &[("_config.yml", "title: x\ncollections:\n  recipes:\n    output: true\n    permalink: /food/:path/\n  notes:\n    output: false\n")]);
        assert_eq!(s.generator, Generator::Jekyll);
        for (path, front, want) in [
            ("_posts/2024-01-02-a-b.md", "", Some("/2024/01/02/a-b.html")),
            (
                "_posts/2024-01-02-a-b.md",
                "categories: [One, two]",
                Some("/one/two/2024/01/02/a-b.html"),
            ),
            (
                "_posts/2024-01-02-a.md",
                "permalink: /here/",
                Some("/here/"),
            ),
            ("about.md", "", Some("/about.html")),
            ("team/index.md", "", Some("/team/")),
            ("_recipes/soup.md", "", Some("/food/soup/")),
            ("_notes/x.md", "", None),
            ("_includes/x.md", "", None),
            ("README.md", "", None),
        ] {
            assert_eq!(at(&s, path, front).as_deref(), want, "{path} {front}");
        }
        let s = site(
            &["_posts/2024-01-02-a.md"],
            &[("_config.yml", "permalink: pretty")],
        );
        assert_eq!(
            at(&s, "_posts/2024-01-02-a.md", "").as_deref(),
            Some("/2024/01/02/a/")
        );
        assert_eq!(at(&s, "about.md", "").as_deref(), Some("/about/"));
    }

    #[test]
    fn astro_and_plain_addresses() {
        let s = site(&["src/content/blog/a.md", "src/pages/about.md"], &[]);
        assert_eq!(s.generator, Generator::Astro);
        assert_eq!(
            at(&s, "src/content/blog/My Post.mdx", "").as_deref(),
            Some("/blog/my-post/")
        );
        assert_eq!(
            at(&s, "src/content/blog/x/index.md", "").as_deref(),
            Some("/blog/x/")
        );
        assert_eq!(at(&s, "src/pages/about.md", "").as_deref(), Some("/about/"));
        assert_eq!(at(&s, "src/components/x.md", ""), None);
        let s = site(&["posts/2018-01-01-a.md", "index.md"], &[]);
        assert_eq!(s.generator, Generator::Plain);
        assert_eq!(
            at(&s, "posts/2018-01-01-a.md", "").as_deref(),
            Some("/posts/a/")
        );
        assert_eq!(at(&s, "index.md", "").as_deref(), Some("/"));
        let s = site(&["content/posts/a.md", "public/x.png"], &[]);
        assert_eq!(
            at(&s, "content/posts/a.md", "").as_deref(),
            Some("/posts/a/")
        );
    }
}
