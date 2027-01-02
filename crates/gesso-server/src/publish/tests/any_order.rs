//! Changes in an order that nobody thought of, on a site with more posts than a
//! feed has: after each of them the folder, and what the next publish goes by, is
//! what a build from nothing gives. Now and then the server starts again, and
//! finds that no file has to change.

use super::items::{list, node, page_of, Blog};
use super::linked_files;
use super::*;
use crate::addons::program_tests;
use crate::http::AppState;
use crate::render::bound;
use gesso_core::content::{Collection, Field, FieldType, Item};
use gesso_db::{collections, translations};
use serde_json::Value;
use sqlx::{ConnectOptions, Connection};
use std::collections::BTreeMap;

const POSTS: usize = 56;

/// What changes follow from is the same on every system, and Linux tries all of it.
/// Windows, where each file takes several times as long, is there for the files.
const CHANGES: usize = if cfg!(windows) { 20 } else { 80 };

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % sides
    }
}

/// A blog, and a collection whose entries no page shows. They have pictures. One
/// page has a film and a document on it, and pictures in every way. Posts get old
/// addresses, go to the trash and come back.
pub(super) struct Lab {
    pub blog: Blog,
    pub hidden: Collection,
    /// Ids of the document, the film and its captions.
    pub files: [String; 3],
    /// Addresses of files for texts and pages, in some tests.
    papers: Vec<String>,
    pub tags: Collection,
    /// Pages that go offline and come back.
    pages: Vec<String>,
    /// The site has more than one language.
    speaks: bool,
    /// What changes are pages as often as posts.
    paged: bool,
    dice: Dice,
    made: usize,
}

/// Where pages come and go, some below others.
const PLACES: [&str; 9] = [
    "about",
    "about/team",
    "about/team/ann",
    "about/office",
    "about-us",
    "shop",
    "shop/hours",
    "pt-br/about",
    "pt-br/about/team",
];

/// `DICE=7 cargo test any_changes` tries another order.
fn seed() -> u64 {
    let given = std::env::var("DICE")
        .ok()
        .and_then(|seed| seed.parse().ok());
    given.unwrap_or(0x2026_1230)
}

pub(super) fn field(of: &str, key: &str, field_type: FieldType, options: Value) -> Field {
    Field {
        id: new_id(),
        collection_id: of.into(),
        name: key.into(),
        key: key.into(),
        field_type,
        options: serde_json::from_value(options).unwrap(),
        ..Field::default()
    }
}

/// Rich text with the address of a small copy of a picture that no post has, but
/// perhaps an entry that no page shows. An app can write that.
pub(super) fn small_copy(words: &str) -> Value {
    let html = format!(
        "<p>{words}</p><img src=\"/media/{}-480.jpg\">",
        "e".repeat(64)
    );
    json!({ "id": "small", "kind": "text", "props": { "rich": true, "text": html } })
}

/// `field` of an entry is the one around the list.
fn of(field: &str, mut config: Value) -> Value {
    config["filter"] = json!([{ "field": field, "op": "contains", "value": "$current" }]);
    config
}

const SPEAKS: &str = r#"UPDATE sites SET settings_json =
    '{"base_url":"https://acme.test","languages":["pt-BR","ar"]}' WHERE id = ?"#;

/// The folder of an item in its slug, empty in the main language.
fn folder(slug: &str) -> &str {
    slug.rfind('/').map_or("", |at| &slug[..=at])
}

impl Blog {
    /// Have `search.json` and the files of extensions that list all pages.
    pub(super) async fn list_all_pages(&self) {
        let site = &self.env.f.site_id;
        let on =
            "UPDATE sites SET settings_json = json_set(settings_json, '$.search', json('true'))
             WHERE id = ?";
        self.env.sql(on, site).await;
        let mut conn = self.env.pool.acquire().await.unwrap();
        for id in ["rss-feed", "llms-txt", "publish-stats"] {
            let none = Default::default();
            let on = gesso_db::extensions::install(&mut conn, site, id, &none).await;
            on.unwrap();
        }
    }

    /// Have a program of an add-on that puts `words` in front of every page.
    pub(super) async fn put_in_front(&self, words: &str) {
        let site = &self.env.f.site_id;
        let wasm = program_tests::in_front(words);
        let file = program_tests::addon(&["pages.change"], &wasm, |_| {});
        let mut conn = self.env.pool.acquire().await.unwrap();
        let new = gesso_db::addons::install_in(&mut conn, site, &file, None, None).await;
        new.unwrap();
        sqlx::query(
            "INSERT OR REPLACE INTO addon_programs (site_id, addon_id, is_on, allowed)
             VALUES (?, 'helper', 1, '[\"pages.change\"]')",
        )
        .bind(site)
        .execute(&mut *conn)
        .await
        .unwrap();
    }

    /// Items get a place by hand: behind `after`, or before all others.
    pub(super) async fn place(&self, of: &Collection, ids: &[String], after: Option<&String>) {
        let pool = &self.env.pool;
        let mut tx = gesso_db::begin_immediate(pool).await.unwrap();
        let after = after.map(String::as_str);
        let placed = gesso_db::items::order_in(&mut tx, &of.id, ids, after);
        placed.await.unwrap();
        tx.commit().await.unwrap();
    }

    /// `new` is `of` in the second language.
    pub(super) async fn same(&self, of: &Target, new: &Target) {
        let mut conn = self.env.pool.acquire().await.unwrap();
        let site = &self.env.f.site_id;
        let all = translations::languages_in(&mut conn, site).await.unwrap();
        let seen = Default::default();
        translations::link_in(&mut conn, site, (of, all.main()), (new, "pt-BR"), &seen)
            .await
            .unwrap();
    }

    /// Say an item in the second language, unless it is in that one or has been
    /// said in it.
    pub(super) async fn translate(&self, id: &str, live: bool) -> Option<String> {
        let item = gesso_db::items::get(&self.env.pool, id).await.unwrap()?;
        let mut conn = self.env.pool.acquire().await.unwrap();
        translations::leave_in(&mut conn, id, "pt-BR")
            .await
            .unwrap();
        let group = translations::group_in(&mut conn, id).await.unwrap();
        drop(conn);
        if item.slug.contains('/') || group.iter().any(|one| one.lang == "pt-BR") {
            return None;
        }
        let new = Item {
            id: new_id(),
            slug: format!("pt-br/{}", item.slug),
            collection_id: item.collection_id,
            data: item.data,
            ..Item::default()
        };
        // Somebody else can have the address.
        let new = gesso_db::items::create(&self.env.pool, new).await.ok()?.id;
        self.same(&Target::item(id), &Target::item(&new)).await;
        if live {
            let _ = published::publish_item(&self.env.pool, &new).await;
        }
        Some(new)
    }
}

impl Lab {
    pub(super) async fn new(posts: usize) -> Self {
        Self::with(posts, false, false).await
    }

    /// `search`: a page has a search box. `speaks`: some of the site is in a second
    /// language as well, and nothing in a third.
    pub(super) async fn with(posts: usize, search: bool, speaks: bool) -> Self {
        Self::ordered(posts, search, speaks, None).await
    }

