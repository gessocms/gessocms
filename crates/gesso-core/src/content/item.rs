use super::id::{now_ms, validate_id};
use super::{value, Collection, Field, ValidationError};
use crate::changes::{Node, Op, Patch};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Settings an item has beside its fields: for search engines and social cards,
/// named as on a page, and [`PUBLISHED_AT`].
pub const SEO_KEYS: &[&str] = &[
    "canonical",
    "description",
    "noindex",
    PUBLISHED_AT,
    "social_description",
    "social_image",
    "social_title",
    "title",
];
/// The publication date somebody chose, instead of the moment the item first
/// went live.
pub const PUBLISHED_AT: &str = "published_at";
/// How far ahead a clock may be before a date counts as in the future.
const CLOCK_DRIFT_MS: i64 = 5 * 60 * 1000;
/// Kind of the [`Node`] an item is edited as.
pub const ITEM_KIND: &str = "item";
const SLUG: &str = "$slug";
const SEO: &str = "$seo.";

/// One entry of a collection: the draft, and what is live.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub collection_id: String,
    pub slug: String,
    pub data: Map<String, Value>,
    /// Published while there is a live snapshot. Inserting an item with
    /// `Published` publishes it.
    pub status: ItemStatus,
    pub updated_at: i64,
    #[serde(default)]
    pub seo: Map<String, Value>,
    /// Order by hand, lowest first.
    #[serde(default)]
    pub position: i64,
    /// Rises by one with every write to the draft.
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub created_by: Option<String>,
    #[serde(default)]
    pub deleted_at: Option<i64>,
    /// Since when visitors have known it, also while it is off the site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_published_at: Option<i64>,
    #[serde(default)]
    pub live: Option<Box<LiveItem>>,
}

/// What visitors see of an item.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveItem {
    pub slug: String,
    pub data: Map<String, Value>,
    pub seo: Map<String, Value>,
    pub published_at: i64,
    pub first_published_at: i64,
}

/// Draft items are editor-only; published items are public.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    #[default]
    Draft,
    Published,
}

impl ItemStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
        }
    }
}

impl std::str::FromStr for ItemStatus {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "draft" => Ok(Self::Draft),
            "published" => Ok(Self::Published),
            _ => Err(ValidationError::InvalidItemStatus(s.into())),
        }
    }
}

impl Item {
    /// Whether the draft can be stored. Publishing asks for more: see
    /// [`value::check_item`].
    pub fn validate(&self, fields: &[Field]) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.collection_id)?;
        crate::languages::validate_item_slug(&self.slug)?;
        let mut problems = value::check_draft(fields, &self.data);
        problems.extend(check_seo(&self.seo));
        if problems.is_empty() {
            Ok(())
        } else {
            Err(ValidationError::Item(problems))
        }
    }

    pub fn title(&self, collection: &Collection) -> String {
        value::item_title(collection.title_field.as_deref(), &self.data, &self.slug)
    }

    /// The publication date chosen for the draft, in Unix milliseconds.
    pub fn chosen_date(&self) -> Option<i64> {
        value::ms_from_utc(self.seo.get(PUBLISHED_AT)?.as_str()?)
    }

    /// The chosen date while it is still to come: publishing the item now puts
    /// it online then.
    pub fn planned_date(&self) -> Option<i64> {
        (self.chosen_date()).filter(|at| *at > now_ms() + CLOCK_DRIFT_MS)
    }

    /// The draft differs from what visitors see.
    pub fn has_unpublished_edits(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| l.slug != self.slug || l.data != self.data || l.seo != self.seo)
    }

    /// The draft as one node, so changes to it go through the same patches,
    /// history and merging as changes to a page. Every field is a prop; the
    /// slug is `$slug` and each search setting `$seo.<name>`.
    pub fn node(&self) -> Node {
        item_node(&self.id, &self.slug, &self.data, &self.seo)
    }

    /// The patch that makes this draft hold what `next` holds, field by field.
    pub fn patch_to(&self, next: &Item) -> Patch {
        let (before, after) = (self.node().props, next.node().props);
        let set = after
            .iter()
            .filter(|(key, value)| before.get(*key) != Some(value))
            .map(|(key, value)| Op::Set {
                id: self.id.clone(),
                prop: key.clone(),
                value: value.clone(),
            });
        let unset = before.keys().filter(|key| !after.contains_key(*key));
        set.chain(unset.map(|key| Op::Unset {
            id: self.id.clone(),
            prop: key.clone(),
        }))
        .collect()
    }

    /// Take the draft back out of [`Item::node`].
    pub fn set_node(&mut self, node: &Node) {
        let (slug, data, seo) = item_parts(node);
        self.slug = slug;
        self.data = data;
        self.seo = seo;
    }
}

