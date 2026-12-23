//! What visitors get of a collection, apart from its items. The publisher
//! rebuilds pages by it, and a change that makes it differ is published at
//! once. Nothing else decides that.
//!
//! The patterns below name every setting on purpose: a new one does not
//! compile before somebody said whether visitors can see it.

use super::{Collection, Field, FieldOptions, Settings, Shape, SubField};
use serde_json::{json, Value};

impl Collection {
    /// The path its feed is under. A collection that is kept out of the public
    /// API has none.
    pub fn feed_route(&self) -> Option<&str> {
        let on = self.settings.feed && self.settings.public_api;
        self.route.as_deref().filter(|_| on)
    }
}

/// What a collection has on the site.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OnSite {
    #[default]
    NoItems,
    /// Live items, on pages that somebody designed or on no pages of their own.
    Items,
    /// Live items on pages with the built-in layout, which puts the fields in
    /// their order and writes their names next to them.
    BuiltIn,
}

impl Shape {
    /// `None` while the site takes nothing from this collection. Without live
    /// items it still has a feed, when it is set to have one and the site does
    /// not ask for approval.
    pub fn face(&self, on_site: OnSite) -> Option<String> {
        let Collection {
            id: _,
            site_id: _,
            name,
            slug,
            route,
            template_page_id,
            title_field,
            singular_name: _,
            description,
            settings,
        } = &self.collection;
        let Settings {
            sort,
            feed: _,
            feed_full,
            seo,
            public_api,
        } = settings;
        let feed = self.collection.feed_route();
        let feed = feed.map(|route| json!([route, name, description, feed_full]));
        let mut fields: Vec<&Field> = self.fields.iter().collect();
        match on_site {
            OnSite::NoItems => return feed.map(|feed| feed.to_string()),
            OnSite::Items => fields.sort_by_key(|f| &f.key),
            OnSite::BuiltIn => {}
        }
        let named = on_site == OnSite::BuiltIn;
        let fields: Vec<Value> = fields.into_iter().map(|f| field(f, named)).collect();
        let items = json!([name, slug, route, template_page_id, title_field, sort, seo]);
        Some(json!([feed, items, public_api, fields]).to_string())
    }
}

fn field(field: &Field, named: bool) -> Value {
    let Field {
        id: _,
        collection_id: _,
        name,
        key,
        field_type,
        required: _,
        // The fields are in this order.
        position: _,
        help: _,
        options: of,
    } = field;
    json!([named.then_some(name), key, field_type, options(of)])
}

fn options(of: &FieldOptions) -> Value {
    let FieldOptions {
        default: _,
        placeholder: _,
        min: _,
        max: _,
        pattern: _,
        unique: _,
        localizable: _,
        options: choices,
        multiple,
        collection,
        fields,
    } = of;
    let parts: Vec<Value> = fields.iter().map(part).collect();
    json!([choices, multiple, collection, parts])
}

fn part(part: &SubField) -> Value {
    let SubField {
        key,
        name: _,
        field_type,
        required: _,
        help: _,
        options: of,
    } = part;
    json!([key, field_type, options(of)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{Choice, FieldType};

    fn shape() -> Shape {
        let field = |key: &str| Field {
            key: key.into(),
            name: key.into(),
            ..Field::default()
        };
        Shape {
            collection: Collection {
                name: "Posts".into(),
                slug: "posts".into(),
                route: Some("blog".into()),
                ..Collection::default()
            },
            fields: vec![field("title"), field("body")],
        }
    }

    type Change = fn(&mut Shape);

    #[test]
    fn a_change_shows_where_something_on_the_site_carries_it() {
        // What changes, and where it shows: with the built-in layout, with a
        // design, and with nothing but a feed.
        let changes: [(&str, Change, [bool; 3]); 14] = [
            ("name", |s| s.collection.name = "News".into(), [true; 3]),
            ("address", |s| s.collection.route = None, [true; 3]),
            (
                "feed off",
                |s| s.collection.settings.feed = false,
                [true; 3],
            ),
            (
                "whole articles",
                |s| s.collection.settings.feed_full = true,
                [true; 3],
            ),
            (
                "not in the API",
                |s| s.collection.settings.public_api = false,
                [true; 3],
            ),
            (
                "about the feed",
                |s| s.collection.description = "All of it".into(),
                [true; 3],
            ),
            (
                "title field",
                |s| s.collection.title_field = Some("body".into()),
                [true, true, false],
            ),
            (
                "template",
                |s| s.collection.template_page_id = Some("t".into()),
                [true, true, false],
            ),
            (
                "kind of field",
                |s| s.fields[1].field_type = FieldType::RichText,
                [true, true, false],
            ),
            (
                "choices",
                |s| s.fields[1].options.options = vec![Choice::default()],
                [true, true, false],
            ),
            (
                "label",
                |s| s.fields[1].name = "Text".into(),
                [true, false, false],
            ),
            ("order", |s| s.fields.swap(0, 1), [true, false, false]),
            ("help", |s| s.fields[1].help = "Write".into(), [false; 3]),
            (
                "rules for writers",
                |s| {
                    s.fields[1].required = true;
                    s.fields[1].options.placeholder = "Text".into();
                    s.collection.singular_name = "Post".into();
                },
                [false; 3],
            ),
        ];
        let mut before = shape();
        before.collection.settings.feed = true;
        for (what, change, shows) in changes {
            let mut after = before.clone();
            change(&mut after);
            let differs = [OnSite::BuiltIn, OnSite::Items, OnSite::NoItems]
                .map(|on_site| before.face(on_site) != after.face(on_site));
            assert_eq!(differs, shows, "{what}");
        }
    }

    #[test]
    fn a_collection_without_items_and_feed_shows_nothing() {
        let mut quiet = shape();
        assert_eq!(quiet.face(OnSite::NoItems), None);
        assert!(quiet.face(OnSite::Items).is_some());
        quiet.collection.settings.feed = true;
        assert!(quiet.face(OnSite::NoItems).is_some());
        quiet.collection.route = None;
        assert_eq!(quiet.face(OnSite::NoItems), None);
    }
}