    /// With every file that lists the pages.
    async fn listed(mut self) -> Self {
        self.blog.list_all_pages().await;
        self.check("with lists of all pages").await;
        self
    }

    /// With a program that changes every page.
    async fn changed(mut self) -> Self {
        self.blog.put_in_front("<p>Hi there</p>").await;
        self.check("with a program").await;
        self
    }

    /// With more documents than `_headers` names, a film, and the words of another one.
    async fn papered(mut self) -> Self {
        let env = &self.blog.env;
        for (n, ext) in [(4, "pdf"), (5, "pdf"), (6, "zip"), (7, "pdf"), (8, "mp4")] {
            let name = format!("Paper {n}.{ext}");
            let src = linked_files::add(&env.pool, &env.media_dir, n, ext, &name).await;
            self.papers.push(src);
        }
        self.papers.push(format!("/media/{}.vtt", self.files[2]));
        self
    }

    /// Text with links to one or two of them.
    fn paper(&mut self) -> String {
        let all = (0..=self.dice.roll(2)).map(|_| {
            let src = &self.papers[self.dice.roll(self.papers.len())];
            format!("<p><a href=\"{src}\">Paper</a></p>")
        });
        all.collect()
    }

    /// Each post has lists of others next to it: the newest, and some by their names.
    async fn beside(mut self) -> Self {
        let other = json!({ "field": "$slug", "op": "ne", "value": "$current" });
        let some = json!({ "field": "$title", "op": "contains", "value": "1" });
        let sort = json!([{ "field": "$title", "dir": "asc" }]);
        let newest = json!({ "limit": 3, "filter": [other] });
        let named = json!({ "limit": 2, "offset": 1, "filter": [some, other], "sort": sort });
        let lists = [
            list("newest", "articles", newest),
            list("named", "articles", named),
        ];
        self.blog.add_to_template(&self.blog.posts, &lists).await;
        self.check("with lists of others").await;
        self
    }

    /// `by`: what the long lists are in the order of, like the titles in a catalog.
    async fn ordered(posts: usize, search: bool, speaks: bool, by: Option<&str>) -> Self {
        let long = |dir: &str| match by {
            Some(by) => json!({ "per_page": 3, "sort": [{ "field": by, "dir": dir }] }),
            None => json!({ "per_page": 12 }),
        };
        let mut blog = Blog::new(0).await;
        let env = &blog.env;
        let site = env.f.site_id.clone();
        let plain = "UPDATE sites SET settings_json = '{\"base_url\":\"https://acme.test\"}'
             WHERE id = ?";
        env.sql(plain, &site).await;
        for one in ["c", "d", "e"] {
            media(&env.pool, &env.media_dir, &one.repeat(64), one).await;
        }
        let mut files = Vec::new();
        for (n, ext) in [(1, "pdf"), (2, "mp4"), (3, "vtt")] {
            let name = format!("file.{ext}");
            files.push(linked_files::add(&env.pool, &env.media_dir, n, ext, &name).await);
        }
        let related = json!({ "collection": "articles" });
        let related = field(&blog.posts.id, "related", FieldType::MultiRef, related);
        collections::create_field(&env.pool, related).await.unwrap();
        for of in [&blog.people, &blog.tags] {
            let role = field(&of.id, "role", FieldType::Text, json!({}));
            collections::create_field(&env.pool, role).await.unwrap();
        }
        let id = new_id();
        let hidden = Collection {
            id: id.clone(),
            site_id: site.clone(),
            name: "Hidden".into(),
            slug: "hidden".into(),
            title_field: Some("title".into()),
            ..Collection::default()
        };
        let fields = [
            field(&id, "title", FieldType::Text, json!({})),
            field(&id, "cover", FieldType::Image, json!({})),
        ];
        let mut tx = gesso_db::begin_immediate(&env.pool).await.unwrap();
        collections::create_with_fields_in(&mut tx, &hidden, &fields)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        for n in 0..posts {
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            blog.post(n).await;
        }

        let on = |kind: &str, field: &str| {
            let binding = json!({ "collection": "articles", "field": field });
            node(&field.replace(['$', '.'], "-"), kind, binding)
        };
        // The entries of one field of a post.
        let several = |field: &str, child: Value| {
            let binding = json!({ "collection": "articles", "field": field });
            let mut list = node(&format!("each-{field}"), "collection-list", binding);
            list["children"] = json!([child]);
            list
        };
        let post = page_of(&[
            on("heading", "$title"),
            on("text", "author.$title"),
            on("image", "cover"),
            on("rich-text", "body"),
            list("near", "articles", json!({ "near": true, "limit": 2 })),
            list("back", "articles", of("related", json!({ "limit": 3 }))),
            several("related", on("link", "related.$title")),
            several(
                "tags",
                node(
                    "tag",
                    "text",
                    json!({ "collection": "topics", "field": "$title" }),
                ),
            ),
        ]);
        blog.template(&blog.posts, post).await;
        let all = collections::list(&blog.env.pool, &site).await.unwrap();
        let tags = all.into_iter().find(|own| own.slug == "topics").unwrap();
        for (own, field) in [(&blog.people, "author"), (&tags, "tags")] {
            let title = json!({ "collection": own.slug, "field": "$title" });
            let mut mine = of(field, long("desc"));
            if by.is_some() && field == "tags" {
                let some = json!({ "field": "$title", "op": "contains", "value": "1" });
                mine["filter"].as_array_mut().unwrap().push(some);
            }
            let mine = list("mine", "articles", mine);
            let tree = page_of(&[node("h", "heading", title), mine]);
            blog.template(own, tree).await;
        }
        let paged = list("all", "articles", long("asc"));
        blog.design(&blog.index, page_of(&[paged])).await;
        let sort = json!([{ "field": "$title", "dir": "asc" }]);
        // The entries of the other collection are read for it, and shown nowhere.
        let none = json!([{ "field": "$title", "op": "eq", "value": "nobody" }]);
        let b = "b".repeat(64);
        // The only one that says more of an author or a tag than the name.
        let mut roles = list("roles", "articles", json!({ "limit": 3 }));
        roles["children"] = json!([
            on("text", "author.role"),
            several(
                "tags",
                node(
                    "its",
                    "text",
                    json!({ "collection": "topics", "field": "role" })
                )
            ),
        ]);
        let mut archive = page_of(&[
            roles,
            list("old", "articles", json!({ "limit": 4, "sort": sort })),
            list("none", "hidden", json!({ "limit": 2, "filter": none })),
            json!({ "id": "doc", "kind": "link", "text": "Menu", "props": { "href": files[0] } }),
            json!({ "id": "film", "kind": "video", "props": { "src": files[1] } }),
            json!({ "id": "b", "kind": "image", "props": { "src": format!("/media/{b}.jpg") } }),
            small_copy("A small copy"),
        ]);
        if search {
            let find = json!({ "id": "find", "kind": "search" });
            archive["children"].as_array_mut().unwrap().push(find);
        }
        let tree = archive.clone();
        let archive = fixture::page(&blog.env.pool, &site, "archive", "Archive", archive).await;
        published::publish_page(&blog.env.pool, &archive)
            .await
            .unwrap();
        let mut pages = Vec::new();
        if speaks {
            pages.push(archive.clone());
            blog.env.sql(SPEAKS, &site).await;
            let paged = list("all", "articles", long("asc"));
            for (of, slug, tree) in [
                (&archive, "pt-br/archive", tree),
                (&blog.index, "pt-br/blog", page_of(&[paged])),
            ] {
                let own = fixture::page(&blog.env.pool, &site, slug, "Outra", tree).await;
                blog.same(&Target::page(of), &Target::page(&own)).await;
                published::publish_page(&blog.env.pool, &own).await.unwrap();
                pages.push(own);
            }
            for n in (0..posts).step_by(3) {
                let post = blog.id(&blog.posts, &format!("post-{n}")).await;
                blog.translate(&post, true).await.unwrap();
            }
            for (of, slug) in [(&blog.people, "ann"), (&tags, "about-bob")] {
                let one = blog.id(of, slug).await;
                blog.translate(&one, true).await.unwrap();
            }
        }
        blog.env.check("first").await;
        blog.env.trusted = true;
        let id = |src: String| src["/media/".len()..][..64].to_owned();
        let files: Vec<String> = files.into_iter().map(id).collect();
        Self {
            blog,
            hidden,
            files: files.try_into().unwrap(),
            papers: Vec::new(),
            tags,
            pages,
            speaks,
            paged: false,
            dice: Dice(seed()),
            made: posts,
        }
    }