pub fn item_node(
    id: &str,
    slug: &str,
    data: &Map<String, Value>,
    seo: &Map<String, Value>,
) -> Node {
    let mut props: BTreeMap<String, Value> =
        data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    props.insert(SLUG.into(), slug.into());
    props.extend(seo.iter().map(|(k, v)| (format!("{SEO}{k}"), v.clone())));
    Node {
        id: id.into(),
        kind: ITEM_KIND.into(),
        props,
        style: BTreeMap::new(),
        content: None,
        binding: None,
        children: Vec::new(),
    }
}

/// Slug, data and search settings of an item node.
pub fn item_parts(node: &Node) -> (String, Map<String, Value>, Map<String, Value>) {
    let (mut slug, mut data, mut seo) = (String::new(), Map::new(), Map::new());
    for (key, value) in &node.props {
        if key == SLUG {
            slug = value.as_str().unwrap_or_default().to_owned();
        } else if let Some(name) = key.strip_prefix(SEO) {
            seo.insert(name.to_owned(), value.clone());
        } else {
            data.insert(key.clone(), value.clone());
        }
    }
    (slug, data, seo)
}

/// Whether an item node may have this prop.
pub(crate) fn is_item_prop(prop: &str) -> bool {
    prop == SLUG
        || prop
            .strip_prefix(SEO)
            .is_some_and(|key| SEO_KEYS.contains(&key))
        || super::validate_field_key(prop).is_ok()
}

/// Problems with the settings beside the fields, named `$seo.title` and so on.
pub fn check_seo(seo: &Map<String, Value>) -> Vec<value::Problem> {
    let mut out = Vec::new();
    for (key, v) in seo {
        let text = v.as_str();
        let limit = match key.as_str() {
            "title" | "social_title" => 160,
            "description" | "social_description" => 500,
            _ => 2048,
        };
        let wrong = match key.as_str() {
            "noindex" => (!v.is_boolean()).then_some("This has to be true or false."),
            "canonical" | "social_image" => {
                let ok = text.is_some_and(|s| s.is_empty() || is_web_address(s));
                (!ok).then_some("Use a full address that starts with https:// or http://.")
            }
            PUBLISHED_AT => match text.and_then(value::ms_from_utc) {
                None => Some("This has to be a date and time like 2026-12-31T09:30:00Z."),
                Some(_) => None,
            },
            _ if !SEO_KEYS.contains(&key.as_str()) => Some("There is no such setting."),
            _ => text.is_none().then_some("This has to be text."),
        };
        let at = format!("{SEO}{key}");
        if let Some(message) = wrong {
            out.push(value::Problem::new(at, "type", message));
        } else if text.is_some_and(|s| s.chars().count() > limit || s.contains('\0')) {
            let message = format!("This has to be at most {limit} characters.");
            out.push(value::Problem::new(at, "too_long", message));
        }
    }
    out
}

