//! What a node shows from a collection, and which items a list shows.
//!
//! [`Binding::validate`] checks the form alone. [`Schema`] checks it against
//! the collections of the site, and says in plain words what is wrong.

use super::id::{validate_field_key, validate_slug};
use super::{Collection, Field, FieldType, ValidationError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Most items one collection list can show.
pub const MAX_LIST_ITEMS: u32 = 1000;
pub const MAX_PER_PAGE: u32 = 200;
pub const MAX_SORT: usize = 3;
pub const MAX_FILTERS: usize = 5;
const MAX_FILTER_VALUE: usize = 256;
const MAX_EMPTY_TEXT: usize = 500;

/// A filter value that stands for the current item.
pub const CURRENT: &str = "$current";
/// Values every item has besides its fields.
pub const SYSTEM: &[&str] = &[
    "$author",
    "$index",
    "$published_at",
    "$slug",
    "$title",
    "$updated_at",
    "$url",
];
/// What a list can also sort by: the order items were put in by hand.
pub const POSITION: &str = "$position";
/// Parts of a node that take a value of their own. `shown` is the whole node:
/// it is left out while that field is empty.
pub const BOUND_PROPS: &[&str] = &["alt", "datetime", "href", "label", "shown", "src"];

/// What a node shows from a collection, resolved at publish time.
///
/// On a `collection-list` node it names the collection to repeat. On any other
/// node it names fields of the current item: the item of the list around it,
/// or the item an item template is showing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub collection: String,
    /// Field shown as the node's text or image. On a list, a field of the
    /// current item that holds several values, which the list then repeats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The older name of `props.href`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// Fields for the other parts of the node, by [`BOUND_PROPS`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, String>,
    /// Options of a `collection-list` node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ListConfig>,
}

/// Which items a list shows, and in which order. Unknown keys are refused, so
/// an option is never lost silently.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListConfig {
    /// Empty: the order set for the collection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sort: Vec<SortKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Items to leave out at the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    /// An item has to match all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filter: Vec<Filter>,
    /// Spread the list over pages of this many items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
    /// Shown when nothing matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<String>,
    /// While nothing matches and there is no text for it, visitors do not see
    /// the section around the list either.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_empty: bool,
    /// On the page of an item: what stands next to that item in this order,
    /// without the item itself. Those behind it come first, and where they
    /// end, those in front of it. So a new item changes only the pages of its
    /// neighbours, not those of all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub near: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SortKey {
    pub field: String,
    #[serde(default)]
    pub dir: Dir,
}

impl SortKey {
    pub fn asc(field: &str) -> Self {
        Self {
            field: field.into(),
            dir: Dir::Asc,
        }
    }

