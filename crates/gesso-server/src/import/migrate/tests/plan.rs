use super::*;
use std::collections::BTreeSet;

fn set(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn field(key: &str, kind: FieldKind) -> SiteField {
    SiteField {
        key: key.into(),
        name: key.into(),
        kind: Some(kind),
        target: None,
        required: false,
    }
}

/// A site with a start page, an about page and a small blog.
pub(super) fn site() -> SiteSnapshot {
    SiteSnapshot {
        locations: None,
        pages: set(&["", "about", "blog"]),
        collections: vec![SiteCollection {
            key: "posts".into(),
            name: "Posts".into(),
            route: Some("blog".into()),
            fields: vec![
                field("name", FieldKind::Text),
                field("content", FieldKind::RichText),
                field("cover", FieldKind::Gallery),
                SiteField {
                    required: true,
                    ..field("mood", FieldKind::Text)
                },
                field("distance_km", FieldKind::RichText),
            ],
            slugs: set(&["first-walk"]),
            has_feed: false,
        }],
        redirects: set(&["gone"]),
        ..SiteSnapshot::default()
    }
}

fn hugo() -> ImportBundle {
    bundle("hugo.zip", &folder("hugo"))
}

fn of<'a>(plan: &'a ImportPlan, key: &str) -> &'a CollectionPlan {
    plan.collections.iter().find(|c| c.source == key).unwrap()
}

/// What holds for every plan: no address is given twice, nothing leads to
/// something that will not exist, and redirects do not hide anything.
pub(super) fn check_plan(plan: &ImportPlan, site: &SiteSnapshot) {
    let mut taken: BTreeSet<String> = site.pages.clone();
    for c in &site.collections {
        for slug in &c.slugs {
            taken.extend(c.route.as_ref().map(|r| format!("{r}/{slug}")));
        }
    }
    let pages = plan
        .pages
        .iter()
        .filter(|p| p.action != Action::Skip)
        .map(|p| p.path.clone());
    let items = plan
        .collections
        .iter()
        .flat_map(|c| &c.items)
        .filter(|i| i.action != Action::Skip)
        .filter_map(|i| Some(i.address.as_ref()?.trim_matches('/').to_owned()));
    for path in pages.chain(items) {
        assert!(path.is_empty() || is_path(&path), "{path}");
        assert!(taken.insert(path.clone()), "{path} is given twice");
    }
    for r in &plan.redirects {
        assert!(
            gesso_core::content::address::Source::parse(&r.from).is_ok(),
            "{r:?}"
        );
        assert!(!taken.contains(&r.from), "{r:?} hides a page");
        assert!(taken.contains(&r.to), "{r:?} leads nowhere");
    }
}

#[test]
fn an_empty_site_takes_everything_as_it_is() {
    let bundle = hugo();
    let empty = SiteSnapshot::default();
    let p = plan(&bundle, &empty);
    check_plan(&p, &empty);
    assert!(p.conflicts.is_empty());
    let posts = of(&p, "posts");
    assert_eq!(posts.target, CollectionTarget::New("posts".into()));
    assert_eq!(
        posts.route.as_deref(),
        Some("posts"),
        "the old addresses held dates"
    );
    let walk = &posts.items[0];
    assert_eq!(walk.address.as_deref(), Some("/posts/first-walk/"));
    assert_eq!(
        p.counts,
        Counts {
            items: 7,
            pages: 3,
            published: 9,
            drafts: 1,
            skipped: 0,
            authors: 1,
            media: 3,
            menus: 1,
        }
    );
    let redirects: Vec<(&str, &str)> = p
        .redirects
        .iter()
        .map(|r| (r.from.as_str(), r.to.as_str()))
        .collect();
    assert_eq!(
        redirects,
        [
            ("2023/04/first-walk", "posts/first-walk"),
            ("2023/06/second-walk", "posts/second-walk"),
            ("old/first-walk", "posts/first-walk"),
            ("team/old.html", "about"),
            ("who", "about"),
        ]
    );
    assert!(p.lost.is_empty(), "{:?}", p.lost);
    assert_eq!(
        p.lists,
        [ListPlan {
            collection: "posts".into(),
            path: "posts".into(),
            place: ListPlace::Page("posts".into()),
        }]
    );
    assert!(p.home.is_none(), "the export has a start page");
    assert_eq!((p.links.updated, p.links.broken), (2, 0));
    assert_eq!(
        (p.media.archive, p.media.download, p.media.unused),
        (3, 0, 0)
    );
    let used_in = |f: &MediaFile| f.used_in.title == "The first walk";
    assert!(p.media.files.iter().all(used_in));
}