fn is_web_address(s: &str) -> bool {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"));
    let host = rest.and_then(|r| r.split(['/', '?', '#']).next());
    crate::changes::looks_like_href(s) && host.is_some_and(|h| !h.is_empty() && !h.contains('@'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{apply_inverse_mut, apply_mut, ChangeError};
    use crate::content::{new_id, FieldOptions, FieldType};
    use crate::merge;
    use serde_json::json;

    fn item() -> Item {
        let Value::Object(data) = json!({ "title": "Hi", "level": "hard", "label": "A" }) else {
            unreachable!()
        };
        Item {
            id: new_id(),
            collection_id: new_id(),
            slug: "hi".into(),
            data,
            ..Item::default()
        }
    }

    fn patch(v: Value) -> Patch {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_patch_between_two_drafts_names_only_what_differs() {
        let before = item();
        let mut after = before.clone();
        after.slug = "hello".into();
        after.data.insert("level".into(), json!("easy"));
        after.data.remove("label");
        after.seo.insert("noindex".into(), json!(true));
        let ops = before.patch_to(&after);
        assert_eq!(ops.len(), 4);
        let mut node = before.node();
        apply_mut(&mut node, &ops).unwrap();
        assert_eq!(node, after.node());
        assert!(before.patch_to(&before).is_empty());
    }

    #[test]
    fn an_item_is_edited_as_one_node() {
        let mut item = item();
        item.seo.insert("title".into(), json!("For search"));
        let before = item.clone();
        let mut node = item.node();
        let id = item.id.clone();
        // Prop names that mean something on a page are plain fields here.
        let ops = patch(json!([
            { "op": "set", "id": id, "prop": "level", "value": 9 },
            { "op": "set", "id": id, "prop": "href", "value": "not an address" },
            { "op": "set", "id": id, "prop": "body", "value": "x".repeat(400 * 1024) },
            { "op": "set", "id": id, "prop": "$slug", "value": "hello" },
            { "op": "unset", "id": id, "prop": "$seo.title" },
            { "op": "set", "id": id, "prop": "$seo.noindex", "value": true }
        ]));
        let inverse = apply_mut(&mut node, &ops).unwrap();
        item.set_node(&node);
        assert_eq!(
            (item.slug.as_str(), &item.data["level"]),
            ("hello", &json!(9))
        );
        assert_eq!(item.seo, *json!({ "noindex": true }).as_object().unwrap());
        apply_inverse_mut(&mut node, &inverse).unwrap();
        item.set_node(&node);
        assert_eq!(item, before);
    }

    #[test]
    fn a_publication_date_that_is_to_come_is_a_plan() {
        let seo = |date: Value| json!({ PUBLISHED_AT: date }).as_object().unwrap().clone();
        let mut item = item();
        assert_eq!(item.chosen_date(), None);
        item.seo = seo(json!("2019-05-04T09:30:00Z"));
        assert!(check_seo(&item.seo).is_empty());
        assert_eq!(item.chosen_date(), Some(1_556_962_200_000));
        assert_eq!(item.planned_date(), None);
        item.seo = seo(json!(value::utc_from_ms(now_ms() + 60_000)));
        assert_eq!(item.planned_date(), None, "a clock that is a little ahead");
        item.seo = seo(json!("2999-01-01T00:00:00Z"));
        assert!(check_seo(&item.seo).is_empty());
        assert_eq!(item.planned_date(), item.chosen_date());
        for wrong in [json!("2019-05-04"), json!(1_556_962_200)] {
            let found = check_seo(&seo(wrong.clone()));
            assert_eq!(found[0].field, "$seo.published_at", "{wrong}");
        }
    }

    #[test]
    fn only_fields_of_an_item_can_change() {
        let item = item();
        let id = &item.id;
        for op in [
            json!({ "op": "set", "id": id, "prop": "$seo.color", "value": 1 }),
            json!({ "op": "set", "id": id, "prop": "$id", "value": "x" }),
            json!({ "op": "set", "id": id, "prop": "Title", "value": "x" }),
            json!({ "op": "set_style", "id": id, "prop": "color", "value": "red" }),
            json!({ "op": "set_content", "id": id, "content": "x" }),
            json!({ "op": "set_binding", "id": id, "binding": null }),
            json!({ "op": "insert", "parent": id, "index": 0, "node": { "id": "a", "kind": "text" } }),
        ] {
            let got = apply_mut(&mut item.node(), &patch(json!([op])));
            assert!(
                matches!(
                    got,
                    Err(ChangeError::InvalidProp | ChangeError::InvalidBinding(_))
                ),
                "{op}: {got:?}"
            );
        }
        let huge = Op::Set {
            id: id.clone(),
            prop: "body".into(),
            value: "x".repeat(value::MAX_TEXT + 1).into(),
        };
        assert!(apply_mut(&mut item.node(), &[huge]).is_err());
    }

    #[test]
    fn two_people_on_different_fields_do_not_meet() {
        let item = item();
        let id = &item.id;
        let theirs = patch(json!([{ "op": "set", "id": id, "prop": "label", "value": "B" }]));
        let mut now = item.node();
        apply_mut(&mut now, &theirs).unwrap();
        let log = [merge::diff(&item.node(), &now)];
        // On a page "label" and "text" are one thing. On an item they are not.
        let mine = patch(json!([{ "op": "set", "id": id, "prop": "text", "value": "C" }]));
        assert_eq!(merge::rebase(&now, &[], &log, &mine).unwrap(), mine);
        let same = patch(json!([{ "op": "set", "id": id, "prop": "label", "value": "C" }]));
        let overlaps = merge::rebase(&now, &[], &log, &same).unwrap_err();
        assert_eq!(overlaps[0].field, "label");
    }

    #[test]
    fn a_draft_may_be_incomplete_but_not_wrong() {
        let field = |key: &str, field_type, required| Field {
            id: new_id(),
            collection_id: new_id(),
            name: key.into(),
            key: key.into(),
            field_type,
            required,
            position: 0,
            help: String::new(),
            options: FieldOptions::default(),
        };
        let fields = [
            field("title", FieldType::Text, true),
            field("day", FieldType::Date, true),
        ];
        let mut item = Item {
            data: Map::new(),
            ..item()
        };
        item.validate(&fields).unwrap();
        item.data.insert("day".into(), json!("tomorrow"));
        item.data.insert("other".into(), json!(1));
        item.seo.insert("canonical".into(), json!("/about"));
        let Err(ValidationError::Item(problems)) = item.validate(&fields) else {
            panic!("accepted");
        };
        let names: Vec<_> = problems.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(names, ["other", "day", "$seo.canonical"]);
        let bad_slug = Item {
            slug: "Bad Slug".into(),
            ..Item {
                data: Map::new(),
                seo: Map::new(),
                ..item
            }
        };
        assert!(matches!(
            bad_slug.validate(&fields),
            Err(ValidationError::InvalidSlug(_))
        ));
    }
}
