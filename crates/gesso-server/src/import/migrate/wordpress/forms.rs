//! Forms of the well-known plugins as forms of ours: Contact Form 7, WPForms,
//! Gravity Forms and the ones that page builders bring. What people have sent
//! through them stays behind.

use super::builders::text_at;
use super::shortcodes;
use super::RawPost;
use crate::forms::fields::{Field, Kind, MAX_FIELDS, MAX_SELECT_OPTIONS};
use crate::import::migrate::bundle::BundleForm;
use crate::import::migrate::markup;
use serde_json::Value;
use std::collections::BTreeMap;

/// A site has at most this many.
const MAX_FORMS: usize = 100;

/// Every form of the export, by the tool that made it and its id there.
#[derive(Default)]
pub struct Forms {
    list: Vec<BundleForm>,
    by_id: BTreeMap<(Tool, String), usize>,
    /// Forms that could not be read, by the name of their plugin.
    pub unread: BTreeMap<&'static str, usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    ContactForm7,
    WpForms,
    Gravity,
}

impl Forms {
    pub fn read(posts: &[RawPost], gravity: &[Value]) -> Self {
        let mut forms = Self::default();
        for post in posts {
            let (tool, fields, name) = match post.kind.as_str() {
                "wpcf7_contact_form" => {
                    let form = post.meta("_form").unwrap_or(&post.content);
                    (Tool::ContactForm7, contact_form_7(form), "Contact Form 7")
                }
                "wpforms" => {
                    let form = serde_json::from_str(&post.content).unwrap_or_default();
                    (Tool::WpForms, wpforms(&form), "WPForms")
                }
                _ => continue,
            };
            let title = markup::plain(&post.title);
            let ids = [post.id.to_string(), title.clone(), post.name.clone()];
            // Its shortcode has a part of this as the id.
            let hash = post.meta("_hash").and_then(|h| h.get(..7)).unwrap_or("");
            let key = forms.add(&title, fields);
            if key.is_none() {
                *forms.unread.entry(name).or_default() += 1;
                continue;
            }
            let at = forms.list.len() - 1;
            for id in ids.into_iter().chain([hash.to_owned()]) {
                if !id.is_empty() {
                    forms.by_id.entry((tool, id)).or_insert(at);
                }
            }
        }
        for form in gravity {
            let title = markup::plain(text_at(form, &["title"]));
            let id = match &form["id"] {
                Value::Number(n) => n.to_string(),
                other => other.as_str().unwrap_or("").to_owned(),
            };
            match forms.add(&title, gravity_fields(form)) {
                Some(_) => {
                    let at = forms.list.len() - 1;
                    forms.by_id.entry((Tool::Gravity, id)).or_insert(at);
                    forms.by_id.entry((Tool::Gravity, title)).or_insert(at);
                }
                None => *forms.unread.entry("Gravity Forms").or_default() += 1,
            }
        }
        forms
    }

    /// The name of a new form. `None` when nothing can be asked with it.
    pub fn add(&mut self, title: &str, fields: Vec<Field>) -> Option<String> {
        let mut fields: Vec<Field> = fields.into_iter().filter_map(settled).collect();
        fields.truncate(MAX_FIELDS);
        if fields.is_empty() || self.list.len() >= MAX_FORMS {
            return None;
        }
        let title: String = match title.trim() {
            "" => "Contact".into(),
            title => title.chars().take(100).collect(),
        };
        // The same form on every page is one form.
        let same = |f: &&BundleForm| f.title == title && f.fields == fields && f.is_drawn;
        if let Some(known) = self.list.iter().find(same) {
            return Some(known.key.clone());
        }
        let key = format!("form-{}", self.list.len() + 1);
        self.list.push(BundleForm {
            key: key.clone(),
            title,
            fields,
            uses: 0,
            is_drawn: false,
        });
        Some(key)
    }

    /// A form that is drawn on a page.
    pub fn draw(&mut self, title: &str, fields: Vec<Field>) -> Option<String> {
        let before = self.list.len();
        let key = self.add(title, fields)?;
        if self.list.len() > before {
            self.list[before].is_drawn = true;
        }
        self.used(&key);
        Some(key)
    }

    fn used(&mut self, key: &str) {
        if let Some(form) = self.list.iter_mut().find(|f| f.key == key) {
            form.uses += 1;
        }
    }

    pub fn find(&mut self, tool: Tool, ids: &[&str]) -> Option<String> {
        let known = |id: &&str| self.by_id.get(&(tool, (*id).trim().to_owned())).copied();
        let at = ids.iter().find_map(known)?;
        let key = self.list[at].key.clone();
        self.used(&key);
        Some(key)
    }

    /// The form behind a shortcode such as `[contact-form-7 id="12"]`.
    pub fn of_code(&mut self, name: &str, id: Option<&str>, title: Option<&str>) -> Option<String> {
        let tool = tool_of(name)?;
        let ids: Vec<&str> = id.into_iter().chain(title).collect();
        self.find(tool, &ids)
    }