#[test]
fn texts_get_the_new_addresses() {
    let bundle = hugo();
    let p = plan(&bundle, &site());
    for (old, new) in [
        ("/2023/04/first-walk/", Some("/blog/first-walk-2/")),
        ("/2023/04/first-walk", Some("/blog/first-walk-2/")),
        (
            "/2023/04/First-Walk/index.html#x",
            Some("/blog/first-walk-2/#x"),
        ),
        (
            "/2023/04/first-walk/?utm_source=mail",
            Some("/blog/first-walk-2/"),
        ),
        ("/old/first-walk/", Some("/blog/first-walk-2/")),
        ("/about/", Some("/about-2/")),
        ("/nothing/", None),
        ("https://o.example/about/", None),
    ] {
        assert_eq!(p.resolve(old).as_deref(), new, "{old}");
    }
    let about = &bundle.pages[1].body;
    assert_eq!(
        p.text(about, &|_| Change::Keep),
        "<p>We walk. <a href=\"/blog/first-walk-2/\">First walk</a>.</p>"
    );
}

#[test]
fn a_used_site_keeps_what_it_has() {
    let bundle = hugo();
    let site = site();
    let p = plan(&bundle, &site);
    check_plan(&p, &site);
    let posts = of(&p, "posts");
    assert_eq!(posts.target, CollectionTarget::Existing("posts".into()));
    assert_eq!(posts.route.as_deref(), Some("blog"));
    let targets: Vec<(&str, FieldTarget)> = posts
        .fields
        .iter()
        .map(|f| (f.source.as_str(), f.target.clone()))
        .collect();
    let existing = |key: &str, kind| FieldTarget::Existing {
        key: key.into(),
        kind,
    };
    let new = |key: &str, kind| FieldTarget::New {
        key: key.into(),
        kind,
    };
    assert_eq!(
        targets,
        [
            ("title", existing("name", FieldKind::Text)),
            ("body", existing("content", FieldKind::RichText)),
            ("excerpt", new("excerpt", FieldKind::LongText)),
            ("image", existing("cover", FieldKind::Gallery)),
            ("author", new("author", FieldKind::Ref)),
            ("tags", new("tags", FieldKind::MultiRef)),
            ("categories", new("categories", FieldKind::MultiRef)),
            ("date", FieldTarget::Published),
            // The site uses the name for something else.
            ("distance_km", new("distance_km_2", FieldKind::Number)),
        ]
    );
    assert_eq!(posts.missing_required, ["mood"]);
    let conflicts: Vec<(&str, TakenBy, Option<&str>)> = p
        .conflicts
        .iter()
        .map(|c| (c.wanted.as_str(), c.taken_by, c.given.as_deref()))
        .collect();
    assert_eq!(
        conflicts,
        [
            ("/", TakenBy::Page, Some("/home/")),
            ("/about/", TakenBy::Page, Some("/about-2/")),
            (
                "/blog/first-walk/",
                TakenBy::Item,
                Some("/blog/first-walk-2/")
            ),
        ]
    );
    // `/about/` answers already, so nothing can redirect from it.
    assert!(p
        .lost
        .iter()
        .any(|l| l.address == "/about/" && l.reason == LostReason::InUse));
}