    pub fn desc(field: &str) -> Self {
        Self {
            field: field.into(),
            dir: Dir::Desc,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub field: String,
    pub op: FilterOp,
    /// Text, a number, true or false, or [`CURRENT`].
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub value: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterOp {
    Eq,
    Ne,
    Contains,
    Gt,
    Gte,
    Lt,
    Lte,
    Empty,
    NotEmpty,
}

impl FilterOp {
    pub fn takes_value(self) -> bool {
        !matches!(self, Self::Empty | Self::NotEmpty)
    }

    fn orders(self) -> bool {
        matches!(self, Self::Gt | Self::Gte | Self::Lt | Self::Lte)
    }
}

/// A place a value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source<'a> {
    /// `$url`, `$title`, …
    System(&'a str),
    Field(&'a str),
    /// A field, or a system value, of the item a reference points at. For a
    /// repeater it is a field of the current row.
    Hop(&'a str, &'a str),
}

impl<'a> Source<'a> {
    pub fn parse(raw: &'a str) -> Option<Self> {
        let system = |s: &str| SYSTEM.contains(&s);
        let key = |s: &str| validate_field_key(s).is_ok();
        match raw.split_once('.') {
            Some((field, sub)) if key(field) && (key(sub) || (system(sub) && sub != "$index")) => {
                Some(Self::Hop(field, sub))
            }
            None if system(raw) => Some(Self::System(raw)),
            None if key(raw) => Some(Self::Field(raw)),
            _ => None,
        }
    }

    /// The field of the item itself that it reads.
    pub fn key(self) -> Option<&'a str> {
        match self {
            Self::Field(key) | Self::Hop(key, _) => Some(key),
            Self::System(_) => None,
        }
    }
}

pub(super) fn check_sort(sort: &[SortKey]) -> Result<(), ValidationError> {
    if sort.len() > MAX_SORT {
        return Err(ValidationError::Binding("sort by up to 3 fields"));
    }
    for key in sort {
        if key.field != POSITION
            && !matches!(
                Source::parse(&key.field),
                Some(Source::Field(_) | Source::System(_))
            )
        {
            return Err(ValidationError::Binding("a sort field is not valid"));
        }
        if matches!(key.field.as_str(), "$index" | "$url") {
            return Err(ValidationError::Binding("items cannot be sorted by this"));
        }
    }
    Ok(())
}

impl Binding {
    pub fn validate(&self) -> Result<(), ValidationError> {
        let bad = |why| Err(ValidationError::Binding(why));
        validate_slug(&self.collection, false)?;
        for source in self
            .field
            .iter()
            .chain(&self.href)
            .chain(self.props.values())
        {
            if Source::parse(source).is_none() {
                return bad("a field name is not valid");
            }
        }
        if self
            .props
            .keys()
            .any(|p| !BOUND_PROPS.contains(&p.as_str()))
        {
            return bad("only href, src, alt, label and datetime can be bound");
        }
        if self.href.is_some() && self.props.contains_key("href") {
            return bad("the address is bound twice");
        }
        self.list.as_ref().map_or(Ok(()), ListConfig::validate)
    }

    /// The field that gives one part of the node its value.
    pub fn prop(&self, name: &str) -> Option<&str> {
        let old = self.href.as_ref().filter(|_| name == "href");
        self.props.get(name).or(old).map(String::as_str)
    }

    /// Every field the binding reads, once each and lists included.
    pub fn sources(&self) -> Vec<&str> {
        let list = self.list.as_ref();
        let mut out: Vec<&str> = self
            .field
            .iter()
            .chain(&self.href)
            .chain(self.props.values())
            .chain(
                list.into_iter()
                    .flat_map(|l| l.sort.iter().map(|s| &s.field)),
            )
            .chain(
                list.into_iter()
                    .flat_map(|l| l.filter.iter().map(|f| &f.field)),
            )
            .map(String::as_str)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Give a renamed field its new name wherever this binding reads it from
    /// `collection`. `refs` are the fields of the bound collection that point
    /// into `collection`. True when something changed.
    pub fn rename_field(&mut self, collection: &str, refs: &[&str], from: &str, to: &str) -> bool {
        let own = self.collection == collection;
        let fix = |raw: &mut String| {
            let next = match Source::parse(raw) {
                Some(Source::Field(key)) if own && key == from => to.to_owned(),
                Some(Source::Hop(key, sub)) => {
                    let first = if own && key == from { to } else { key };
                    let last = if refs.contains(&key) && sub == from {
                        to
                    } else {
                        sub
                    };
                    format!("{first}.{last}")
                }
                _ => return false,
            };
            let changed = next != *raw;
            *raw = next;
            changed
        };
        let list = self.list.iter_mut().flat_map(|l| {
            let sort = l.sort.iter_mut().map(|s| &mut s.field);
            sort.chain(l.filter.iter_mut().map(|f| &mut f.field))
        });
        self.field
            .iter_mut()
            .chain(&mut self.href)
            .chain(self.props.values_mut())
            .chain(list)
            .filter_map(|raw| fix(raw).then_some(()))
            .count()
            > 0
    }

    /// Bytes counted against page and patch size limits.
    pub fn weight(&self) -> usize {
        let len = |s: &Option<String>| s.as_ref().map_or(0, String::len);
        let props = self.props.iter().map(|(k, v)| k.len() + v.len());
        let list = self.list.as_ref().map_or(0, |l| {
            let sort = l.sort.iter().map(|s| s.field.len() + 4);
            let filter = l
                .filter
                .iter()
                .map(|f| f.field.len() + 8 + text_len(&f.value));
            sort.sum::<usize>() + filter.sum::<usize>() + len(&l.empty) + 8
        });
        self.collection.len() + len(&self.field) + len(&self.href) + props.sum::<usize>() + list + 8
    }
}

fn text_len(value: &Value) -> usize {
    value.as_str().map_or(8, str::len)
}

impl ListConfig {
    fn validate(&self) -> Result<(), ValidationError> {
        let within = |n: Option<u32>, max: u32| n.is_none_or(|n| (1..=max).contains(&n));
        if !within(self.limit, MAX_LIST_ITEMS) {
            return Err(ValidationError::OutOfRange("limit"));
        }
        if !within(self.per_page, MAX_PER_PAGE) {
            return Err(ValidationError::OutOfRange("per_page"));
        }
        if self.offset.is_some_and(|n| n > 100_000) {
            return Err(ValidationError::OutOfRange("offset"));
        }
        if self
            .empty
            .as_ref()
            .is_some_and(|s| s.len() > MAX_EMPTY_TEXT)
        {
            return Err(ValidationError::TooLong("empty"));
        }
        if self.near && (self.per_page.is_some() || self.offset.is_some()) {
            return Err(ValidationError::Binding(
                "a list of the items next to one has no pages and leaves none out",
            ));
        }
        check_sort(&self.sort)?;
        if self.filter.len() > MAX_FILTERS {
            return Err(ValidationError::Binding("use up to 5 filters"));
        }
        for f in &self.filter {
            if Source::parse(&f.field).is_none() || matches!(f.field.as_str(), "$index" | "$url") {
                return Err(ValidationError::Binding("a filter field is not valid"));
            }
            let fits = match &f.value {
                Value::Null => !f.op.takes_value(),
                Value::String(s) => f.op.takes_value() && s.len() <= MAX_FILTER_VALUE,
                Value::Number(_) | Value::Bool(_) => f.op.takes_value(),
                _ => false,
            };
            if !fits {
                return Err(ValidationError::Binding(if f.op.takes_value() {
                    "a filter needs a value: text, a number, or true or false"
                } else {
                    "this filter takes no value"
                }));
            }
        }
        Ok(())
    }
}

/// The collections of a site with their fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Schema {
    pub collections: Vec<Shape>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    pub collection: Collection,
    pub fields: Vec<Field>,
}

impl Shape {
    pub fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == key)
    }
}

/// What a [`Source`] yields.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Of(FieldType),
    /// `$url` and `$slug`, `$title`, `$author`.
    Url,
    Text,
    Moment,
    Count,
}