    pub(super) async fn set(&self, id: &str, key: &str, value: Value) {
        let set = |item: &mut Item| drop(item.data.insert(key.into(), value));
        self.blog.edit(id, set, true).await;
    }

    pub(super) async fn describe(&self, file: &str, alt: &str) {
        let alt = sqlx::query("UPDATE media SET alt = ? WHERE id = ?").bind(alt);
        alt.bind(file).execute(&self.blog.env.pool).await.unwrap();
    }

    pub(super) async fn call(&self, file: &str, name: &str) {
        let name = sqlx::query("UPDATE media SET original_name = ? WHERE id = ?").bind(name);
        name.bind(file).execute(&self.blog.env.pool).await.unwrap();
    }

    /// Give the film captions, or take them away.
    pub(super) async fn captions(&self, label: Option<&str>) {
        let [_, film, words] = &self.files;
        let captions = label.map(|label| gesso_db::media::Caption {
            media_id: words.clone(),
            language: "en".into(),
            label: label.into(),
            is_default: false,
        });
        let captions: Vec<_> = captions.into_iter().collect();
        let mut conn = self.blog.env.pool.acquire().await.unwrap();
        let set = gesso_db::media::set_captions_in(&mut conn, film, &captions);
        set.await.unwrap();
    }

    /// Delete a picture, or bring it back when it is not there.
    pub(super) async fn delete_or_add(&self, picture: &str) -> &'static str {
        let env = &self.blog.env;
        let mut conn = env.pool.acquire().await.unwrap();
        let deleted = gesso_db::media::delete_in(&mut conn, picture).await;
        drop(conn);
        if !deleted.unwrap() {
            media(&env.pool, &env.media_dir, picture, "Back").await;
            return "is back";
        }
        for name in [format!("{picture}.jpg"), format!("{picture}-480.jpg")] {
            fs::remove_file(env.media_dir.join(&picture[..2]).join(name)).unwrap();
        }
        "is deleted"
    }

    async fn ids(&self, of: &Collection) -> Vec<String> {
        let all = "SELECT id FROM items WHERE collection_id = ? AND deleted_at IS NULL
             ORDER BY id";
        let all = sqlx::query_scalar(all).bind(&of.id);
        all.fetch_all(&self.blog.env.pool).await.unwrap()
    }

    async fn any(&mut self, of: &Collection) -> String {
        let all = self.ids(of).await;
        all[self.dice.roll(all.len())].clone()
    }

    /// `source` leads to this item from now on.
    pub(super) async fn lead(&self, source: &str, to: &str) {
        let env = &self.blog.env;
        let to = Target::item(to);
        let done = gesso_db::redirects::add(&env.pool, &env.f.site_id, source, &to);
        done.await.unwrap();
    }

    async fn slug(&self, id: &str) -> String {
        let slug = sqlx::query_scalar("SELECT slug FROM items WHERE id = ?").bind(id);
        slug.fetch_one(&self.blog.env.pool).await.unwrap()
    }

    /// Where the list of all posts is.
    async fn index(&self) -> String {
        let slug = sqlx::query_scalar("SELECT published_slug FROM pages WHERE id = ?");
        let slug = slug.bind(&self.blog.index);
        slug.fetch_one(&self.blog.env.pool).await.unwrap()
    }

    pub(super) async fn sources(&self) -> Vec<String> {
        let all = sqlx::query_scalar("SELECT source FROM redirects ORDER BY source");
        all.fetch_all(&self.blog.env.pool).await.unwrap()
    }

    /// Another one points at it.
    async fn is_named(&self, id: &str) -> bool {
        let named = "SELECT EXISTS (SELECT 1 FROM items WHERE instr(data_json, ?) > 0)";
        let named = sqlx::query_scalar(named).bind(id);
        named.fetch_one(&self.blog.env.pool).await.unwrap()
    }

    /// Put an item in the trash, take it out, or remove it for good.
    pub(super) async fn trash(&self, id: &str) {
        let mut conn = self.blog.env.pool.acquire().await.unwrap();
        gesso_db::items::trash_in(&mut conn, id).await.unwrap();
    }

    pub(super) async fn restore(&self, id: &str) {
        let mut conn = self.blog.env.pool.acquire().await.unwrap();
        gesso_db::items::restore_in(&mut conn, id).await.unwrap();
    }

    pub(super) async fn purge(&self, id: &str) {
        let mut conn = self.blog.env.pool.acquire().await.unwrap();
        gesso_db::items::purge_in(&mut conn, id).await.unwrap();
    }

    fn picture(&mut self) -> Value {
        match self.dice.roll(5) {
            0 => Value::Null,
            n => json!(["a", "b", "c", "d"][n - 1].repeat(64)),
        }
    }

    /// One change that only a site with several languages can have.
    async fn spoken(&mut self) -> String {
        let (posts, people, tags) = (
            self.blog.posts.clone(),
            self.blog.people.clone(),
            self.tags.clone(),
        );
        let pool = self.blog.env.pool.clone();
        let post = self.any(&posts).await;
        let n = self.made;
        self.made += 1;
        match self.dice.roll(9) {
            0..3 => {
                let live = self.dice.roll(3) > 0;
                let new = self.blog.translate(&post, live).await;
                format!("{post} is translated, online {live}: {new:?}")
            }
            3 => {
                let which = [people, tags][self.dice.roll(2)].clone();
                let id = self.any(&which).await;
                let new = self.blog.translate(&id, true).await;
                format!("{id} in {} is translated: {new:?}", which.slug)
            }
            4 => {
                let id = self.blog.post(n).await;
                let slug = |item: &mut Item| item.slug = format!("pt-br/post-{n}");
                self.blog.edit(&id, slug, true).await;
                "a post without an original".into()
            }
            // A link to an original, on a page of the second language.
            5 | 6 => {
                let own = "SELECT id FROM items WHERE slug LIKE 'pt-br/post-%'
                     AND deleted_at IS NULL ORDER BY id";
                let own: Vec<String> = sqlx::query_scalar(own).fetch_all(&pool).await.unwrap();
                let from = "SELECT COALESCE(i.published_slug, i.slug) FROM items i
                     JOIN translations t ON t.target_id = i.id
                     WHERE t.original_id IS NULL AND i.collection_id = ? ORDER BY i.id";
                let from = sqlx::query_scalar(from).bind(&posts.id);
                let from: Vec<String> = from.fetch_all(&pool).await.unwrap();
                if own.is_empty() || from.is_empty() {
                    return "nothing".into();
                }
                let one = own[self.dice.roll(own.len())].clone();
                let to = &from[self.dice.roll(from.len())];
                let text = format!("<p><a href=\"/blog/{to}#more\">There</a> {n}</p>");
                self.set(&one, "body", json!(text)).await;
                format!("{one} links to {to}")
            }
            _ => {
                let page = &self.pages[self.dice.roll(self.pages.len())];
                let mut conn = pool.acquire().await.unwrap();
                let off = published::unpublish_in(&mut conn, &Target::page(page)).await;
                drop(conn);
                if off.is_err() || self.dice.roll(3) == 0 {
                    published::publish_page(&pool, page).await.unwrap();
                    return format!("the page {page} is online");
                }
                format!("the page {page} goes offline")
            }
        }
    }

    /// A collection that nothing shows yet.
    pub(super) async fn add_notes(&self) {
        let id = new_id();
        let notes = Collection {
            id: id.clone(),
            site_id: self.blog.env.f.site_id.clone(),
            name: "Notes".into(),
            slug: "notes".into(),
            title_field: Some("title".into()),
            ..Collection::default()
        };
        let fields = [field(&id, "title", FieldType::Text, json!({}))];
        let mut tx = gesso_db::begin_immediate(&self.blog.env.pool)
            .await
            .unwrap();
        let made = collections::create_with_fields_in(&mut tx, &notes, &fields);
        made.await.unwrap();
        tx.commit().await.unwrap();
    }

    /// What a page can have on it: words, a picture, links to others, lists, a file.
    fn words(&mut self, n: usize) -> Value {
        let text = json!({ "id": "t", "kind": "text", "props": { "text": format!("Words {n}") } });
        let mut all = vec![text];
        let (place, picture) = (self.dice.roll(PLACES.len()), self.dice.roll(7));
        if let Some(file) = ["a", "b", "c", "d", "e"].get(picture) {
            let src = format!("/media/{}.jpg", file.repeat(64));
            all.push(json!({ "id": "p", "kind": "image", "props": { "src": src } }));
        }
        let href = format!("/{}/", PLACES[place]);
        all.push(json!({ "id": "l", "kind": "link", "text": "There", "props": { "href": href } }));
        match self.dice.roll(12) {
            0..3 => all.push(list("few", "articles", json!({ "limit": 2 }))),
            3 | 7 => all.push(list("long", "articles", json!({ "per_page": 9 }))),
            // No other page has one of these, but for those from here.
            4 | 5 => all.push(list("who", "notes", json!({ "limit": 2 }))),
            6 => all.push(json!({ "id": "find", "kind": "search" })),
            8 => all.push(
                json!({ "id": "doc", "kind": "link", "text": "File", "props": { "href": format!("/media/{}.pdf", self.files[0]) } }),
            ),
            9 | 10 if !self.papers.is_empty() => {
                let src = &self.papers[self.dice.roll(self.papers.len())];
                all.push(
                    json!({ "id": "doc", "kind": "link", "text": "File", "props": { "href": src } }),
                );
            }
            _ => {}
        }
        page_of(&all)
    }

    /// One change of a page.
    async fn page(&mut self) -> String {
        let pool = self.blog.env.pool.clone();
        let site = self.blog.env.f.site_id.clone();
        let n = self.made;
        self.made += 1;
        let place = PLACES[self.dice.roll(if self.speaks { 9 } else { 7 })];
        let taken = "SELECT EXISTS (SELECT 1 FROM pages
             WHERE ?1 IN (slug, published_slug))";
        let taken: bool = (sqlx::query_scalar(taken).bind(place))
            .fetch_one(&pool)
            .await
            .unwrap();
        let own = "SELECT id FROM pages WHERE page_kind = 'page' AND deleted_at IS NULL
               AND (slug LIKE '%about%' OR slug LIKE '%shop%') ORDER BY id";
        let own: Vec<String> = sqlx::query_scalar(own).fetch_all(&pool).await.unwrap();
        let what = self.dice.roll(14);
        if own.is_empty() || (what < 4 && !taken) {
            let tree = self.words(n);
            let id = fixture::page(&pool, &site, place, &format!("Page {n}"), tree).await;
            if place.starts_with("pt-br") && !own.is_empty() {
                let of = &own[self.dice.roll(own.len())];
                let is_free = "SELECT slug NOT LIKE 'pt-br%' AND id NOT IN
                         (SELECT target_id FROM translations) FROM pages WHERE id = ?";
                let is_free = sqlx::query_scalar(is_free).bind(of);
                if is_free.fetch_one(&pool).await.unwrap() {
                    let (of, new) = (Target::page(of), Target::page(&id));
                    self.blog.same(&of, &new).await;
                }
            }
            published::publish_page(&pool, &id).await.unwrap();
            return format!("a new page at {place}");
        }
        let one = own[self.dice.roll(own.len())].clone();
        let set = |sql: &'static str, value: String| {
            let set = sqlx::query(sql).bind(value).bind(one.clone());
            set.execute(&pool)
        };
        let what = match what {
            4 | 5 => {
                let title = "UPDATE pages SET title = ? WHERE id = ?";
                set(title, format!("Title {n}")).await.unwrap();
                format!("{one} has another title")
            }
            6 | 7 if !taken => {
                let slug = "UPDATE pages SET slug = ? WHERE id = ?";
                set(slug, place.to_owned()).await.unwrap();
                format!("{one} moves to {place}")
            }
            8 => {
                let sources = match self.dice.roll(2) {
                    0 => json!({}),
                    _ => json!({ "gesso_redirects": [format!("past/{}", self.dice.roll(3))] }),
                };
                let seo = "UPDATE pages SET seo_json = ? WHERE id = ?";
                set(seo, sources.to_string()).await.unwrap();
                format!("{one} has old addresses: {sources}")
            }
            9 | 10 => {
                let mut conn = pool.acquire().await.unwrap();
                let _ = published::unpublish_in(&mut conn, &Target::page(&one)).await;
                return format!("{one} goes offline");
            }
            11 => {
                let gone = gesso_db::pages::trash(&pool, &one).await.is_ok();
                if gone {
                    gesso_db::pages::purge(&pool, &one).await.unwrap();
                }
                return format!("{one} is deleted: {gone}");
            }
            12 => {
                let post = self.any(&self.blog.posts.clone()).await;
                let text = format!("<p><a href=\"/{place}/\">There</a> {n}</p>");
                self.set(&post, "body", json!(text)).await;
                return format!("{post} links to {place}");
            }
            _ => {
                let tree = self.words(n).to_string();
                let words = "UPDATE pages SET tree_json = ? WHERE id = ?";
                set(words, tree).await.unwrap();
                format!("{one} has something else on it")
            }
        };
        let done = published::publish_page(&pool, &one).await;
        format!("{what}, online {}", done.is_ok())
    }

    /// One change, and what it was.
    async fn step(&mut self) -> String {
        if self.paged && self.dice.roll(2) == 0 {
            return self.page().await;
        }
        if self.speaks && self.dice.roll(3) == 0 {
            return self.spoken().await;
        }
        let (posts, people) = (self.blog.posts.clone(), self.blog.people.clone());
        let (tags, hidden) = (self.tags.clone(), self.hidden.clone());
        let pool = self.blog.env.pool.clone();
        let post = self.any(&posts).await;
        let n = self.made;
        self.made += 1;
        // Nobody can save a post whose picture is not there.
        let shown = "d".repeat(64);
        let is_there = gesso_db::media::get(&pool, &shown).await.unwrap();
        if is_there.is_none() {
            return format!("d {}", self.delete_or_add(&shown).await);
        }
        let day = 1_700_000_000_000 + 86_400_000 * self.dice.roll(POSTS + 9) as i64;
        let dated = "UPDATE items SET first_published_at = ? WHERE id = ?";
        match self.dice.roll(46) {
            0 | 1 => {
                let id = self.blog.post(n).await;
                let dated = sqlx::query(dated).bind(day).bind(&id);
                dated.execute(&pool).await.unwrap();
                "a new post".into()
            }
            2 | 3 => {
                let dated = sqlx::query(dated).bind(day).bind(&post);
                dated.execute(&pool).await.unwrap();
                format!("another date of {post}")
            }
            4 => {
                let title = format!("{}{n}", ["A", "Z"][self.dice.roll(2)]);
                self.set(&post, "title", json!(title)).await;
                format!("another title of {post}")
            }
            5 | 6 => {
                let to = self.dice.roll(POSTS);
                let picture = ["a", "b", "c", "d"][self.dice.roll(4)].repeat(64);
                let old = self.sources().await;
                let text = match self.dice.roll(4) {
                    1 | 2 if !self.papers.is_empty() => self.paper(),
                    0 => format!("<p>Text {n}</p>"),
                    3 if !old.is_empty() => {
                        let one = &old[self.dice.roll(old.len())];
                        format!("<p><a href=\"/{one}\">Before</a> {n}</p>")
                    }
                    1 => format!("<p><a href=\"/blog/post-{to}\">There</a> {n}</p>"),
                    _ => format!("<p>{n}</p><img src=\"/media/{picture}.jpg\" alt=\"x\">"),
                };
                self.set(&post, "body", json!(text)).await;
                format!("another text of {post}: {text}")
            }
            7 | 8 => {
                let hide = self.dice.roll(3) > 0;
                let seo = |item: &mut Item| drop(item.seo.insert("noindex".into(), json!(hide)));
                self.blog.edit(&post, seo, true).await;
                format!("{post} asks not to be found: {hide}")
            }
            9 => {
                let picture = self.picture();
                self.set(&post, "cover", picture).await;
                format!("another picture of {post}")
            }
            10 => {
                let person = self.any(&people).await;
                self.set(&post, "author", json!(person)).await;
                format!("another author of {post}")
            }
            11 => {
                let other = self.any(&posts).await;
                self.set(&post, "related", json!([other])).await;
                format!("{post} names {other}")
            }
            12 => {
                let mut conn = pool.acquire().await.unwrap();
                // It may be offline already.
                let _ = published::unpublish_in(&mut conn, &Target::item(&post)).await;
                format!("{post} goes offline")
            }
            13 | 14 => {
                let _ = published::publish_item(&pool, &post).await;
                format!("{post} is online as it is")
            }
            15 | 24 => {
                let was = self.slug(&post).await;
                let slug = |item: &mut Item| item.slug = format!("{}post-{n}", folder(&was));
                self.blog.edit(&post, slug, true).await;
                format!("another address of {post}")
            }
            // One that somebody else had, or this one before.
            25 | 26 => {
                let old = self.sources().await;
                let taken = "SELECT slug FROM items UNION
                     SELECT published_slug FROM items WHERE published_at IS NOT NULL";
                let taken: Vec<String> = sqlx::query_scalar(taken).fetch_all(&pool).await.unwrap();
                let was = self.slug(&post).await;
                let home = format!("{}blog/", folder(&was));
                let free = old.iter().filter_map(|one| one.strip_prefix(&home));
                let free = free.filter(|one| !one.contains(['/', '?']));
                let free = free.map(|one| format!("{}{one}", folder(&was)));
                let free: Vec<String> = free.filter(|one| !taken.contains(one)).collect();
                let Some(to) = (!free.is_empty()).then(|| &free[self.dice.roll(free.len())]) else {
                    return "nothing".into();
                };
                let slug = |item: &mut Item| item.slug.clone_from(to);
                self.blog.edit(&post, slug, true).await;
                format!("{post} takes the old address {to}")
            }
            27 | 28 => {
                let to = self.dice.roll(POSTS);
                let source = match self.dice.roll(9) {
                    0 => format!("?p={n}"),
                    1 => format!("Old/Post-{n}"),
                    2 => format!("blog/post-{to}"),
                    3 => format!("blog/post-{to}/more"),
                    4 => format!("blog/post-{to}/index.html"),
                    5 => format!("2024/{n}.html"),
                    // Where the list of all posts goes on when it gets longer.
                    6 => format!("{}/page/{}", self.index().await, 2 + self.dice.roll(6)),
                    _ => format!("before/post-{n}"),
                };
                self.lead(&source, &post).await;
                format!("{source} leads to {post}")
            }
            29 => {
                let old = self.sources().await;
                let Some(one) = (!old.is_empty()).then(|| &old[self.dice.roll(old.len())]) else {
                    return "nothing".into();
                };
                let gone = sqlx::query("DELETE FROM redirects WHERE source = ?").bind(one);
                gone.execute(&pool).await.unwrap();
                format!("{one} is no old address any more")
            }
            30 | 31 => {
                self.trash(&post).await;
                format!("{post} goes to the trash")
            }
            32..35 => {
                let there = "SELECT id FROM items WHERE deleted_at IS NOT NULL ORDER BY id";
                let there: Vec<String> = sqlx::query_scalar(there).fetch_all(&pool).await.unwrap();
                let Some(one) = (!there.is_empty()).then(|| &there[self.dice.roll(there.len())])
                else {
                    return "nothing".into();
                };
                // Nobody can save a post that points at one that is gone for good.
                let named = self.is_named(one).await;
                if self.dice.roll(4) == 0 && !named {
                    self.purge(one).await;
                    return format!("{one} is gone for good");
                }
                self.restore(one).await;
                // Somebody else can have its address by now.
                let _ = published::publish_item(&pool, one).await;
                format!("{one} is back from the trash")
            }
            // All of it before the next publish.
            35 | 36 => {
                let other = self.any(&posts).await;
                let (first, second) = (self.slug(&post).await, self.slug(&other).await);
                // Something translated stays in its language.
                if folder(&first) != folder(&second) {
                    return "nothing".into();
                }
                let free = format!("{}between-{n}", folder(&first));
                let mut steps = vec![(&post, &free), (&post, &second)];
                if other != post {
                    steps.insert(1, (&other, &first));
                }
                for (id, to) in steps {
                    let slug = |item: &mut Item| item.slug = to.clone();
                    self.blog.edit(id, slug, true).await;
                }
                format!("{post} and {other} exchange their addresses")
            }
            37 => {
                let first = self.slug(&post).await;
                for to in [format!("{}away-{n}", folder(&first)), first] {
                    let slug = |item: &mut Item| item.slug = to;
                    self.blog.edit(&post, slug, true).await;
                }
                format!("{post} moves away and back")
            }
            16 | 44 | 45 => {
                let which = [people, tags][self.dice.roll(2)].clone();
                let id = self.any(&which).await;
                match self.dice.roll(4) {
                    3 => {
                        self.set(&id, "role", json!(format!("Role {n}"))).await;
                        format!("another role in {}", which.slug)
                    }
                    0 => {
                        self.set(&id, "title", json!(format!("Name {n}"))).await;
                        format!("another name in {}", which.slug)
                    }
                    1 => {
                        let name = sqlx::query("UPDATE items SET slug = ? WHERE id = ?");
                        let old = self.slug(&id).await;
                        let name = name.bind(format!("{}name-{n}", folder(&old))).bind(&id);
                        name.execute(&pool).await.unwrap();
                        published::publish_item(&pool, &id).await.unwrap();
                        // By the old one the other steps find it.
                        let draft = "UPDATE items SET slug = ? WHERE id = ?";
                        let draft = sqlx::query(draft).bind(old).bind(&id);
                        draft.execute(&pool).await.unwrap();
                        format!("another address in {}", which.slug)
                    }
                    // Those that name it have no more than before.
                    _ => {
                        published::publish_item(&pool, &id).await.unwrap();
                        format!("the same again in {}", which.slug)
                    }
                }
            }
            17 => {
                let small = "e".repeat(64);
                let is_there = gesso_db::media::get(&pool, &small).await.unwrap();
                let cover = match is_there.is_some() && self.dice.roll(2) == 0 {
                    true => json!(small),
                    false => self.picture(),
                };
                let entry = json!({ "title": format!("Entry {n}"), "cover": cover });
                self.blog.add(&hidden, &format!("entry-{n}"), entry).await;
                "an entry that no page shows".into()
            }
            18 | 19 => {
                let file = ["a", "b", "c", "d", "e"][self.dice.roll(5)].repeat(64);
                self.describe(&file, &format!("Alt {n}")).await;
                format!("another alt text of {}", &file[..1])
            }
            20 => {
                let [doc, film, words] = self.files.clone();
                let mut file = [doc, film, words, "a".repeat(64)][self.dice.roll(4)].clone();
                if !self.papers.is_empty() {
                    let src = &self.papers[self.dice.roll(self.papers.len())];
                    src["/media/".len()..][..64].clone_into(&mut file);
                }
                self.call(&file, &format!("Name {n}")).await;
                format!("another name of {}", &file[..2])
            }
            21 | 22 => {
                let file = ["d", "e", "e"][self.dice.roll(3)].repeat(64);
                format!("{} {}", &file[..1], self.delete_or_add(&file).await)
            }
            23 => {
                let label = (self.dice.roll(3) > 0).then(|| format!("Label {n}"));
                self.captions(label.as_deref()).await;
                format!("captions: {label:?}")
            }
            // Somebody picks many in the list of posts, and does one thing to them.
            39 | 40 => {
                let many = 2 + self.dice.roll(20);
                let what = self.dice.roll(4);
                let mut all = self.ids(&posts).await;
                for _ in 0..many.min(all.len() - 1) {
                    let one = all.swap_remove(self.dice.roll(all.len()));
                    match what {
                        0 => {
                            let mut conn = pool.acquire().await.unwrap();
                            let _ = published::unpublish_in(&mut conn, &Target::item(&one)).await;
                        }
                        1 => drop(published::publish_item(&pool, &one).await),
                        // Nobody could save those that point at it.
                        2 if all.len() > 20 && !self.is_named(&one).await => {
                            self.trash(&one).await;
                        }
                        _ => {
                            let day = 1_700_000_000_000 + 86_400_000 * self.dice.roll(70) as i64;
                            let dated = sqlx::query(dated).bind(day).bind(&one);
                            dated.execute(&pool).await.unwrap();
                        }
                    }
                }
                let what = ["go offline", "are online", "go away", "have other dates"][what];
                format!("{many} posts {what}")
            }
            // Somebody drags some to another place in the list.
            41..=43 => {
                let mut all = self.ids(&posts).await;
                let many = 1 + self.dice.roll(3);
                let moved: Vec<String> = (0..many.min(all.len() - 1))
                    .map(|_| all.swap_remove(self.dice.roll(all.len())))
                    .collect();
                let after = all.get(self.dice.roll(all.len() + 1));
                self.blog.place(&posts, &moved, after).await;
                format!("{moved:?} are behind {after:?}")
            }
            _ => match self.ids(&hidden).await.last() {
                Some(id) => {
                    self.set(id, "cover", Value::Null).await;
                    "an entry without its picture".into()
                }
                None => "nothing".into(),
            },
        }
    }

    /// The files are those of a build from nothing, and so is what the store
    /// says.
    pub(super) async fn check(&mut self, what: &str) -> PublishReport {
        let report = self.blog.env.check(what).await;
        let fresh = self.blog.env.tmp.path().join("fresh");
        let trusted = std::mem::take(&mut self.blog.env.trusted);
        self.blog.env.publish(&fresh, true).await;
        self.blog.env.trusted = trusted;
        let live = remembered(&self.blog.env.live()).await;
        let full = remembered(&fresh).await;
        for (key, value) in &full {
            assert_eq!(live.get(key), Some(value), "{what}: {key}");
        }
        for key in live.keys() {
            assert!(full.contains_key(key), "{what}: {key} is left over");
        }
        fs::remove_dir_all(&fresh).unwrap();
        fs::remove_file(out_dir::cache_file(&fresh).unwrap()).unwrap();
        report
    }
}

