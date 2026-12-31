//! Per-form anti-spam, cap, retention, and mail settings. Site-wide mail uses
//! the mail part of the same settings.

use super::fields::valid_email;
use super::protect::{clamp_cap, origin_of, DEFAULT_MAX_SUBMISSIONS};
use crate::config::Secret;
use crate::http::wire::Fail;
use crate::http::ApiError;
use crate::secretbox::{self, CryptoError, Keyring, Purpose, Tally};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Longest retention period, ten years.
const MAX_RETENTION_DAYS: i64 = 3650;

/// Seals and opens the secret fields of one stored [`Settings`]. Values are
/// bound to the form or site they were saved for.
pub struct Secrets<'a> {
    server: Option<&'a str>,
    scope: String,
}

impl<'a> Secrets<'a> {
    pub fn form(server: Option<&'a Secret>, id: &str) -> Self {
        Self {
            server: server.and_then(Secret::expose),
            scope: format!("form:{id}"),
        }
    }

    pub fn site(server: Option<&'a Secret>, id: &str) -> Self {
        Self {
            server: server.and_then(Secret::expose),
            scope: format!("site:{id}"),
        }
    }

    fn context(&self, field: &str) -> String {
        format!("{}:{field}", self.scope)
    }

    pub fn open(&self, field: &str, stored: &str) -> Result<String, CryptoError> {
        if stored.is_empty() {
            return Ok(String::new());
        }
        let server = self.server.ok_or(CryptoError)?;
        secretbox::open(server, Purpose::Mail, &self.context(field), stored)
    }

    fn seal(&self, field: &str, plain: &str) -> Result<String, CryptoError> {
        if plain.is_empty() {
            return Ok(String::new());
        }
        let server = self.server.ok_or(CryptoError)?;
        secretbox::seal(server, Purpose::Mail, &self.context(field), plain)
    }
}

/// Why a settings change was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The setting and what is wrong with it.
    Invalid(&'static str, &'static str),
    /// The server has no key to encrypt with.
    NoKey,
}

impl From<(&'static str, &'static str)> for Refused {
    fn from((field, message): (&'static str, &'static str)) -> Self {
        Self::Invalid(field, message)
    }
}

impl From<CryptoError> for Refused {
    fn from(_: CryptoError) -> Self {
        Self::NoKey
    }
}

impl From<Refused> for Fail {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::Invalid(field, message) => Self::field(field, message),
            Refused::NoKey => ApiError::unavailable("server secret is not configured").into(),
        }
    }
}

/// As stored. The three secret fields hold sealed values, never plain text.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    #[serde(default)]
    pub max_submissions: Option<i64>,
    #[serde(default)]
    pub turnstile_site_key: String,
    #[serde(default)]
    pub turnstile_secret: String,
    #[serde(default)]
    pub notify_email: String,
    #[serde(default)]
    pub notify_from: String,
    #[serde(default)]
    pub resend_api_key: String,
    #[serde(default)]
    pub smtp_host: String,
    #[serde(default)]
    pub smtp_port: Option<u16>,
    #[serde(default)]
    pub smtp_username: String,
    #[serde(default)]
    pub smtp_password: String,
    /// Delete responses this many days after they arrive. `None` keeps them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention_days: Option<i64>,
}

impl Settings {
    pub fn cap(&self) -> i64 {
        clamp_cap(self.max_submissions.unwrap_or(DEFAULT_MAX_SUBMISSIONS))
    }

    pub fn turnstile_enabled(&self) -> bool {
        !self.turnstile_site_key.trim().is_empty() && !self.turnstile_secret.is_empty()
    }

    /// What visitors meet of the settings. A reviewer is shown exactly this.
    pub fn visible(&self) -> serde_json::Value {
        let check = self.turnstile_enabled();
        json!({
            "botCheck": check,
            "botCheckKey": check.then_some(&self.turnstile_site_key),
            "responseLimit": self.cap(),
            "allowedOrigins": self.allowed_origins,
        })
    }

    pub fn looks_like(&self, other: &Self) -> bool {
        self.visible() == other.visible()
    }

    pub fn has_mail_server(&self) -> bool {
        !self.resend_api_key.is_empty() || !self.smtp_host.trim().is_empty()
    }

    /// Whether each new response is mailed to `notify_email`.
    pub fn notifies(&self) -> bool {
        !self.notify_email.trim().is_empty() && self.has_mail_server()
    }