impl Kind {
    fn system(name: &str) -> Self {
        match name {
            "$url" => Self::Url,
            "$published_at" | "$updated_at" => Self::Moment,
            "$index" => Self::Count,
            _ => Self::Text,
        }
    }
}

impl Schema {
    pub fn get(&self, slug: &str) -> Option<&Shape> {
        self.collections.iter().find(|s| s.collection.slug == slug)
    }

    /// Whether `binding` on a node of this kind makes sense. `template` is the
    /// collection of the item template the node is on. The error is a sentence
    /// for the person who made the change.
    pub fn check(
        &self,
        kind: &str,
        binding: &Binding,
        template: Option<&str>,
    ) -> Result<(), String> {
        let shape = self
            .get(&binding.collection)
            .ok_or_else(|| format!("There is no collection \"{}\".", binding.collection))?;
        let is_list = kind == "collection-list";
        if let Some(raw) = &binding.field {
            let (kind, name) = self.kind_of(shape, raw)?;
            let several = matches!(
                kind,
                Kind::Of(FieldType::MultiRef | FieldType::Repeater | FieldType::Gallery)
            );
            if is_list && !several {
                return Err(format!(
                    "\"{name}\" does not hold several values to repeat."
                ));
            }
            if !is_list && matches!(kind, Kind::Of(ty) if !ty.binds()) {
                return Err(format!("\"{name}\" cannot be shown here."));
            }
        }
        if !is_list && binding.list.is_some() {
            return Err("Only a collection list can sort, filter or limit items.".into());
        }
        for part in BOUND_PROPS {
            let Some(raw) = binding.prop(part) else {
                continue;
            };
            if is_list {
                return Err("A collection list has no address or image of its own.".into());
            }
            let (kind, name) = self.kind_of(shape, raw)?;
            use FieldType as T;
            let (fits, what) = match *part {
                "href" => (
                    matches!(
                        kind,
                        Kind::Url
                            | Kind::Of(
                                T::Url | T::Email | T::Text | T::File | T::Image | T::Reference
                            )
                    ),
                    "an address",
                ),
                "src" => (
                    matches!(kind, Kind::Of(T::Image | T::Gallery | T::File | T::Url)),
                    "an image",
                ),
                "datetime" => (
                    matches!(kind, Kind::Moment | Kind::Of(T::Date | T::DateTime)),
                    "a date",
                ),
                // Whatever it holds, it can be empty.
                "shown" => (true, ""),
                _ => (
                    !matches!(kind, Kind::Of(ty) if !ty.binds() || ty == T::RichText),
                    "text",
                ),
            };
            if !fits {
                return Err(format!("\"{name}\" cannot be used as {what}."));
            }
        }
        if let Some(list) = &binding.list {
            self.check_list(shape, list, template)?;
        }
        Ok(())
    }

