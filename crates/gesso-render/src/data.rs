//! What a page tells search engines and social cards about itself, apart from
//! the plain tags in `html.rs`.

use crate::model::{
    Crumb, ImageAsset, ItemInfo, RenderNode, RenderNodeKind, RenderPage, RenderSite,
};
use crate::paths::{metadata_url, page_url, site_href};
use serde_json::{json, Map, Value};

/// JSON for a data block. `<` is escaped so it cannot end the script tag.
pub(crate) fn embedded(value: &Value) -> String {
    let raw = serde_json::to_string(value).unwrap_or_else(|_| "{}".into());
    raw.replace('<', "\\u003c").replace('&', "\\u0026")
}

/// Full address of the picture for social cards, and what is known about it.
/// `tree` is the page as it is shown.
pub(crate) fn social_image<'p>(
    site: &RenderSite,
    page: &'p RenderPage,
    tree: &'p RenderNode,
) -> Option<(String, Option<&'p ImageAsset>)> {
    let chosen = page.seo.social_image.as_deref();
    let chosen = chosen.and_then(|url| metadata_url(url, &site.base_url));
    if let Some(url) = chosen {
        return Some((url, None));
    }
    let shown = || shown_image(tree).filter(|_| page.tells);
    let asset = page.seo.image.as_ref().or_else(shown)?;
    Some((metadata_url(&asset.src, &site.base_url)?, Some(asset)))
}

/// Smaller ones are icons and signs.
const LEAST_WIDTH: u32 = 300;

/// The first picture on a page that is made for looking at. What a list shows
/// belongs to other pages.
#[must_use]
pub fn shown_image(tree: &RenderNode) -> Option<&ImageAsset> {
    picture_in(crate::ext::own_content(tree))
}

fn picture_in(node: &RenderNode) -> Option<&ImageAsset> {
    let fits = |asset: &&ImageAsset| {
        let path = asset.src.split(['?', '#']).next().unwrap_or_default();
        !path.is_empty()
            && !path.to_ascii_lowercase().ends_with(".svg")
            && asset.width.is_none_or(|width| width >= LEAST_WIDTH)
    };
    let own = match node.kind {
        RenderNodeKind::CollectionList => return None,
        RenderNodeKind::Image => node.image.as_ref().filter(fits),
        _ => {
            let text = node.text.as_deref().filter(|_| node.rich);
            let all = node.text_images.iter().filter(|(_, asset)| fits(asset));
            let all = all.filter_map(|(src, asset)| Some((text?.find(src.as_str())?, asset)));
            all.min_by_key(|(at, _)| *at).map(|(_, asset)| asset)
        }
    };
    own.or_else(|| node.children.iter().find_map(picture_in))
}

/// Shorter texts are labels, prices and lines above a heading.
const LEAST_WORDS: usize = 40;
const MOST_WORDS: usize = 200;

/// The first text of the page itself that is long enough to say what it is about.
pub(crate) fn first_words(tree: &RenderNode) -> Option<String> {
    fn of(node: &RenderNode) -> Option<String> {
        if node.kind == RenderNodeKind::CollectionList {
            return None;
        }
        let text = node.text.as_deref();
        let own = match node.kind {
            RenderNodeKind::Text if node.rich => crate::richtext::first_paragraph(text?),
            RenderNodeKind::Text => text.map(str::to_owned),
            _ => None,
        };
        own.filter(|own| own.trim().chars().count() >= LEAST_WORDS)
            .or_else(|| node.children.iter().find_map(of))
    }
    of(crate::ext::own_content(tree)).map(|text| crate::search::excerpt(&text, MOST_WORDS))
}

/// The article on this page and the way to it. `None` for a page that is
/// neither, and while the site has no address: every link in here is a full one.
pub(crate) fn json_ld(site: &RenderSite, page: &RenderPage, tree: &RenderNode) -> Option<String> {
    let url = page_url(&site.base_url, &page.path())?;
    let article = page.item.as_ref().filter(|item| item.article);
    let image = social_image(site, page, tree).map(|(image, _)| image);
    let mut graph = Vec::new();
    if let Some(item) = article.filter(|_| page.number() == 1) {
        graph.push(article_ld(site, page, item, &url, image.as_deref()));
    }
    let place = page.item.as_ref().and_then(|item| item.place.clone());
    if let Some(mut place) = place.filter(|_| page.number() == 1) {
        place["url"] = json!(url);
        if let Some(image) = &image {
            place["image"] = json!([image]);
        }
        if !site.name.is_empty() {
            place["parentOrganization"] = json!({ "@type": "Organization", "name": site.name });
        }
        graph.push(place);
    }
    if let Some(mut about) = page.about.clone().filter(|_| page.number() == 1) {
        about["name"] = json!(site.name);
        about["url"] = json!(url);
        if let Some(image) = &image {
            about["image"] = json!([image]);
        }
        graph.push(about);
    }
    // A page right below the front page says nothing by listing the two.
    if page.item.is_some() && !page.crumbs.is_empty() || page.crumbs.len() > 1 {
        graph.push(breadcrumbs(site, page, &url));
    }
    if graph.is_empty() {
        return None;
    }
    let all = json!({ "@context": "https://schema.org", "@graph": graph });
    Some(embedded(&all))
}

fn article_ld(
    site: &RenderSite,
    page: &RenderPage,
    item: &ItemInfo,
    url: &str,
    image: Option<&str>,
) -> Value {
    let mut out = Map::new();
    let mut put = |key: &str, value: Value| {
        let empty = value.as_str().is_some_and(str::is_empty);
        if !empty {
            out.insert(key.into(), value);
        }
    };
    put("@type", json!("Article"));
    put("headline", json!(page.title));
    put("url", json!(url));
    put("mainEntityOfPage", json!(url));
    put("datePublished", json!(item.published_at));
    put("dateModified", json!(item.updated_at));
    put("inLanguage", json!(site.lang));
    let description = page.seo.description.as_deref().unwrap_or_default();
    put("description", json!(description));
    if let Some(image) = image {
        put("image", json!([image]));
    }
    if !item.authors.is_empty() {
        let authors = item.authors.iter().map(|person| {
            let mut author = json!({ "@type": "Person", "name": person.name });
            if let Some(path) = &person.url {
                author["url"] = json!(site_href(&site.base_url, path));
            }
            author
        });
        put("author", authors.collect());
    }
    if !site.name.is_empty() {
        put(
            "publisher",
            json!({ "@type": "Organization", "name": site.name }),
        );
    }
    Value::Object(out)
}

fn breadcrumbs(site: &RenderSite, page: &RenderPage, url: &str) -> Value {
    let above = page.crumbs.iter().filter_map(|Crumb { title, slug }| {
        Some((title.as_str(), page_url(&site.base_url, slug)?))
    });
    let steps: Vec<Value> = above
        .chain([(page.title.as_str(), url.to_owned())])
        .enumerate()
        .map(|(i, (name, item))| {
            json!({ "@type": "ListItem", "position": i + 1, "name": name, "item": item })
        })
        .collect();
    json!({ "@type": "BreadcrumbList", "itemListElement": steps })
}
