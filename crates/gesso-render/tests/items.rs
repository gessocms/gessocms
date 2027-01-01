//! Pages of items, lists over several pages, and what a tree was filled from.

use gesso_core::content::{Filter, FilterOp, ListConfig, SortKey};
use gesso_render::{
    render_page_with, site_files, At, Collection, CollectionItem, Crumb, Current, ExtensionRuntime,
    FeedLink, FieldValue, ImageAsset, ItemInfo, PageLinks, PageMeta, Person, RenderNode,
    RenderNodeKind, RenderOptions, RenderPage, RenderSite, Resolver,
};
use serde_json::{json, Value};

fn heading(id: &str) -> RenderNode {
    RenderNode::new(id, RenderNodeKind::Heading).with_level(1)
}

fn item_page() -> RenderPage {
    let mut page = RenderPage::new("i1", "blog/rye", "Rye & </script>", heading("h"));
    page.seo.description = Some("How to bake it".into());
    page.seo.image = Some(ImageAsset::new("/media/a.jpg", "A loaf").with_size(1200, 800));
    page.item = Some(ItemInfo {
        section: "Posts".into(),
        article: true,
        published_at: "2026-12-01T08:00:00Z".into(),
        updated_at: "2026-12-02T08:00:00Z".into(),
        authors: vec![Person {
            name: "Ann".into(),
            url: Some("/people/ann/".into()),
        }],
        private: false,
        place: None,
    });
    page.crumbs = vec![
        Crumb {
            title: "Bakery".into(),
            slug: String::new(),
        },
        Crumb {
            title: "Blog".into(),
            slug: "blog".into(),
        },
    ];
    page
}

fn site(page: RenderPage) -> RenderSite {
    let mut site = RenderSite::single(page);
    site.name = "Bakery".into();
    site
}

fn html(site: &RenderSite) -> String {
    let none = ExtensionRuntime::empty();
    let opts = RenderOptions::default();
    render_page_with(site, &site.pages[0], &opts, &none)
        .unwrap()
        .html
}

fn data(html: &str) -> Value {
    let open = "<script type=\"application/ld+json\">";
    assert_eq!(html.matches(open).count(), 1);
    let json = html.split(open).nth(1).unwrap();
    serde_json::from_str(json.split("</script>").next().unwrap()).unwrap()
}

#[test]
fn an_article_tells_search_engines_and_cards_what_it_is() {
    let site = site(item_page());
    let html = html(&site);
    for tag in [
        "<link rel=\"canonical\" href=\"https://example.com/blog/rye/\">",
        "<meta property=\"og:type\" content=\"article\">",
        "<meta property=\"og:image\" content=\"https://example.com/media/a.jpg\">",
        "<meta property=\"og:image:width\" content=\"1200\">",
        "<meta property=\"og:image:alt\" content=\"A loaf\">",
        "<meta name=\"twitter:card\" content=\"summary_large_image\">",
        "<meta property=\"article:published_time\" content=\"2026-12-01T08:00:00Z\">",
        "<meta property=\"article:modified_time\" content=\"2026-12-02T08:00:00Z\">",
    ] {
        assert!(html.contains(tag), "{tag}");
    }
    let data = data(&html);
    let article = &data["@graph"][0];
    assert_eq!(article["@type"], "Article");
    assert_eq!(article["headline"], "Rye & </script>");
    assert_eq!(article["image"], json!(["https://example.com/media/a.jpg"]));
    assert_eq!(
        article["author"],
        json!([{ "@type": "Person", "name": "Ann", "url": "https://example.com/people/ann/" }])
    );
    let steps = &data["@graph"][1]["itemListElement"];
    assert_eq!(steps.as_array().unwrap().len(), 3);
    assert_eq!(steps[1]["item"], "https://example.com/blog/");
    assert_eq!(steps[2]["position"], 3);
}

#[test]
fn a_person_is_no_article_and_a_site_without_an_address_names_none() {
    let mut page = item_page();
    page.item.as_mut().unwrap().article = false;
    let mut site = site(page);
    let html_ = html(&site);
    assert!(html_.contains("og:type\" content=\"website\""));
    assert!(!html_.contains("article:"));
    assert_eq!(data(&html_)["@graph"][0]["@type"], "BreadcrumbList");
    site.base_url.clear();
    site.feeds.push(FeedLink {
        title: "Posts".into(),
        route: "blog".into(),
    });
    let html_ = html(&site);
    assert!(!html_.contains("ld+json") && !html_.contains("feed.xml"));
}