    fn check_list(
        &self,
        shape: &Shape,
        list: &ListConfig,
        template: Option<&str>,
    ) -> Result<(), String> {
        for key in list.sort.iter().filter(|k| k.field != POSITION) {
            let (kind, name) = self.kind_of(shape, &key.field)?;
            if matches!(kind, Kind::Of(ty) if !ty.sorts()) {
                return Err(format!("Items cannot be sorted by \"{name}\"."));
            }
        }
        for f in &list.filter {
            self.check_filter(shape, f, template)?;
        }
        Ok(())
    }

    fn check_filter(
        &self,
        shape: &Shape,
        f: &Filter,
        template: Option<&str>,
    ) -> Result<(), String> {
        use FieldType as T;
        let (kind, name) = self.kind_of(shape, &f.field)?;
        if matches!(kind, Kind::Of(ty) if !ty.filters()) {
            return Err(format!("Items cannot be filtered by \"{name}\"."));
        }
        if !f.op.takes_value() {
            return Ok(());
        }
        if f.value.as_str() == Some(CURRENT) {
            let Some(template) = template else {
                return Err("Only an item template has a current item to compare with.".into());
            };
            let target = match Source::parse(&f.field) {
                Some(Source::System("$slug")) => Some(shape.collection.slug.as_str()),
                Some(Source::Field(key)) => shape
                    .field(key)
                    .filter(|f| f.field_type.refers())
                    .and_then(|f| f.options.collection.as_deref()),
                _ => None,
            };
            if target != Some(template) {
                return Err(format!(
                    "\"{name}\" does not point at the item this template shows."
                ));
            }
            return if f.op.orders() {
                Err(format!("\"{name}\" cannot be compared by size."))
            } else {
                Ok(())
            };
        }
        if f.op.orders()
            && !matches!(
                kind,
                Kind::Moment | Kind::Of(T::Number | T::Date | T::DateTime)
            )
        {
            return Err(format!("\"{name}\" cannot be compared by size."));
        }
        let text = f.value.as_str();
        let choices = match Source::parse(&f.field) {
            Some(Source::Field(key)) => shape.field(key).filter(|f| f.field_type == T::Select),
            _ => None,
        };
        let fits = match kind {
            _ if f.op == FilterOp::Contains => match (kind, choices) {
                (_, Some(field)) => choice(field, text),
                (Kind::Of(T::Number | T::Bool), _) => {
                    return Err(format!("\"{name}\" has no text to search in."));
                }
                _ => text.is_some(),
            },
            Kind::Of(T::Number) | Kind::Count => f.value.is_number(),
            Kind::Of(T::Bool) => f.value.is_boolean(),
            Kind::Moment | Kind::Of(T::Date | T::DateTime) => {
                text.is_some_and(|s| super::value::is_date(s) || super::value::to_utc(s).is_some())
            }
            Kind::Of(T::Select) => choices.is_none_or(|field| choice(field, text)),
            _ => text.is_some(),
        };
        if fits {
            Ok(())
        } else {
            Err(format!("\"{name}\" cannot have the value {}.", f.value))
        }
    }

