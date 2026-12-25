//! What visitors see at the address of a form, in the look, the language and
//! with the menu of the site.
//!
//! A publish writes one page with a gap in it (`.gesso-form.json`, never sent
//! itself), and each request fills it. So these pages change together with
//! the rest of the site, and only once a change is approved.

use super::fields::{Field, Kind, Problem, Problems};
use super::protect::{HONEYPOT, TURNSTILE_FIELD};
use super::ActiveForm;
use crate::http::{ApiError, AppState};
use crate::site::has_published_site;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use gesso_core::content::Site;
use gesso_render::{
    fill_slot, home_words, own_page, render_page_with, speaks, words, ExtensionRuntime, HeadAssets,
    PageMeta, RenderError, RenderOptions, RenderPage, RenderSite, SitePolicy, SiteShell, SiteTheme,
    Words,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Where the page is for the language with this folder. The main one has none.
pub(crate) fn file(folder: &str) -> String {
    match folder {
        "" => ".gesso-form.json".to_owned(),
        folder => format!(".gesso-form.{folder}.json"),
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Frame {
    site: String,
    lang: String,
    /// Address of the front page.
    #[serde(default)]
    home: String,
    csp: String,
    /// For a form with the bot check.
    csp_check: String,
    html: String,
    /// Part of a published site, so there is a way back to it.
    #[serde(skip)]
    live: bool,
}

impl Frame {
    /// `page` is [`own_page`] in the look of `site`, with its bindings filled in. Nothing here counts
    /// visitors or runs a script of the site: what people type is private.
    /// `ext` has only the blocks that can stand around the page.
    pub(crate) fn of(
        id: &str,
        site: &RenderSite,
        page: &RenderPage,
        ext: &ExtensionRuntime,
    ) -> Result<Self, RenderError> {
        let site = RenderSite {
            head_html: None,
            head: HeadAssets {
                font: site.head.font.clone(),
                ..HeadAssets::default()
            },
            ..site.emptied()
        };
        let policy = SitePolicy::for_site(&site, &[PageMeta::of(&site, page)], ext);
        Ok(Self {
            site: id.to_owned(),
            html: render_page_with(&site, page, &RenderOptions::default(), ext)?.html,
            csp: policy.served(),
            csp_check: policy.with_bot_check().served(),
            home: site.home(),
            lang: site.lang,
            live: false,
        })
    }

    /// The page of the live site, or a plain one while `site` is not online.
    pub(super) async fn load(
        state: &AppState,
        site: Site,
        (lang, folder): (&str, &str),
    ) -> Result<Self, ApiError> {
        let written = tokio::fs::read(state.public_dir.join(file(folder)))
            .await
            .ok();
        let frame = written.and_then(|body| serde_json::from_slice::<Self>(&body).ok());
        // Without a front page, the links to it would end at the sign-in page.
        let online = has_published_site(&state.public_dir);
        if let Some(frame) = frame.filter(|frame| online && frame.site == site.id) {
            return Ok(Self {
                live: true,
                ..frame
            });
        }
        let mut page = own_page();
        page.tree = page.tree.with_style_prop("font-family", "system-ui");
        let around = RenderSite {
            lang: lang.to_owned(),
            name: site.name,
            shell: SiteShell {
                theme: Some(SiteTheme::default()),
                fill: true,
                ..SiteShell::default()
            },
            ..RenderSite::single(page.clone())
        };
        Self::of(&site.id, &around, &page, &ExtensionRuntime::empty()).map_err(|e| {
            tracing::error!(error = %e, "could not write a form page");
            ApiError::internal()
        })
    }

    pub(super) fn words(&self) -> &'static Words {
        words(&self.lang)
    }

    fn send(&self, status: StatusCode, title: &str, content: &str, csp: &str) -> Response {
        let csp = HeaderValue::from_str(csp)
            .unwrap_or_else(|_| HeaderValue::from_static("default-src 'none'"));
        let headers = [
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (header::CONTENT_SECURITY_POLICY, csp),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
        ];
        let html = fill_slot(&self.html, title, content);
        (status, headers, Html(html)).into_response()
    }

    /// A page that only says something.
    fn message(&self, status: StatusCode, title: &str, text: &str) -> Response {
        let lang = if speaks(&self.lang) {
            ""
        } else {
            " lang=\"en\""
        };
        let mut content = format!(
            "<main class=\"site-form\"{lang}><h1>{}</h1><p>{}</p>",
            escape(title),
            escape(text)
        );
        if self.live {
            let home = escape(home_words(&self.lang));
            let to = escape(match self.home.as_str() {
                "" => "/",
                to => to,
            });
            let _ = write!(content, "<p><a href=\"{to}\">{home}</a></p>");
        }
        content.push_str("</main>");
        self.send(status, title, &content, &self.csp)
    }

    pub(super) fn thanks(&self) -> Response {
        let words = self.words();
        self.message(StatusCode::OK, &words.thanks, &words.received)
    }

    pub(super) fn closed(&self, status: StatusCode) -> Response {
        let words = self.words();
        self.message(status, &words.closed, &words.closed_text)
    }

    pub(super) fn failed(&self, status: StatusCode) -> Response {
        let words = self.words();
        self.message(status, &words.failed, &words.failed_text)
    }

    /// The form with what was typed. `alert` says what is wrong with all of
    /// it, `problems` with single fields.
    pub(super) fn form(
        &self,
        status: StatusCode,
        form: &ActiveForm,
        values: &BTreeMap<String, String>,
        alert: Option<&str>,
        problems: &Problems,
    ) -> Response {
        let words = self.words();
        let check = form.settings.turnstile_enabled();
        let mut out = format!(
            "<main class=\"site-form\"><h1>{}</h1>",
            escape(&form.said.0)
        );
        if let Some(alert) = alert {
            let _ = write!(out, "<p role=\"alert\">{}</p>", escape(alert));
        }
        if check {
            out.push_str(r#"<script src="https://challenges.cloudflare.com/turnstile/v0/api.js" async defer></script>"#);
        }
        let _ = write!(
            out,
            r#"<form method="post"><div class="hp" aria-hidden="true"><label>{}<input type="text" name="{HONEYPOT}" tabindex="-1" autocomplete="off"></label></div>"#,
            escape(&words.leave_blank)
        );
        let first = problems.keys().next();
        for (index, field) in form.fields.iter().enumerate() {
            let value = values.get(&format!("field{index}"));
            let value: String = value.map_or_else(String::new, |value| {
                escape(&value.chars().take(field.kind.limit()).collect::<String>())
            });
            let problem = problems.get(&index).map(|p| explain(*p, words));
            let focus = first == Some(&index);
            let field = (field, form.said.1.get(index).unwrap_or(field));
            write_field(&mut out, "", index, field, &value, problem, focus, words);
        }
        if check {
            let key = escape(form.settings.turnstile_site_key.trim());
            let _ = write!(
                out,
                r#"<div class="cf-turnstile" data-response-field-name="{TURNSTILE_FIELD}" data-sitekey="{key}"></div>"#
            );
        }
        let _ = write!(
            out,
            "<button type=\"submit\">{}</button></form></main>",
            escape(&words.send)
        );
        let csp = if check { &self.csp_check } else { &self.csp };
        self.send(status, &form.said.0, &out, csp)
    }
}

/// The fields of a form inside a page of the site. It works without a script:
/// the answer is a page of its own, with what was typed when something is
/// wrong. `None` is a form that takes no messages now.
pub(super) fn fields_of(
    form: Option<(&str, &str, &[Field])>,
    said: &[Field],
    (lang, folder): (&str, &str),
) -> String {
    let words = words(lang);
    let Some((id, title, fields)) = form else {
        return format!("<p>{}</p>", escape(&words.closed_text));
    };
    // The answer is in the language of the page.
    let asked = match folder {
        "" => String::new(),
        folder => format!("?lang={folder}"),
    };
    let mut out = format!(
        r#"<form method="post" action="/forms/{id}{asked}" aria-label="{}"><div class="hp" aria-hidden="true"><label>{}<input type="text" name="{HONEYPOT}" tabindex="-1" autocomplete="off"></label></div>"#,
        escape(title),
        escape(&words.leave_blank)
    );
    // A page can have more than one form.
    let prefix = format!("{}-", id.to_ascii_lowercase());
    for (index, field) in fields.iter().enumerate() {
        let field = (field, said.get(index).unwrap_or(field));
        write_field(&mut out, &prefix, index, field, "", None, false, words);
    }
    let _ = write!(
        out,
        "<button type=\"submit\">{}</button></form>",
        escape(&words.send)
    );
    out
}

fn explain(problem: Problem, words: &Words) -> &str {
    match problem {
        Problem::Required => &words.required,
        Problem::TooLong => &words.too_long,
        Problem::Email => &words.bad_email,
        Problem::Url => &words.bad_url,
        Problem::Tel => &words.bad_phone,
        Problem::Number => &words.bad_number,
        Problem::Choice => &words.bad_choice,
    }
}

/// `value` is escaped. `prefix` goes before the ids. The second field has the
/// words for visitors; what they choose is sent in those of the first.
#[allow(clippy::too_many_arguments)]
fn write_field(
    out: &mut String,
    prefix: &str,
    index: usize,
    (field, said): (&Field, &Field),
    value: &str,
    problem: Option<&str>,
    focus: bool,
    words: &Words,
) {
    let name = format!("field{index}");
    let id = format!("{prefix}{name}");
    let label = escape(&said.label);
    let mut attrs = format!(r#" id="{id}" name="{name}""#);
    if field.required {
        attrs.push_str(" required");
    }
    if problem.is_some() {
        let _ = write!(
            attrs,
            r#" aria-invalid="true" aria-describedby="{id}-problem""#
        );
    }
    if focus {
        attrs.push_str(" autofocus");
    }
    out.push_str("<div>");
    if field.kind == Kind::Checkbox {
        let checked = if value == "yes" { " checked" } else { "" };
        let _ = write!(
            out,
            r#"<label class="check"><input type="checkbox" value="yes"{attrs}{checked}><span>{label}</span></label>"#
        );
    } else {
        let _ = write!(out, r#"<label for="{id}">{label}"#);
        if !field.required {
            let _ = write!(out, " <small>({})</small>", escape(&words.optional));
        }
        out.push_str("</label>");
    }
    let max = field.kind.limit();
    let input = match field.kind {
        Kind::Checkbox => None,
        Kind::Textarea => {
            let _ = write!(
                out,
                r#"<textarea rows="5" maxlength="{max}"{attrs}>{value}</textarea>"#
            );
            None
        }
        Kind::Select => {
            let choose = escape(&words.choose);
            let _ = write!(out, r#"<select{attrs}><option value="">{choose}</option>"#);
            for (at, option) in field.options.iter().enumerate() {
                let option = escape(option.trim());
                let says = said.options.get(at).map(|says| escape(says.trim()));
                let says = says.as_ref().unwrap_or(&option);
                let selected = if value == option { " selected" } else { "" };
                let _ = write!(out, r#"<option value="{option}"{selected}>{says}</option>"#);
            }
            out.push_str("</select>");
            None
        }
        Kind::Text => Some(format!(r#"type="text" maxlength="{max}""#)),
        Kind::Email => Some(format!(
            r#"type="email" autocomplete="email" maxlength="{max}""#
        )),
        Kind::Tel => Some(format!(
            r#"type="tel" autocomplete="tel" maxlength="{max}""#
        )),
        Kind::Url => Some(format!(
            r#"type="url" autocomplete="url" maxlength="{max}""#
        )),
        // Whole numbers only, without a step.
        Kind::Number => Some(r#"type="number" step="any""#.to_owned()),
    };
    if let Some(input) = input {
        let _ = write!(out, r#"<input {input} value="{value}"{attrs}>"#);
    }
    if let Some(problem) = problem {
        let _ = write!(
            out,
            r#"<strong id="{id}-problem">{}</strong>"#,
            escape(problem)
        );
    }
    out.push_str("</div>");
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