/// What the store of `root` says, without times and counters.
async fn remembered(root: &Path) -> BTreeMap<String, String> {
    let options = sqlx::sqlite::SqliteConnectOptions::new();
    let options = options.filename(out_dir::cache_file(root).unwrap());
    let mut conn = options.connect().await.unwrap();
    let mut out = BTreeMap::new();
    for sql in [
        // How many pages there are is right on the first one.
        "SELECT 'page ' || path, json_array(first, nr, owner, title, outside,
             json_remove(entry, '$.stamp', iif(nr > 1, '$.pages', '$.stamp'))) FROM pages",
        "SELECT 'map ' || place || ' ' || path, map FROM maps",
        "SELECT 'shows ' || path || ' ' || item, '' FROM shows",
        "SELECT 'asks ' || a.path || ' ' || a.question, q.got || f.folder || ' ' || f.collection || f.read
             FROM asks a LEFT JOIN questions q ON q.id = a.question
             LEFT JOIN families f ON f.id = q.family",
        "SELECT 'brings ' || item || ' ' || media, '' FROM brings",
        "SELECT 'uses ' || path || ' ' || media, '' FROM uses",
        "SELECT 'links ' || path || ' ' || link, '' FROM links",
        "SELECT 'moved ' || source, leads FROM moved",
        "SELECT 'other ' || rel, hash FROM others",
        "SELECT 'packed ' || rel, '' FROM packed",
        "SELECT 'room ' || folder || nr, kept FROM rooms",
        "SELECT 'tie ' || grp, said FROM ties",
        "SELECT 'media ' || name, '' FROM media",
        // Of many documents some are known, and a small publish can know fewer. What
        // matters of them is in `_headers`.
        "SELECT k, json_remove(v, '$.seen', '$.brings', '$.missing', '$.documents') FROM meta",
    ] {
        let rows: Vec<(String, Option<String>)> =
            sqlx::query_as(sql).fetch_all(&mut conn).await.unwrap();
        out.extend(rows.into_iter().map(|(k, v)| (k, v.unwrap_or_default())));
    }
    conn.close().await.unwrap();
    out
}