    /// What the forms ask, for comparing a page with the old one.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.list.iter().flat_map(|form| {
            let asked = form.fields.iter();
            let asked = asked.flat_map(|f| f.options.iter().chain([&f.label]));
            asked.chain([&form.title]).map(String::as_str)
        })
    }

    pub fn finish(self) -> Vec<BundleForm> {
        self.list
    }
}

pub fn tool_of(shortcode: &str) -> Option<Tool> {
    Some(match shortcode {
        "contact-form-7" | "contact-form" => Tool::ContactForm7,
        "wpforms" => Tool::WpForms,
        "gravityform" | "gravityforms" => Tool::Gravity,
        _ => return None,
    })
}

pub fn field(label: &str, kind: Kind, required: bool, options: Vec<String>) -> Field {
    Field {
        label: label.to_owned(),
        kind,
        required,
        options,
    }
}

/// The kind of field that a tool calls `name`. `None` for what asks nothing,
/// and for files, which forms here do not take.
pub fn kind_of(name: &str) -> Option<Kind> {
    Some(match name {
        "email" => Kind::Email,
        "tel" | "phone" => Kind::Tel,
        "url" | "website" => Kind::Url,
        "number" | "range" | "number-slider" => Kind::Number,
        "textarea" | "quiz-textarea" => Kind::Textarea,
        "select" | "radio" | "multiselect" | "option" => Kind::Select,
        "checkbox" => Kind::Checkbox,
        "acceptance" | "consent" | "gdpr-checkbox" => Kind::Checkbox,
        "submit" | "file" | "file-upload" | "fileupload" | "post_image" | "upload" | "hidden"
        | "html" | "step" | "honeypot" | "recaptcha" | "recaptcha_v3" | "captcha" | "quiz"
        | "divider" | "pagebreak" | "page" | "section" | "password" | "payment-single"
        | "response" | "count" | "signature" => return None,
        _ => Kind::Text,
    })
}

/// A field that every form here takes.
fn settled(mut field: Field) -> Option<Field> {
    let label = markup::plain(&field.label);
    let label: String = label
        .trim_end_matches([':', '*', ' '])
        .chars()
        .take(80)
        .collect();
    field.label = label.trim().to_owned();
    let mut options = Vec::new();
    for option in std::mem::take(&mut field.options) {
        let option: String = markup::plain(&option).chars().take(80).collect();
        let option = option.trim().to_owned();
        if !option.is_empty() && !options.contains(&option) && options.len() < MAX_SELECT_OPTIONS {
            options.push(option);
        }
    }
    match (field.kind, options.len()) {
        // One box to tick, and several to choose from.
        (Kind::Checkbox, 0..=1) => {
            if let Some(only) = options.pop().filter(|_| field.label.is_empty()) {
                field.label = only;
            }
        }
        (Kind::Checkbox | Kind::Select, 2..) => {
            field.kind = Kind::Select;
            field.options = options;
        }
        (Kind::Select, _) => field.kind = Kind::Text,
        _ => {}
    }
    field.validate_definition().is_ok().then_some(field)
}

/// `<label> Your name [text* your-name] </label> [submit "Send"]`
fn contact_form_7(template: &str) -> Vec<Field> {
    let mut out: Vec<Field> = Vec::new();
    let mut from = 0;
    let mut at = 0;
    // After it nothing is a tag, and each opening would be looked at in vain.
    let last = template.rfind(']').unwrap_or(0);
    while let Some(open) = template[at..].find('[').map(|i| at + i) {
        if open > last {
            break;
        }
        // The star of a required field is no part of a shortcode's name.
        let tail = &template[open + 1..];
        let len = tail
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            .count();
        let name = &tail[..len];
        let is_required = tail[len..].starts_with('*');
        let rest = &tail[len + usize::from(is_required)..];
        let Some(end) = closing(rest).filter(|_| len > 0) else {
            at = open + 1;
            continue;
        };
        let words = quoted(&rest[..end]);
        let own = rest[..end].split_whitespace().next().unwrap_or("");
        let before = markup::plain(&template[from..open]);
        let mut label = before.lines().last().unwrap_or("").trim().to_owned();
        at = open + 1 + len + usize::from(is_required) + end + 1;
        let kind = kind_of(name);
        if name == "acceptance" {
            let close = "[/acceptance]";
            if let Some(n) = template[at..].find(close) {
                label = markup::plain(&template[at..at + n]);
                at += n + close.len();
            }
        }
        from = at;
        let Some(kind) = kind else { continue };
        if label.is_empty() {
            let has_words = !words.is_empty() && kind != Kind::Select && kind != Kind::Checkbox;
            label = match has_words {
                true => words[0].clone(),
                false => crate::import::migrate::build::label(own.trim_start_matches("your-")),
            };
        }
        let options = match kind {
            Kind::Select | Kind::Checkbox => words,
            _ => Vec::new(),
        };
        // `acceptance` only has to be ticked, unless it says otherwise.
        let is_required =
            is_required || (name == "acceptance" && !rest[..end].contains("optional"));
        out.push(field(&label, kind, is_required, options));
        if out.len() >= MAX_FIELDS {
            break;
        }
    }
    out
}