#[test]
fn people_can_decide_otherwise() {
    let bundle = hugo();
    let site = site();
    let choices: Choices = serde_json::from_value(serde_json::json!({
        "on_conflict": "skip",
        "collections": {
            "tags": "skip",
            "categories": {"new": {"route": ""}},
            "posts": {"new": {"route": "walks"}}
        },
        "fields": {"posts": {"distance_km": "skip"}}
    }))
    .unwrap();
    let p = plan_with(&bundle, &site, &choices);
    check_plan(&p, &site);
    let posts = of(&p, "posts");
    assert_eq!(posts.target, CollectionTarget::New("posts-2".into()));
    assert_eq!(
        posts.items[0].address.as_deref(),
        Some("/walks/first-walk/")
    );
    let field = |key: &str| posts.fields.iter().find(|f| f.source == key).unwrap();
    assert_eq!(
        field("tags").target,
        FieldTarget::Skip,
        "its collection is left out"
    );
    assert_eq!(field("distance_km").target, FieldTarget::Skip);
    assert_eq!(of(&p, "categories").route, None);
    assert!(of(&p, "tags")
        .items
        .iter()
        .all(|i| i.action == Action::Skip));
    let about = p.pages.iter().find(|p| p.source == "about").unwrap();
    assert_eq!((about.action, about.path.as_str()), (Action::Skip, "about"));
    assert_eq!(
        p.resolve("/who/").as_deref(),
        Some("/about/"),
        "the page there stands in"
    );
    assert_eq!(p.counts.skipped, 4);
}

#[test]
fn reserved_and_redirecting_addresses_are_not_used() {
    let long = ["a"; 5].map(|a| a.repeat(39)).join("/");
    let files: Vec<(String, Vec<u8>)> = ["media", "media/a", "gone", "a/page/2", "a/page/x", &long]
        .iter()
        .map(|p| (format!("{p}.md"), b"text".to_vec()))
        .collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), &b[..])).collect();
    let b = bundle("x.zip", &zip(&files));
    let mut site = site();
    site.pages.insert(long.clone());
    let p = plan(&b, &site);
    check_plan(&p, &site);
    let paths: Vec<(&str, &str)> = p
        .pages
        .iter()
        .map(|p| (p.source.as_str(), p.path.as_str()))
        .collect();
    assert_eq!(
        paths,
        [
            ("a/page/2", "a/page-2/2"),
            ("a/page/x", "a/page-2/x"),
            // No room for a number behind it, so it moves to the top.
            (long.as_str(), &long[..39]),
            ("gone", "gone-2"),
            ("media", "media-2"),
            ("media/a", "media-2/a"),
        ]
    );
}

#[test]
fn a_route_can_be_reserved_or_in_use() {
    let choose = |route: &str| {
        let choices = Choices {
            collections: [(
                "posts".to_owned(),
                CollectionChoice::New {
                    route: route.into(),
                },
            )]
            .into(),
            ..Choices::default()
        };
        let p = plan_with(&hugo(), &site(), &choices);
        check_plan(&p, &site());
        of(&p, "posts").route.clone().unwrap()
    };
    assert_eq!(choose("/media/news/"), "media-2/news");
    assert_eq!(choose("blog"), "blog-2");
    assert_eq!(choose("Not a Route"), "posts-2");
}

#[test]
fn every_format_can_be_planned() {
    for (name, bytes) in [
        ("wordpress.xml", fixture("wordpress.xml")),
        ("ghost.json", fixture("ghost.json")),
        ("webflow.zip", folder("webflow")),
        ("products.csv", fixture("products.csv")),
        ("content.json", fixture("content.json")),
        ("jekyll.zip", folder("jekyll")),
        ("astro.zip", folder("astro")),
        ("feed.xml", fixture("feed.rss")),
        ("atom.xml", fixture("feed.atom")),
    ] {
        let b = bundle(name, &bytes);
        for site in [SiteSnapshot::default(), site()] {
            let p = plan(&b, &site);
            check_plan(&p, &site);
            assert_eq!(p, plan(&b, &site), "{name}: same input, same plan");
            let values = |c: &CollectionPlan| c.fields.len();
            assert!(p.collections.iter().all(|c| values(c) > 0), "{name}");
            serde_json::to_string(&p).unwrap();
        }
    }
}