#[test]
fn a_page_in_a_folder_shows_the_way_to_it() {
    let mut page = RenderPage::new("p", "docs/setup", "Setup", heading("h"));
    let crumb = |title: &str, slug: &str| Crumb {
        title: title.into(),
        slug: slug.into(),
    };
    page.crumbs = vec![crumb("Bakery", "")];
    assert!(!html(&site(page.clone())).contains("<script"));
    page.crumbs.push(crumb("Docs", "docs"));
    let html = html(&site(page));
    let steps = &data(&html)["@graph"][0]["itemListElement"];
    assert_eq!(steps[1]["name"], "Docs");
}

#[test]
fn feeds_are_named_in_the_head() {
    let mut site = site(item_page());
    site.feeds.push(FeedLink {
        title: "Bakery \"Posts\"".into(),
        route: "blog".into(),
    });
    let html = html(&site);
    assert!(html.contains(
        "<link rel=\"alternate\" type=\"application/rss+xml\" title=\"Bakery &quot;Posts&quot;\" \
         href=\"https://example.com/blog/feed.xml\">"
    ));
    assert!(html.contains("type=\"application/feed+json\""));
}

#[test]
fn a_later_page_of_a_list_has_its_own_address_and_name() {
    let list = RenderNode::new("list", RenderNodeKind::CollectionList).with_child(heading("h"));
    let mut page = RenderPage::new("p", "blog", "Blog", list);
    page.seo.canonical = Some("https://elsewhere.test/blog/".into());
    page.paging = Some(PageLinks {
        node: "list".into(),
        page: 2,
        pages: 3,
        from_oldest: false,
    });
    let site = site(page);
    let html = html(&site);
    for part in [
        "<title>Blog - Page 2</title>",
        "<link rel=\"canonical\" href=\"https://example.com/blog/page/2/\">",
        "<link rel=\"prev\" href=\"https://example.com/blog/\">",
        "<link rel=\"next\" href=\"https://example.com/blog/page/3/\">",
        "</h1><nav class=\"gesso-pages\" aria-label=\"Pages\">",
        ":where(.gesso-pages ul){",
        "aria-current=\"page\">2</a>",
    ] {
        assert!(html.contains(part), "{part} in {html}");
    }
    let meta = PageMeta::of(&site, &site.pages[0]);
    assert_eq!(meta.slug, "blog/page/2");
    let files = site_files(&site, &[meta], &ExtensionRuntime::empty()).unwrap();
    let map = files.iter().find(|(name, _)| name == "sitemap.xml");
    assert!(!map.unwrap().1.contains("/page/2/"));
}

#[test]
fn the_search_file_is_optional_and_leaves_out_what_is_not_for_everyone() {
    let mut site = site(item_page());
    let mut hidden = item_page();
    hidden.slug = "staff/ann".into();
    hidden.item.as_mut().unwrap().private = true;
    let mut noindex = RenderPage::new("p", "secret", "Secret", heading("h"));
    noindex.seo.noindex = true;
    let name = |files: &[(String, String)], name: &str| {
        files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, body)| body.clone())
    };
    let ext = ExtensionRuntime::load([("llms-txt", &json!({})), ("publish-stats", &json!({}))]);
    site.pages.extend([hidden, noindex]);
    let files = |site: &RenderSite| {
        let metas: Vec<PageMeta> = site.pages.iter().map(|p| PageMeta::of(site, p)).collect();
        site_files(site, &metas, &ext).unwrap()
    };
    assert_eq!(name(&files(&site), "search.json"), None);
    site.search = true;
    let files = files(&site);
    let search: Value = serde_json::from_str(&name(&files, "search.json").unwrap()).unwrap();
    assert_eq!(
        search["pages"],
        json!([[
            "/blog/rye/",
            "Rye & </script>",
            "Posts",
            "How to bake it",
            ""
        ]])
    );
    for file in ["llms.txt", "analytics.json"] {
        assert!(!name(&files, file).unwrap().contains("staff"), "{file}");
    }
    // It is a page like any other all the same.
    assert!(name(&files, "sitemap.xml").unwrap().contains("/staff/ann/"));
}