#[tokio::test]
async fn any_changes_in_any_order_are_a_full_build() {
    any_changes(Lab::new(POSTS).await).await;
}

/// Its files have the words of every page, and each page is in one of them.
#[tokio::test]
async fn any_changes_with_a_search_box_are_a_full_build() {
    any_changes(Lab::with(POSTS, true, false).await).await;
}

/// Pages lead to the same in other languages, and lists show those of their own.
#[tokio::test]
async fn any_changes_in_several_languages_are_a_full_build() {
    any_changes(Lab::with(POSTS, false, true).await).await;
}

/// Each language has its own files to search in.
#[tokio::test]
async fn any_changes_in_several_languages_with_a_search_box_are_a_full_build() {
    any_changes(Lab::with(POSTS, true, true).await).await;
}

/// An item can come to any page of a long list, and move between them.
#[tokio::test]
async fn any_changes_with_lists_by_name_are_a_full_build() {
    any_changes(Lab::ordered(POSTS, false, false, Some("$title")).await).await;
}

#[tokio::test]
async fn any_changes_with_lists_by_name_in_several_languages_are_a_full_build() {
    any_changes(Lab::ordered(POSTS, false, true, Some("$title")).await).await;
}

/// Somebody moves items in a list that is in an order by hand.
#[tokio::test]
async fn any_changes_with_lists_by_hand_are_a_full_build() {
    any_changes(Lab::ordered(POSTS, false, false, Some("$position")).await).await;
}