    /// Type and name of what `raw` reads from an item of `shape`.
    fn kind_of<'a>(&'a self, shape: &'a Shape, raw: &'a str) -> Result<(Kind, &'a str), String> {
        let missing = |shape: &Shape, key: &str| {
            format!("\"{}\" has no field \"{key}\".", shape.collection.name)
        };
        let find = |shape: &'a Shape, key: &str| {
            let field = shape.field(key).ok_or_else(|| missing(shape, key))?;
            Ok::<_, String>((Kind::Of(field.field_type), field.name.as_str()))
        };
        match Source::parse(raw) {
            Some(Source::System(name)) => Ok((Kind::system(name), raw)),
            Some(Source::Field(key)) => find(shape, key),
            Some(Source::Hop(key, sub)) => {
                let field = shape.field(key).ok_or_else(|| missing(shape, key))?;
                if field.field_type == FieldType::Repeater {
                    let sub = field.options.fields.iter().find(|f| f.key == sub);
                    let sub = sub.ok_or_else(|| {
                        format!(
                            "\"{}\" has no field \"{}\".",
                            field.name,
                            &raw[key.len() + 1..]
                        )
                    })?;
                    return Ok((Kind::Of(sub.field_type), &sub.name));
                }
                if !field.field_type.refers() {
                    return Err(format!(
                        "\"{}\" does not point at another item.",
                        field.name
                    ));
                }
                if sub.starts_with('$') {
                    return Ok((Kind::system(sub), raw));
                }
                match &field.options.collection {
                    Some(slug) => {
                        let target = self
                            .get(slug)
                            .ok_or_else(|| format!("There is no collection \"{slug}\"."))?;
                        find(target, sub)
                    }
                    // A reference made before fields named their collection.
                    None => Ok((Kind::Text, raw)),
                }
            }
            None => Err(format!("\"{raw}\" is not a field.")),
        }
    }
}

