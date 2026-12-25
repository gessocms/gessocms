//! The buttons with which visitors choose light or dark colours, and the
//! script behind them. Only a site that offers the choice has either.

use crate::dark::Mode;
use crate::escape::escape_attr_into;
use crate::model::RenderSite;
use crate::shell::SiteShell;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

/// What the script of [`script_path`] holds.
pub const MODES_SCRIPT: &str = include_str!("modes.js");

/// Where a site has the script, by its content. `None` when it needs none.
#[must_use]
pub fn modes_script(shell: &SiteShell) -> Option<&'static str> {
    static PATH: LazyLock<String> = LazyLock::new(|| {
        let mut path = String::from("/media/gesso/modes-");
        for b in &Sha256::digest(MODES_SCRIPT)[..16] {
            let _ = write!(path, "{b:02x}");
        }
        path + ".js"
    });
    (Mode::of(shell) == Some(Mode::Choice)).then_some(&PATH)
}

/// Words of the buttons, by language.
#[derive(Debug, Clone, Deserialize)]
struct Words {
    /// What the buttons are for.
    colours: String,
    device: String,
    light: String,
    dark: String,
}

fn words(lang: &str) -> &'static Words {
    static ALL: LazyLock<BTreeMap<String, Words>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("modes-words.json")).expect("words by language")
    });
    let lang = lang.to_ascii_lowercase().replace('_', "-");
    let old_chinese = ["hant", "tw", "hk", "mo"];
    let key = match lang.split('-').next().unwrap_or_default() {
        "zh" if lang.split('-').any(|part| old_chinese.contains(&part)) => "zh-hant",
        "nb" | "nn" => "no",
        primary => primary,
    };
    ALL.get(key).unwrap_or_else(|| &ALL["en"])
}

const SUN: &str = "<circle cx=\"12\" cy=\"12\" r=\"4\"/><path d=\"M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4\"/>";
const MOON: &str = "<path d=\"M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5z\"/>";
const DEVICE: &str =
    "<rect x=\"3\" y=\"4\" width=\"18\" height=\"12\" rx=\"2\"/><path d=\"M8 20h8M12 16v4\"/>";

/// Out of sight until the script is there: without it they would do nothing.
pub(crate) fn write_modes(out: &mut String, site: &RenderSite, class: &str) {
    if modes_script(&site.shell).is_none() {
        return;
    }
    let words = words(&site.lang);
    let _ = write!(out, "<div class=\"{class}\" role=\"group\" aria-label=\"");
    escape_attr_into(&words.colours, out);
    out.push_str("\" hidden>");
    for (value, says, drawing) in [
        ("", &words.device, DEVICE),
        ("light", &words.light, SUN),
        ("dark", &words.dark, MOON),
    ] {
        let _ = write!(
            out,
            "<button type=\"button\" value=\"{value}\" aria-label=\""
        );
        escape_attr_into(says, out);
        out.push_str("\" title=\"");
        escape_attr_into(says, out);
        let pressed = value.is_empty();
        let _ = write!(out, "\" aria-pressed=\"{pressed}\"><svg viewBox=\"0 0 24 24\" width=\"18\" height=\"18\" aria-hidden=\"true\">{drawing}</svg></button>");
    }
    out.push_str("</div>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_page, RenderNode, RenderNodeKind, RenderOptions, RenderPage, SiteTheme};
    use serde_json::json;

    fn page(dark: &str) -> String {
        let tree = RenderNode::new("m", RenderNodeKind::Modes);
        let mut site = RenderSite::single(RenderPage::new("p", "p", "P", tree));
        site.lang = "pt-BR".into();
        site.shell.theme = Some(SiteTheme::default());
        site.shell.design = serde_json::from_value(json!({ "dark": dark })).unwrap();
        let page = render_page(&site, &site.pages[0], &RenderOptions::default());
        page.unwrap().html
    }

    #[test]
    fn the_choice_is_there_only_when_the_site_offers_it() {
        let html = page("choice");
        assert!(html.contains("<script src=\"/media/gesso/modes-"), "{html}");
        assert!(html.contains("aria-label=\"Escuro\""), "{html}");
        assert!(html.contains("gesso-modes\" role=\"group\""), "{html}");
        let html = page("device");
        assert!(
            !html.contains("<script") && !html.contains("<button"),
            "{html}"
        );
    }

    #[test]
    fn every_language_of_the_other_words_is_there() {
        for lang in [
            "ar", "ca", "cs", "da", "de", "el", "es", "fi", "fr", "he", "hi", "hu", "id", "it",
            "ja", "ko", "nl", "nb", "pl", "pt-BR", "ro", "ru", "sv", "tr", "uk", "vi", "zh",
            "zh-TW",
        ] {
            assert!(crate::phrases::of(lang).is_some());
            assert_ne!(words(lang).dark, "Dark", "{lang}");
        }
        assert_eq!(words("eu").dark, "Dark");
        assert_ne!(words("zh-TW").colours, words("zh-CN").colours);
    }
}
