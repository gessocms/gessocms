//! Per-form anti-spam, cap, and notification settings.

use super::fields::valid_email;
use super::protect::{clamp_cap, origin_of, DEFAULT_MAX_SUBMISSIONS};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Default, Serialize, Deserialize)]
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
}

impl Settings {
    pub fn cap(&self) -> i64 {
        clamp_cap(self.max_submissions.unwrap_or(DEFAULT_MAX_SUBMISSIONS))
    }

    pub fn turnstile_enabled(&self) -> bool {
        !self.turnstile_site_key.trim().is_empty() && !self.turnstile_secret.is_empty()
    }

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
        })
    }

    pub fn merge(&self, patch: SettingsPatch) -> Result<Self, &'static str> {
        let mut next = self.clone();
        if let Some(origins) = patch.allowed_origins {
            if origins.len() > 20 {
                return Err("Add at most 20 allowed origins.");
            }
            let mut clean = Vec::new();
            for origin in origins {
                let Some(origin) = origin_of(&origin) else {
                    return Err("Each allowed origin must be an http(s) origin with no path.");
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
                return Err("Turnstile site key is too long.");
            }
            next.turnstile_site_key = key;
        }
        if let Some(secret) = patch.turnstile_secret {
            if secret.chars().count() > 256 {
                return Err("Turnstile secret is too long.");
            }
            if !secret.is_empty() {
                next.turnstile_secret = secret;
            } else {
                next.turnstile_secret.clear();
            }
        }
        if let Some(email) = patch.notify_email {
            let email = email.trim().to_owned();
            if !email.is_empty() && !valid_email(&email) {
                return Err("Enter a valid notification email address.");
            }
            next.notify_email = email;
        }
        if let Some(from) = patch.notify_from {
            let from = from.trim().to_owned();
            if !from.is_empty() && !valid_email(&from) {
                return Err("Enter a valid From address.");
            }
            next.notify_from = from;
        }
        apply_secret(
            &mut next.resend_api_key,
            patch.resend_api_key,
            patch.clear_resend_api_key,
            256,
            "Resend API key is too long.",
        )?;
        if let Some(host) = patch.smtp_host {
            let host = host.trim().to_owned();
            if host.chars().count() > 253 || host.contains(['/', ' ', '?', '#']) {
                return Err("Enter a valid SMTP host.");
            }
            next.smtp_host = host;
        }
        if let Some(port) = patch.smtp_port {
            if port == 0 {
                return Err("Enter a valid SMTP port.");
            }
            next.smtp_port = Some(port);
        }
        if let Some(user) = patch.smtp_username {
            if user.chars().count() > 200 {
                return Err("SMTP username is too long.");
            }
            next.smtp_username = user;
        }
        apply_secret(
            &mut next.smtp_password,
            patch.smtp_password,
            patch.clear_smtp_password,
            256,
            "SMTP password is too long.",
        )?;
        if !next.turnstile_site_key.is_empty() && next.turnstile_secret.is_empty() {
            return Err("Turnstile needs both a site key and a secret key.");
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
    pub clear_resend_api_key: bool,
    #[serde(default)]
    pub clear_smtp_password: bool,
}

fn apply_secret(
    current: &mut String,
    incoming: Option<String>,
    clear: bool,
    max_chars: usize,
    too_long: &'static str,
) -> Result<(), &'static str> {
    if let Some(value) = incoming {
        if value.chars().count() > max_chars {
            return Err(too_long);
        }
        if !value.trim().is_empty() {
            *current = value;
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

    #[test]
    fn blank_resend_and_smtp_secrets_keep_stored_values() {
        let stored = Settings {
            resend_api_key: "re_live".into(),
            smtp_password: "smtp-secret".into(),
            ..Settings::default()
        };
        let blank: SettingsPatch =
            serde_json::from_str(r#"{"resendApiKey":"","smtpPassword":""}"#).unwrap();
        let kept = stored.merge(blank).unwrap();
        assert_eq!(kept.resend_api_key, "re_live");
        assert_eq!(kept.smtp_password, "smtp-secret");

        let spaces: SettingsPatch = serde_json::from_str(r#"{"resendApiKey":"   "}"#).unwrap();
        assert_eq!(stored.merge(spaces).unwrap().resend_api_key, "re_live");

        let clear: SettingsPatch =
            serde_json::from_str(r#"{"clearResendApiKey":true,"clearSmtpPassword":true}"#).unwrap();
        let cleared = stored.merge(clear).unwrap();
        assert!(cleared.resend_api_key.is_empty());
        assert!(cleared.smtp_password.is_empty());
    }
}