fn choice(field: &Field, value: Option<&str>) -> bool {
    value.is_some_and(|v| field.options.options.iter().any(|c| c.value == v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::new_id;
    use serde_json::json;

    fn shape(slug: &str, fields: &[(&str, FieldType, Value)]) -> Shape {
        Shape {
            collection: Collection {
                id: new_id(),
                site_id: new_id(),
                name: slug.into(),
                slug: slug.into(),
                ..Collection::default()
            },
            fields: fields
                .iter()
                .map(|(key, field_type, options)| Field {
                    id: new_id(),
                    collection_id: new_id(),
                    name: (*key).into(),
                    key: (*key).into(),
                    field_type: *field_type,
                    required: false,
                    position: 0,
                    help: String::new(),
                    options: serde_json::from_value(options.clone()).unwrap(),
                })
                .collect(),
        }
    }

    fn schema() -> Schema {
        use FieldType as T;
        let none = || json!({});
        Schema {
            collections: vec![
                shape(
                    "posts",
                    &[
                        ("title", T::Text, none()),
                        ("body", T::RichText, none()),
                        ("cover", T::Image, none()),
                        ("views", T::Number, none()),
                        ("day", T::Date, none()),
                        ("hot", T::Bool, none()),
                        ("raw", T::Json, none()),
                        (
                            "mood",
                            T::Select,
                            json!({ "options": [{ "value": "good" }] }),
                        ),
                        ("author", T::Reference, json!({ "collection": "people" })),
                        ("tags", T::MultiRef, json!({ "collection": "tags" })),
                        (
                            "steps",
                            T::Repeater,
                            json!({ "fields": [{ "key": "what", "name": "What", "type": "text" }] }),
                        ),
                    ],
                ),
                shape(
                    "people",
                    &[("name", T::Text, none()), ("photo", T::Image, none())],
                ),
                shape("tags", &[("name", T::Text, none())]),
            ],
        }
    }

    fn check(kind: &str, binding: Value, template: Option<&str>) -> Result<(), String> {
        let b: Binding = serde_json::from_value(binding).map_err(|e| e.to_string())?;
        b.validate().map_err(|e| e.to_string())?;
        schema().check(kind, &b, template)
    }

    #[test]
    fn sources_are_fields_hops_and_system_values() {
        assert_eq!(Source::parse("title"), Some(Source::Field("title")));
        assert_eq!(Source::parse("$url"), Some(Source::System("$url")));
        assert_eq!(
            Source::parse("author.name"),
            Some(Source::Hop("author", "name"))
        );
        assert_eq!(
            Source::parse("author.$url"),
            Some(Source::Hop("author", "$url"))
        );
        for bad in [
            "", "Title", "$id", "a.b.c", "a.", ".a", "$url.a", "a.$index", "a.$x",
        ] {
            assert_eq!(Source::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_shape_stored_before_still_reads() {
        let old = json!({ "collection": "posts", "field": "title", "href": "link", "list": { "limit": 3 } });
        let b: Binding = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(b.prop("href"), Some("link"));
        assert_eq!(serde_json::to_value(&b).unwrap(), old);
    }

    #[test]
    fn good_bindings_pass() {
        for (kind, binding, template) in [
            (
                "heading",
                json!({ "collection": "posts", "field": "title" }),
                None,
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "author.name" }),
                None,
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "tags.$title" }),
                None,
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "steps.what" }),
                None,
            ),
            (
                "link",
                json!({ "collection": "posts", "field": "$title", "props": { "href": "$url" } }),
                None,
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "$published_at", "props": { "datetime": "$published_at" } }),
                None,
            ),
            (
                "image",
                json!({ "collection": "posts", "props": { "src": "author.photo", "alt": "title" } }),
                None,
            ),
            ("collection-list", json!({ "collection": "posts" }), None),
            (
                "collection-list",
                json!({ "collection": "posts", "field": "tags" }),
                Some("posts"),
            ),
            (
                "collection-list",
                json!({ "collection": "posts", "list": {
                    "sort": [{ "field": "day", "dir": "desc" }, { "field": "$position" }],
                    "limit": 100, "offset": 1, "per_page": 10, "empty": "Nothing yet", "hide_empty": true,
                    "filter": [
                        { "field": "tags", "op": "contains", "value": "$current" },
                        { "field": "views", "op": "gte", "value": 3 },
                        { "field": "day", "op": "lt", "value": "2030-01-01" },
                        { "field": "mood", "op": "eq", "value": "good" },
                        { "field": "cover", "op": "not_empty" }
                    ] } }),
                Some("tags"),
            ),
            (
                "collection-list",
                json!({ "collection": "posts", "list": { "filter": [{ "field": "$slug", "op": "ne", "value": "$current" }] } }),
                Some("posts"),
            ),
        ] {
            check(kind, binding.clone(), template).unwrap_or_else(|e| panic!("{binding}: {e}"));
        }
    }

    #[test]
    fn a_wrong_binding_says_why() {
        let filter = |f: Value| json!({ "collection": "posts", "list": { "filter": [f] } });
        for (kind, binding, template, why) in [
            (
                "text",
                json!({ "collection": "gone", "field": "title" }),
                None,
                "no collection \"gone\"",
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "gone" }),
                None,
                "has no field \"gone\"",
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "author.gone" }),
                None,
                "\"people\" has no field",
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "steps.gone" }),
                None,
                "\"steps\" has no field",
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "title.name" }),
                None,
                "does not point at another item",
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "raw" }),
                None,
                "cannot be shown",
            ),
            (
                "text",
                json!({ "collection": "posts", "field": "$nope" }),
                None,
                "field name is not valid",
            ),
            (
                "text",
                json!({ "collection": "posts", "props": { "style": "title" } }),
                None,
                "only href",
            ),
            (
                "text",
                json!({ "collection": "posts", "colour": 1 }),
                None,
                "unknown field",
            ),
            (
                "text",
                json!({ "collection": "posts", "list": { "limit": 1 } }),
                None,
                "Only a collection list",
            ),
            (
                "link",
                json!({ "collection": "posts", "href": "$url", "props": { "href": "$url" } }),
                None,
                "twice",
            ),
            (
                "link",
                json!({ "collection": "posts", "props": { "href": "body" } }),
                None,
                "as an address",
            ),
            (
                "image",
                json!({ "collection": "posts", "props": { "src": "title" } }),
                None,
                "as an image",
            ),
            (
                "text",
                json!({ "collection": "posts", "props": { "datetime": "title" } }),
                None,
                "as a date",
            ),
            (
                "collection-list",
                json!({ "collection": "posts", "field": "title" }),
                None,
                "several values",
            ),
            (
                "collection-list",
                json!({ "collection": "posts", "list": { "limit": 0 } }),
                None,
                "out of range",
            ),
            (
                "collection-list",
                json!({ "collection": "posts", "list": { "per_page": 201 } }),
                None,
                "out of range",
            ),
            (
                "collection-list",
                json!({ "collection": "posts", "list": { "sort": [{ "field": "body" }] } }),
                None,
                "cannot be sorted by \"body\"",
            ),
            (
                "collection-list",
                json!({ "collection": "posts", "list": { "sort": [{ "field": "$url" }] } }),
                None,
                "cannot be sorted by this",
            ),
            (
                "collection-list",
                filter(json!({ "field": "title", "op": "like", "value": "x" })),
                None,
                "unknown variant",
            ),
            (
                "collection-list",
                filter(json!({ "field": "title", "op": "eq" })),
                None,
                "needs a value",
            ),
            (
                "collection-list",
                filter(json!({ "field": "title", "op": "empty", "value": "x" })),
                None,
                "takes no value",
            ),
            (
                "collection-list",
                filter(json!({ "field": "title", "op": "gt", "value": "x" })),
                None,
                "by size",
            ),
            (
                "collection-list",
                filter(json!({ "field": "views", "op": "eq", "value": "3" })),
                None,
                "cannot have the value",
            ),
            (
                "collection-list",
                filter(json!({ "field": "mood", "op": "eq", "value": "bad" })),
                None,
                "cannot have the value",
            ),
            (
                "collection-list",
                filter(json!({ "field": "hot", "op": "contains", "value": "t" })),
                None,
                "no text",
            ),
            (
                "collection-list",
                filter(json!({ "field": "raw", "op": "empty" })),
                None,
                "cannot be filtered",
            ),
            (
                "collection-list",
                filter(json!({ "field": "tags", "op": "contains", "value": "$current" })),
                None,
                "Only an item template",
            ),
            (
                "collection-list",
                filter(json!({ "field": "tags", "op": "contains", "value": "$current" })),
                Some("people"),
                "does not point at the item",
            ),
        ] {
            let got = check(kind, binding.clone(), template).unwrap_err();
            assert!(got.contains(why), "{binding}: {got}");
        }
    }

    #[test]
    fn a_renamed_field_keeps_its_bindings() {
        let mut b: Binding = serde_json::from_value(json!({
            "collection": "posts", "field": "author.name", "props": { "alt": "title" },
            "list": { "sort": [{ "field": "title" }], "filter": [{ "field": "title", "op": "not_empty" }] }
        }))
        .unwrap();
        assert!(b.rename_field("posts", &[], "title", "headline"));
        assert!(b.rename_field("people", &["author"], "name", "full_name"));
        assert!(b.rename_field("posts", &[], "author", "writer"));
        assert!(!b.rename_field("tags", &["tags"], "name", "x"));
        assert_eq!(b.sources(), ["headline", "writer.full_name"]);
    }
}