#[test]
fn values_follow_their_field() {
    use FieldKind as K;
    let media = MediaRef::default();
    for (value, kind, want) in [
        (
            FieldValue::Text("a".into()),
            K::LongText,
            Some(FieldValue::Text("a".into())),
        ),
        (
            FieldValue::Number(4.into()),
            K::Text,
            Some(FieldValue::Text("4".into())),
        ),
        (
            FieldValue::Date("1970-01-02".into()),
            K::DateTime,
            // One more says that it is a day without a time.
            Some(FieldValue::DateTime(86_400_001)),
        ),
        (
            FieldValue::Media(media.clone()),
            K::Gallery,
            Some(FieldValue::Gallery(vec![media])),
        ),
        (FieldValue::Bool(true), K::Number, None),
        (FieldValue::Refs(vec!["a".into(), "b".into()]), K::Ref, None),
    ] {
        assert_eq!(value.clone().into_kind(kind), want, "{value:?} as {kind:?}");
    }
}

/// Old addresses that no page here could have still lead to the new one.
#[test]
fn legacy_addresses_become_redirects() {
    let xml = r#"<?xml version="1.0"?><rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:wp="http://wordpress.org/export/1.2/"><channel><title>Old</title><link>https://old.example</link><wp:base_blog_url>https://old.example</wp:base_blog_url>
<item><title>One</title><link>https://old.example/2024/03/My_Post.html</link><content:encoded><![CDATA[<p>See <a href="https://old.example/?p=8">two</a> and the <a href="https://old.example/files/menu.pdf">menu</a>.</p>]]></content:encoded><wp:post_id>7</wp:post_id><wp:post_name>one</wp:post_name><wp:status>publish</wp:status><wp:post_type>post</wp:post_type></item>
<item><title>Two</title><link>https://old.example/?p=8</link><content:encoded>x</content:encoded><wp:post_id>8</wp:post_id><wp:post_name>two</wp:post_name><wp:status>publish</wp:status><wp:post_type>post</wp:post_type></item>
<item><title>Three</title><link>https://old.example/caf%C3%A9/</link><content:encoded>x</content:encoded><wp:post_id>9</wp:post_id><wp:post_name>three</wp:post_name><wp:status>publish</wp:status><wp:post_type>post</wp:post_type></item>
</channel></rss>"#;
    let b = bundle("old.xml", xml.as_bytes());
    let empty = SiteSnapshot::default();
    let p = plan(&b, &empty);
    check_plan(&p, &empty);
    let from: Vec<&str> = p.redirects.iter().map(|r| r.from.as_str()).collect();
    assert!(from.contains(&"2024/03/My_Post.html"), "{from:?}");
    assert!(from.contains(&"?p=8"), "{from:?}");
    assert!(from.contains(&"caf\u{e9}"), "{from:?}");
    assert!(p.lost.is_empty(), "{:?}", p.lost);
    assert_eq!(
        p.home.as_deref(),
        Some(""),
        "there is no start page anywhere"
    );

    // The linked document moves to the library like a picture.
    let menu = "https://old.example/files/menu.pdf";
    assert_eq!(p.media.files.len(), 1);
    assert_eq!(
        (p.media.files[0].key.as_str(), p.media.files[0].uses),
        (menu, 1)
    );
    let body = collection(&b, "posts").items[0].body.as_deref().unwrap();
    let new = p.text(body, &|key| Change::To(format!("/media/{}", key.len())));
    assert_eq!(
        new,
        format!(
            "<p>See <a href=\"/posts/two/\">two</a> and the <a href=\"/media/{}\">menu</a>.</p>",
            menu.len()
        )
    );
    let without = p.text(body, &|_| Change::Remove);
    assert!(without.ends_with("and the menu.</p>"), "{without}");

    let choices = Choices {
        redirects: false,
        ..Choices::default()
    };
    assert!(plan_with(&b, &empty, &choices).redirects.is_empty());
}