#[tokio::test]
async fn any_changes_with_lists_by_hand_in_several_languages_are_a_full_build() {
    any_changes(Lab::ordered(POSTS, false, true, Some("$position")).await).await;
}

/// Files for search engines, language models and apps list every page.
#[tokio::test]
async fn any_changes_with_files_that_list_all_pages_are_a_full_build() {
    any_changes(Lab::new(POSTS).await.listed().await).await;
}

#[tokio::test]
async fn any_changes_in_several_languages_with_such_files_are_a_full_build() {
    any_changes(Lab::with(POSTS, false, true).await.listed().await).await;
}

#[tokio::test]
async fn any_changes_of_pages_with_such_files_are_a_full_build() {
    any_changes_of_pages(Lab::with(20, true, true).await.listed().await).await;
}

/// Posts and pages have documents, and not all of those have a rule.
#[tokio::test]
async fn any_changes_with_documents_are_a_full_build() {
    any_changes(Lab::new(POSTS).await.papered().await).await;
}

#[tokio::test]
async fn any_changes_of_pages_with_documents_are_a_full_build() {
    any_changes_of_pages(Lab::with(20, true, true).await.papered().await).await;
}

/// A program of an add-on changes each page on its way to visitors.
#[tokio::test]
async fn any_changes_with_a_program_that_changes_pages_are_a_full_build() {
    any_changes(Lab::new(POSTS).await.changed().await).await;
}