fn item(id: &str, title: &str, data: &[(&str, FieldValue)]) -> CollectionItem {
    CollectionItem {
        id: id.into(),
        slug: id.into(),
        title: title.into(),
        data: data
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        ..CollectionItem::default()
    }
}

fn collections() -> Vec<Collection> {
    let by = |id: &str| ("by", FieldValue::Ref(id.into()));
    let posts = vec![
        item("p1", "One", &[by("ann")]),
        item("p2", "Two", &[by("bob")]),
        item(
            "p3",
            "Three",
            &[("by", FieldValue::Refs(vec!["ann".into(), "gone".into()]))],
        ),
    ];
    let people = vec![item("ann", "Ann", &[]), item("bob", "Bob", &[])];
    let named = |slug: &str, items| Collection {
        slug: slug.into(),
        items,
        ..Collection::default()
    };
    vec![named("posts", posts), named("people", people)]
}

#[test]
fn a_tree_says_what_it_was_filled_from() {
    let collections = collections();
    let resolver = Resolver::new(&collections, "en");
    let list = ListConfig {
        sort: vec![SortKey::asc("$title")],
        filter: vec![Filter {
            field: "by".into(),
            op: FilterOp::Eq,
            value: json!("$current"),
        }],
        per_page: Some(1),
        ..ListConfig::default()
    };
    let by = RenderNode::new("t", RenderNodeKind::Text).with_bind("by");
    let tree = RenderNode::new("l", RenderNodeKind::CollectionList)
        .with_list("posts", list)
        .with_child(by);
    let ann = &collections[1].items[0];
    let at = |page| At {
        item: Some(Current {
            collection: "people",
            item: ann,
        }),
        page,
    };
    let second = resolver.resolve(&tree, at(2)).unwrap();
    assert_eq!(second.paging.unwrap().pages, 2);
    // Only what is on this page counts, found or not.
    assert_eq!(second.reads.names, ["ann", "gone"]);
    assert!(second.reads.items.is_empty());
    assert_eq!(second.reads.lists.len(), 1);
    let seen = resolver.shown(&second.reads.lists[0], at(1).item);
    let ids: Vec<&str> = seen.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["p3"]);
    let first = resolver.resolve(&tree, at(1)).unwrap();
    assert_eq!(first.reads.names, ["ann"]);
    assert_eq!(first.reads.lists[0].page, 1);
}

/// What others call an item by, and where it is, hardly ever changes. Whoever shows
/// no more of it has nothing to do with the rest.
#[test]
fn who_only_names_an_item_does_not_count_as_a_reader_of_it() {
    let of = |collection: &str, bind: &str| {
        let mut text = RenderNode::new("t", RenderNodeKind::Text).with_bind(bind);
        text.binding.as_mut().unwrap().collection = collection.into();
        text
    };
    let text = |bind: &str| of("posts", bind);
    let theirs = |bind: &str| of("people", bind);
    let collections = collections();
    let resolver = Resolver::new(&collections, "en");
    let p3 = Current {
        collection: "posts",
        item: &collections[0].items[2],
    };
    let at = At {
        item: Some(p3),
        page: 1,
    };
    let several = |child: RenderNode| {
        let list = RenderNode::new("l", RenderNodeKind::CollectionList);
        let list = list.with_list("posts", ListConfig::default());
        list.with_bind("by").with_child(child)
    };
    for (tree, all) in [
        (text("by"), false),
        (text("by.$title"), false),
        (text("by.$url"), false),
        (text("by.role"), true),
        (text("by.$published_at"), true),
        (several(text("by")), false),
        (several(text("by.$slug")), false),
        (several(text("$index")), false),
        (several(theirs("$title")), false),
        (several(text("by.role")), true),
        (several(theirs("$published_at")), true),
        (several(theirs("role")), true),
    ] {
        let reads = resolver.resolve(&tree, at).unwrap().reads;
        assert_eq!(reads.items.contains(&"ann".to_owned()), all, "{tree:?}");
        assert_eq!(reads.names.contains(&"ann".to_owned()), !all, "{tree:?}");
    }
}