    /// What an owner sees. Secrets appear only as "configured" flags.
    pub fn public(&self) -> serde_json::Value {
        json!({
            "allowedOrigins": self.allowed_origins,
            "maxSubmissions": self.cap(),
            "turnstileSiteKey": self.turnstile_site_key,
            "turnstileConfigured": !self.turnstile_secret.is_empty(),
            "notifyEmail": self.notify_email,
            "notifyFrom": self.notify_from,
            "resendConfigured": !self.resend_api_key.is_empty(),
            "smtpHost": self.smtp_host,
            "smtpPort": self.smtp_port,
            "smtpUsername": self.smtp_username,
            "smtpConfigured": !self.smtp_password.is_empty(),
            "retentionDays": self.retention_days,
        })
    }

    /// Whether messages go to the same people by the same way. Whoever changes
    /// that could read them.
    pub fn sends_like(&self, next: &Self) -> bool {
        let way = |s: &Self| {
            json!([
                s.notify_email,
                s.resend_api_key,
                s.smtp_host,
                s.smtp_port,
                s.smtp_username
            ])
        };
        way(self) == way(next)
    }

    /// Names of the settings that differ, for the audit log. Never values.
    pub fn changed(&self, next: &Self) -> String {
        let fields = |s: &Self| match json!(s) {
            serde_json::Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        let (old, new) = (fields(self), fields(next));
        let mut names: Vec<&str> = new
            .iter()
            .filter(|(key, value)| old.get(*key) != Some(value))
            .map(|(key, _)| key.as_str())
            .chain(
                old.keys()
                    .filter(|key| !new.contains_key(*key))
                    .map(String::as_str),
            )
            .collect();
        names.sort_unstable();
        names.join(", ")
    }

    /// Bring the secret fields up to date with the server key. `true` when
    /// something changed.
    pub fn refresh(&mut self, keys: &Keyring, scope: &Secrets<'_>, tally: &mut Tally) -> bool {
        let mut changed = false;
        for (field, value) in [
            ("turnstileSecret", &mut self.turnstile_secret),
            ("resendApiKey", &mut self.resend_api_key),
            ("smtpPassword", &mut self.smtp_password),
        ] {
            if let Some(fresh) = keys.refresh(Purpose::Mail, &scope.context(field), value, tally) {
                *value = fresh;
                changed = true;
            }
        }
        changed
    }

    /// Apply an owner's change. New secrets are sealed here.
    pub fn merge(&self, patch: SettingsPatch, secrets: &Secrets<'_>) -> Result<Self, Refused> {
        let mut next = self.clone();
        if let Some(origins) = patch.allowed_origins {
            if origins.len() > 20 {
                return Err(("allowedOrigins", "Add at most 20 allowed origins.").into());
            }
            let mut clean = Vec::new();
            for origin in origins {
                let Some(origin) = origin_of(&origin) else {
                    return Err((
                        "allowedOrigins",
                        "Each allowed origin must be an http(s) origin with no path.",
                    )
                        .into());
                };
                if !clean.iter().any(|existing| existing == &origin) {
                    clean.push(origin);
                }
            }
            next.allowed_origins = clean;
        }
        if let Some(cap) = patch.max_submissions {
            next.max_submissions = Some(clamp_cap(cap));
        }
        if let Some(key) = patch.turnstile_site_key {
            let key = key.trim().to_owned();
            if key.chars().count() > 120 {
                return Err(("turnstileSiteKey", "Turnstile site key is too long.").into());
            }
            next.turnstile_site_key = key;
        }
        if let Some(secret) = patch.turnstile_secret {
            if secret.chars().count() > 256 {
                return Err(("turnstileSecret", "Turnstile secret is too long.").into());
            }
            next.turnstile_secret = secrets.seal("turnstileSecret", &secret)?;
        }
        if let Some(email) = patch.notify_email {
            let email = email.trim().to_owned();
            if !email.is_empty() && !valid_email(&email) {
                return Err(("notifyEmail", "Enter a valid notification email address.").into());
            }
            next.notify_email = email;
        }
        if let Some(from) = patch.notify_from {
            let from = from.trim().to_owned();
            if !from.is_empty() && !valid_email(&from) {
                return Err(("notifyFrom", "Enter a valid From address.").into());
            }
            next.notify_from = from;
        }
        if let Some(days) = patch.retention_days {
            next.retention_days = match days {
                0 => None,
                1..=MAX_RETENTION_DAYS => Some(days),
                _ => {
                    return Err((
                        "retentionDays",
                        "Keep responses for 1 to 3650 days, or 0 for no limit.",
                    )
                        .into())
                }
            };
        }
        apply_secret(
            (&mut next.resend_api_key, "resendApiKey"),
            patch.resend_api_key,
            patch.clear_resend_api_key,
            secrets,
            "Resend API key is too long.",
        )?;
        if let Some(host) = patch.smtp_host {
            let host = host.trim().to_owned();
            if host.chars().count() > 253 || host.contains(['/', ' ', '?', '#']) {
                return Err(("smtpHost", "Enter a valid SMTP host.").into());
            }
            next.smtp_host = host;
        }
        if let Some(port) = patch.smtp_port {
            if port == 0 {
                return Err(("smtpPort", "Enter a valid SMTP port.").into());
            }
            next.smtp_port = Some(port);
        }
        if let Some(user) = patch.smtp_username {
            if user.chars().count() > 200 {
                return Err(("smtpUsername", "SMTP username is too long.").into());
            }
            next.smtp_username = user;
        }
        // A saved password belongs to the server it was entered for. Without
        // this, pointing the form at another host would send it there.
        let moved = !next
            .smtp_host
            .trim()
            .eq_ignore_ascii_case(self.smtp_host.trim())
            || next.smtp_port.unwrap_or(587) != self.smtp_port.unwrap_or(587)
            || next.smtp_username.trim() != self.smtp_username.trim();
        apply_secret(
            (&mut next.smtp_password, "smtpPassword"),
            patch.smtp_password,
            patch.clear_smtp_password || moved,
            secrets,
            "SMTP password is too long.",
        )?;
        if !next.turnstile_site_key.is_empty() && next.turnstile_secret.is_empty() {
            return Err((
                "turnstileSecret",
                "Turnstile needs both a site key and a secret key.",
            )
                .into());
        }
        if next.turnstile_site_key.is_empty() {
            next.turnstile_secret.clear();
        }
        Ok(next)
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    #[serde(default)]
    pub allowed_origins: Option<Vec<String>>,
    #[serde(default)]
    pub max_submissions: Option<i64>,
    #[serde(default)]
    pub turnstile_site_key: Option<String>,
    #[serde(default)]
    pub turnstile_secret: Option<String>,
    #[serde(default)]
    pub notify_email: Option<String>,
    #[serde(default)]
    pub notify_from: Option<String>,
    #[serde(default)]
    pub resend_api_key: Option<String>,
    #[serde(default)]
    pub smtp_host: Option<String>,
    #[serde(default)]
    pub smtp_port: Option<u16>,
    #[serde(default)]
    pub smtp_username: Option<String>,
    #[serde(default)]
    pub smtp_password: Option<String>,
    #[serde(default)]
    pub retention_days: Option<i64>,
    #[serde(default)]
    pub clear_resend_api_key: bool,
    #[serde(default)]
    pub clear_smtp_password: bool,
}

impl SettingsPatch {
    /// Mail, SMTP, Resend or Turnstile — sandbox mode must not take these.
    pub(crate) fn outbound(&self) -> bool {
        self.turnstile_site_key.is_some()
            || self.turnstile_secret.is_some()
            || self.notify_email.is_some()
            || self.notify_from.is_some()
            || self.resend_api_key.is_some()
            || self.smtp_host.is_some()
            || self.smtp_port.is_some()
            || self.smtp_username.is_some()
            || self.smtp_password.is_some()
            || self.clear_resend_api_key
            || self.clear_smtp_password
    }
}

fn apply_secret(
    (current, field): (&mut String, &'static str),
    incoming: Option<String>,
    clear: bool,
    secrets: &Secrets<'_>,
    too_long: &'static str,
) -> Result<(), Refused> {
    if let Some(value) = incoming {
        if value.chars().count() > 256 {
            return Err((field, too_long).into());
        }
        if !value.trim().is_empty() {
            *current = secrets.seal(field, &value)?;
            return Ok(());
        }
    }
    if clear {
        current.clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(json: &str) -> SettingsPatch {
        serde_json::from_str(json).unwrap()
    }

    fn with_server(run: impl FnOnce(&Secrets<'_>)) {
        let server = Secret::new("test-secret-value");
        run(&Secrets::form(Some(&server), "f"));
    }

    #[test]
    fn outbound_is_mail_and_turnstile_only() {
        assert!(!patch(r#"{"maxSubmissions":10}"#).outbound());
        assert!(patch(r#"{"notifyEmail":"a@b.c"}"#).outbound());
        assert!(patch(r#"{"smtpHost":"mail.test"}"#).outbound());
        assert!(patch(r#"{"resendApiKey":"re_x"}"#).outbound());
        assert!(patch(r#"{"turnstileSiteKey":"0x"}"#).outbound());
    }

    #[test]
    fn blank_resend_and_smtp_secrets_keep_stored_values() {
        with_server(|secrets| {
            let stored = Settings::default()
                .merge(
                    patch(r#"{"resendApiKey":"re_live","smtpPassword":"smtp-secret"}"#),
                    secrets,
                )
                .unwrap();
            for json in [
                r#"{"resendApiKey":"","smtpPassword":""}"#,
                r#"{"resendApiKey":"   "}"#,
            ] {
                let kept = stored.merge(patch(json), secrets).unwrap();
                assert_eq!(
                    secrets.open("resendApiKey", &kept.resend_api_key).unwrap(),
                    "re_live"
                );
                assert_eq!(
                    secrets.open("smtpPassword", &kept.smtp_password).unwrap(),
                    "smtp-secret"
                );
            }
            let cleared = stored
                .merge(
                    patch(r#"{"clearResendApiKey":true,"clearSmtpPassword":true}"#),
                    secrets,
                )
                .unwrap();
            assert!(cleared.resend_api_key.is_empty());
            assert!(cleared.smtp_password.is_empty());
        });
    }

    #[test]
    fn secrets_are_stored_sealed_and_bound_to_their_form() {
        with_server(|secrets| {
            let stored = Settings::default()
                .merge(
                    patch(
                        r#"{"smtpPassword":"hunter2-smtp","resendApiKey":"re_live_1",
                            "turnstileSiteKey":"site","turnstileSecret":"0x-turnstile"}"#,
                    ),
                    secrets,
                )
                .unwrap();
            let text = json!(stored).to_string();
            for plain in ["hunter2-smtp", "re_live_1", "0x-turnstile"] {
                assert!(!text.contains(plain), "{plain} is stored in clear");
            }
            let server = Secret::new("test-secret-value");
            let other = Secrets::form(Some(&server), "g");
            assert!(other.open("smtpPassword", &stored.smtp_password).is_err());
        });
        let none = Secrets::form(None, "f");
        assert_eq!(
            Settings::default()
                .merge(patch(r#"{"smtpPassword":"x"}"#), &none)
                .err(),
            Some(Refused::NoKey)
        );
    }

    #[test]
    fn a_saved_password_never_follows_a_change_of_server() {
        with_server(|secrets| {
            let stored = Settings::default()
                .merge(
                    patch(
                        r#"{"smtpHost":"mail.studio.test","smtpPort":587,
                            "smtpUsername":"studio","smtpPassword":"smtp-secret"}"#,
                    ),
                    secrets,
                )
                .unwrap();
            for json in [
                r#"{"smtpHost":"mx.attacker.test"}"#,
                r#"{"smtpHost":""}"#,
                r#"{"smtpPort":465}"#,
                r#"{"smtpUsername":"someone"}"#,
            ] {
                let next = stored.merge(patch(json), secrets).unwrap();
                assert!(next.smtp_password.is_empty(), "{json} kept the password");
            }
            for json in [
                r#"{"smtpHost":"MAIL.studio.test ","smtpPort":587}"#,
                r#"{"notifyEmail":"ann@studio.test"}"#,
            ] {
                let next = stored.merge(patch(json), secrets).unwrap();
                assert_eq!(next.smtp_password, stored.smtp_password, "{json}");
            }
            let moved = stored
                .merge(
                    patch(r#"{"smtpHost":"new.studio.test","smtpPassword":"fresh-one"}"#),
                    secrets,
                )
                .unwrap();
            assert_eq!(
                secrets.open("smtpPassword", &moved.smtp_password).unwrap(),
                "fresh-one"
            );
        });
    }

    #[test]
    fn retention_is_optional_and_bounded() {
        with_server(|secrets| {
            let set = Settings::default()
                .merge(patch(r#"{"retentionDays":30}"#), secrets)
                .unwrap();
            assert_eq!(set.retention_days, Some(30));
            assert_eq!(Settings::default().changed(&set), "retentionDays");
            let kept = set.merge(patch("{}"), secrets).unwrap();
            assert_eq!(kept.retention_days, Some(30));
            let off = set.merge(patch(r#"{"retentionDays":0}"#), secrets).unwrap();
            assert_eq!(off.retention_days, None);
            assert_eq!(set.changed(&off), "retentionDays");
            for days in [-1, 3651] {
                let json = format!(r#"{{"retentionDays":{days}}}"#);
                assert!(set.merge(patch(&json), secrets).is_err());
            }
        });
    }
}