#[tokio::test]
async fn any_changes_of_pages_in_several_languages_with_a_program_are_a_full_build() {
    any_changes_of_pages(Lab::with(20, true, true).await.changed().await).await;
}

/// Around most posts those are the same.
#[tokio::test]
async fn any_changes_with_lists_of_others_are_a_full_build() {
    any_changes(Lab::new(POSTS).await.beside().await).await;
}

#[tokio::test]
async fn any_changes_with_lists_of_others_in_several_languages_are_a_full_build() {
    any_changes(Lab::with(POSTS, false, true).await.beside().await).await;
}

/// Pages come, go, move and have other titles, which those below them show.
#[tokio::test]
async fn any_changes_of_pages_are_a_full_build() {
    any_changes_of_pages(Lab::new(20).await).await;
}

#[tokio::test]
async fn any_changes_of_pages_with_a_search_box_are_a_full_build() {
    any_changes_of_pages(Lab::with(20, true, false).await).await;
}

#[tokio::test]
async fn any_changes_of_pages_in_several_languages_are_a_full_build() {
    any_changes_of_pages(Lab::with(20, false, true).await).await;
}

async fn any_changes_of_pages(mut lab: Lab) {
    lab.paged = true;
    lab.add_notes().await;
    any_changes(lab).await;
}