/// Where the tag ends, past brackets in quotes.
fn closing(rest: &str) -> Option<usize> {
    let mut quote = None;
    for (i, b) in rest.bytes().enumerate().take(16 * 1024) {
        match (quote, b) {
            (None, b']') => return Some(i),
            (None, b'"' | b'\'') => quote = Some(b),
            (Some(q), b) if q == b => quote = None,
            _ => {}
        }
    }
    None
}

fn quoted(text: &str) -> Vec<String> {
    let mut parts = text.split('"');
    parts.next();
    let mut out = Vec::new();
    while let (Some(inside), Some(_)) = (parts.next(), parts.next()) {
        out.push(inside.split('|').next().unwrap_or("").to_owned());
    }
    out
}

fn list_of(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(list) => list.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    }
}

pub fn is_on(value: &Value) -> bool {
    matches!(value, Value::Bool(true))
        || value.as_i64() == Some(1)
        || matches!(value.as_str(), Some("1" | "true" | "yes" | "on"))
}

fn wpforms(form: &Value) -> Vec<Field> {
    let mut out = Vec::new();
    for f in list_of(&form["fields"]).into_iter().take(200) {
        let Some(kind) = kind_of(text_at(f, &["type"])) else {
            continue;
        };
        let choices = list_of(&f["choices"]).into_iter();
        let choices = choices.map(|c| text_at(c, &["label"]).to_owned()).collect();
        let options = match kind {
            Kind::Select | Kind::Checkbox => choices,
            _ => Vec::new(),
        };
        out.push(field(
            text_at(f, &["label"]),
            kind,
            is_on(&f["required"]),
            options,
        ));
    }
    out
}

fn gravity_fields(form: &Value) -> Vec<Field> {
    let mut out = Vec::new();
    for f in list_of(&form["fields"]).into_iter().take(200) {
        let kind = text_at(f, &["type"]);
        let Some(kind) = kind_of(kind) else { continue };
        let choices = list_of(&f["choices"]).into_iter();
        let choices = choices.map(|c| text_at(c, &["text"]).to_owned()).collect();
        let options = match kind {
            Kind::Select | Kind::Checkbox => choices,
            _ => Vec::new(),
        };
        out.push(field(
            text_at(f, &["label"]),
            kind,
            is_on(&f["isRequired"]),
            options,
        ));
    }
    out
}

/// The parts of an export of Gravity Forms: `{"0": {…}, "version": "2.8"}`.
pub fn gravity_export(value: Value) -> Vec<Value> {
    let Value::Object(map) = value else {
        return Vec::new();
    };
    if !map.contains_key("version") {
        return Vec::new();
    }
    map.into_values()
        .filter(|form| form["fields"].is_array() && form["title"].is_string())
        .take(MAX_FORMS)
        .collect()
}

/// The form a shortcode shows, by its name and attributes.
pub fn of_shortcode(source: &str, forms: &mut Forms) -> Option<String> {
    let code = shortcodes::parse(source.trim_start())?;
    let id = code.attr(&["id", ""]);
    let title = code.attr(&["title", "name"]);
    forms.of_code(code.name, id, title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_of_contact_form_7_becomes_fields() {
        let fields = contact_form_7(
            "<label> Your name (required)\n    [text* your-name autocomplete:name] </label>\n\n\
             <label> Your email\n    [email* your-email] </label>\n\
             [tel your-phone placeholder \"Phone number\"]\n\
             <p>Which shop?</p> [select shop \"Austin\" \"Dallas|dallas@example.com\"]\n\
             [checkbox topics \"Bread\" \"Cake\"]\n[file cv]\n\
             <label> Message [textarea your-message] </label>\n\
             [acceptance ok] I agree to the <a href=\"/privacy\">rules</a>. [/acceptance]\n\
             [submit \"Send [now]\"] [quiz",
        );
        let forms = fields.into_iter().filter_map(settled);
        let told: Vec<String> = forms
            .map(|f| {
                format!(
                    "{} {:?} {} {}",
                    f.label,
                    f.kind,
                    f.required,
                    f.options.join("/")
                )
            })
            .collect();
        assert_eq!(
            told,
            [
                "Your name (required) Text true ",
                "Your email Email true ",
                "Phone number Tel false ",
                "Which shop? Select false Austin/Dallas",
                "Topics Select false Bread/Cake",
                "Message Textarea false ",
                "I agree to the rules. Checkbox true ",
            ]
        );
    }

    #[test]
    fn hostile_templates_stay_cheap() {
        for text in [
            "[".repeat(200_000),
            "[text* \"".repeat(20_000),
            "[a \"]".repeat(20_000),
        ] {
            assert!(contact_form_7(&text).len() <= MAX_FIELDS);
        }
    }
}