/// Categories and writers the site has are used, not doubled.
#[test]
fn groupings_join_what_the_site_has() {
    let b = hugo();
    let mut site = site();
    site.collections.push(SiteCollection {
        key: "tags".into(),
        name: "Tags".into(),
        route: None,
        fields: vec![field("title", FieldKind::Text)],
        has_feed: false,
        slugs: collection(&b, "tags")
            .items
            .iter()
            .map(|i| i.slug.clone())
            .collect(),
    });
    let p = plan(&b, &site);
    check_plan(&p, &site);
    let tags = of(&p, "tags");
    assert!(!tags.items.is_empty());
    assert!(tags
        .items
        .iter()
        .all(|i| i.action == Action::Reuse && i.slug == i.source));
    assert!(p.conflicts.iter().all(|c| c.origin.collection != "tags"));
    assert_eq!(p.counts.skipped, 0);
}

#[test]
fn a_post_names_its_writer_without_a_collection_of_writers() {
    let choices: Choices =
        serde_json::from_value(serde_json::json!({"collections": {"authors": "skip"}})).unwrap();
    let p = plan_with(&hugo(), &SiteSnapshot::default(), &choices);
    let author = of(&p, "posts")
        .fields
        .iter()
        .find(|f| f.source == AUTHOR)
        .unwrap();
    assert_eq!(
        author.target,
        FieldTarget::New {
            key: "author".into(),
            kind: FieldKind::Text
        }
    );
}

#[test]
fn a_list_goes_where_the_items_are() {
    let b = hugo();
    let place = |site: &SiteSnapshot, choices: &Choices| {
        let p = plan_with(&b, site, choices);
        check_plan(&p, site);
        p.lists.first().map(|l| (l.path.clone(), l.place.clone()))
    };
    let to = |route: &str| Choices {
        collections: [(
            "posts".to_owned(),
            CollectionChoice::New {
                route: route.into(),
            },
        )]
        .into(),
        ..Choices::default()
    };
    let none = SiteSnapshot::default();
    assert_eq!(
        place(&none, &to("posts")),
        Some(("posts".into(), ListPlace::Page("posts".into()))),
        "the old list page keeps its text"
    );
    assert_eq!(
        place(&none, &to("news")),
        Some(("news".into(), ListPlace::New))
    );
    let mut site = site();
    site.collections.clear();
    assert_eq!(
        place(&site, &to("blog")),
        Some(("blog".into(), ListPlace::Taken))
    );
    let off = Choices {
        layouts: false,
        ..Choices::default()
    };
    assert_eq!(place(&none, &off), None);
}

#[test]
fn the_start_page_can_take_the_place_of_the_one_there() {
    let mut site = SiteSnapshot::default();
    site.pages.insert(String::new());
    let mut choices = Choices {
        start_page: true,
        on_conflict: OnConflict::Skip,
        ..Choices::default()
    };
    // The export has a start page. It is not skipped, although the site has one.
    let b = bundle("export.xml", &fixture("wordpress.xml"));
    let p = plan_with(&b, &site, &choices);
    assert!(p.front && p.home.is_none());
    assert_eq!(
        (p.pages[0].source.as_str(), p.pages[0].path.as_str()),
        ("", "home")
    );
    assert_eq!(p.resolve("/").as_deref(), Some("/"));
    // It has only posts, so a page is made for them.
    let b = bundle("feed.xml", &fixture("feed.rss"));
    let p = plan_with(&b, &site, &choices);
    assert!(p.front);
    assert_eq!(p.home.as_deref(), Some("home"));
    choices.start_page = false;
    let p = plan_with(&b, &site, &choices);
    assert!(!p.front && p.home.is_none());
    // Nothing to take the place of.
    choices.start_page = true;
    let p = plan_with(&b, &SiteSnapshot::default(), &choices);
    assert!(!p.front);
    assert_eq!(p.home.as_deref(), Some(""));
}