/// A page that is put together on its own reads only the translations it asks
/// about: it leads to the same places, and lists the same, as in the whole site.
#[tokio::test]
async fn one_page_alone_knows_its_languages() {
    let mut lab = Lab::with(9, false, true).await;
    let blog = &lab.blog;
    let (pool, site) = (blog.env.pool.clone(), blog.env.f.site_id.clone());
    // Shows nothing of another page, and says where else it is.
    let words = page_of(&[json!({ "id": "t", "kind": "text", "props": { "text": "Alone" } })]);
    let mut own = Vec::new();
    for slug in ["alone", "pt-br/sozinha"] {
        let id = fixture::page(&pool, &site, slug, slug, words.clone()).await;
        published::publish_page(&pool, &id).await.unwrap();
        own.push(Target::page(&id));
    }
    blog.same(&own[0], &own[1]).await;
    // In one language, with a link to something that is said in both.
    let link = json!({ "id": "l", "kind": "link", "text": "One",
        "props": { "href": "/blog/post-6#more" } });
    let id = fixture::page(&pool, &site, "pt-br/liga", "Liga", page_of(&[link])).await;
    published::publish_page(&pool, &id).await.unwrap();
    // The posts in each language name their author in it.
    let ann = blog.id(&blog.people, "pt-br/ann").await;
    lab.set(&ann, "title", json!("Ana")).await;
    // Theirs, whichever of the two somebody chose, and by what the author is called.
    let main = lab.blog.id(&lab.blog.people, "ann").await;
    let by = |field: &str, value: &str| {
        let filter = json!([{ "field": field, "op": "eq", "value": value }]);
        list("by", "articles", json!({ "filter": filter }))
    };
    let sorted = |field: &str| {
        let sort = json!([{ "field": field, "dir": "asc" }]);
        list("by", "articles", json!({ "limit": 9, "sort": sort }))
    };
    for (nr, tree) in [
        by("author", &main),
        by("author", &ann),
        by("author", "ann"),
        by("author.$title", "Ana"),
        sorted("author"),
        sorted("author.$title"),
    ]
    .into_iter()
    .enumerate()
    {
        for slug in [format!("by-{nr}"), format!("pt-br/by-{nr}")] {
            let tree = page_of(std::slice::from_ref(&tree));
            let id = fixture::page(&pool, &site, &slug, &slug, tree).await;
            published::publish_page(&pool, &id).await.unwrap();
        }
    }
    // Without a page of its own, an original stands in for what nobody has translated.
    for n in 0..5 {
        let entry = json!({ "title": format!("Entry {n}") });
        let id = lab
            .blog
            .add(&lab.hidden, &format!("entry-{n}"), entry)
            .await;
        if n % 2 == 0 {
            let new = lab.blog.translate(&id, n < 4).await.unwrap();
            lab.set(&new, "title", json!(format!("Verbete {n}"))).await;
        }
    }
    let of = |id: &str, config: Value| list(id, "hidden", config);
    let sort = json!([{ "field": "$title", "dir": "desc" }]);
    let named = json!([{ "field": "$title", "op": "ne", "value": "Entry 1" }]);
    let by_date = of("dates", json!({ "per_page": 3 }));
    let in_order = of("order", json!({ "sort": sort }));
    let some = of("some", json!({ "sort": sort, "filter": named }));
    let next = of(
        "next",
        json!({ "sort": sort, "filter": named, "near": true, "limit": 2 }),
    );
    for (nr, lists) in [
        vec![by_date.clone()],
        vec![in_order.clone()],
        vec![some.clone(), by_date],
        // Together they are worth reading all of it.
        vec![in_order, some, next],
    ]
    .into_iter()
    .enumerate()
    {
        for slug in [format!("entries-{nr}"), format!("pt-br/entries-{nr}")] {
            let id = fixture::page(&pool, &site, &slug, &slug, page_of(&lists)).await;
            published::publish_page(&pool, &id).await.unwrap();
        }
    }

    // Nothing of these is online. Whoever makes the page sees the drafts.
    let notes = Collection {
        id: new_id(),
        site_id: site.clone(),
        name: "Notes".into(),
        slug: "notes".into(),
        title_field: Some("title".into()),
        ..Collection::default()
    };
    let about = json!({ "collection": "people" });
    let fields = [
        field(&notes.id, "title", FieldType::Text, json!({})),
        field(&notes.id, "author", FieldType::Reference, about),
    ];
    let mut tx = gesso_db::begin_immediate(&pool).await.unwrap();
    let made = collections::create_with_fields_in(&mut tx, &notes, &fields);
    made.await.unwrap();
    tx.commit().await.unwrap();
    for (n, who) in [&main, &ann, &main, &ann].into_iter().enumerate() {
        let note = Item {
            id: new_id(),
            collection_id: notes.id.clone(),
            slug: format!("note-{n}"),
            data: json!({ "title": format!("Note {n}"), "author": who })
                .as_object()
                .unwrap()
                .clone(),
            ..Item::default()
        };
        let id = gesso_db::items::create(&pool, note).await.unwrap().id;
        if n < 3 {
            let new = lab.blog.translate(&id, false).await.unwrap();
            let title = |item: &mut Item| drop(item.data.insert("title".into(), json!("Nota")));
            lab.blog.edit(&new, title, false).await;
        }
    }
    let sort = json!([{ "field": "author", "dir": "asc" }]);
    for (nr, config) in [
        json!({}),
        json!({ "sort": sort }),
        json!({ "filter": [{ "field": "author", "op": "eq", "value": ann }] }),
        json!({ "filter": [{ "field": "author", "op": "eq", "value": "ann" }] }),
        json!({ "filter": [{ "field": "author.$title", "op": "eq", "value": "Ana" }] }),
    ]
    .into_iter()
    .enumerate()
    {
        for slug in [format!("notes-{nr}"), format!("pt-br/notes-{nr}")] {
            let tree = page_of(&[list("notes", "notes", config.clone())]);
            let id = fixture::page(&pool, &site, &slug, &slug, tree).await;
            published::publish_page(&pool, &id).await.unwrap();
        }
    }

    let first = lab.blog.id(&lab.blog.posts, "post-0").await;
    lab.lead("before", &first).await;
    let state = AppState::new(&test_config(), pool.clone());
    let mut before = Vec::new();
    for nr in 0..CHANGES / 10 {
        before.push(match nr {
            0 => "as it is".into(),
            1 => {
                // To what is said in both, to what is not, and to where something was.
                let to = [
                    "/blog",
                    "/archive#a",
                    "/blog/post-0",
                    "/blog/post-1",
                    "/before",
                ];
                let links = to.map(|to| json!({ "label": to, "href": to }));
                let look = json!({ "revision": 1, "look": 1, "links": links,
                    "header": { "show": true, "languages": true }, "footer": { "menu": true } });
                let add = "INSERT INTO site_appearance (site_id, revision, document)
                     VALUES (?, 1, ?)";
                let add = sqlx::query(add).bind(&site).bind(look.to_string());
                add.execute(&pool).await.unwrap();
                "a menu".into()
            }
            _ => format!("{}, and {}", lab.spoken().await, lab.step().await),
        });
        let step = before.join("\n");
        lab.blog.env.check(&step).await;
        let posts = lab.blog.posts.clone();
        let next = lab.any(&posts).await;
        let same = super::alone::check(&lab.blog.env, &posts, &next, &step).await;
        assert!(same > 30, "{same} pages, {step}");
        // So does the editor, which reads the values of blocks on their own.
        let pages = "SELECT p.id, NULL FROM pages p WHERE p.page_kind = 'page'
             UNION ALL SELECT p.id, i.id FROM pages p JOIN items i ON i.collection_id = p.collection_id
             WHERE p.page_kind <> 'page' AND i.deleted_at IS NULL";
        let pages: Vec<(String, Option<String>)> =
            sqlx::query_as(pages).fetch_all(&pool).await.unwrap();
        assert!(pages.len() > 30, "{pages:?}");
        for (page, item) in pages {
            bound::tests::is_the_same(&state, &page, item.as_deref(), &step).await;
        }
    }
}

async fn any_changes(mut lab: Lab) {
    let mut before = Vec::new();
    let mut small = 0;
    for nr in 0..CHANGES {
        let mut what = lab.step().await;
        if lab.dice.roll(4) == 0 {
            what = format!("{what}, and {}", lab.step().await);
        }
        // The server starts again.
        let started = lab.dice.roll(4) == 0;
        before.push(format!(
            "{nr}: {what}{}",
            if started { " (start)" } else { "" }
        ));
        lab.blog.env.trusted = !started;
        let last = before.len().saturating_sub(5);
        let report = lab.check(&before[last..].join("\n")).await;
        lab.blog.env.trusted = true;
        small += usize::from(report.files.is_empty());
    }
    // A short one says nothing about this.
    assert!(cfg!(windows) || small > 30, "{small} small");
    // The server starts once more, and nothing is different.
    lab.blog.env.trusted = false;
    assert!(!lab.check("nothing").await.changed);
}
