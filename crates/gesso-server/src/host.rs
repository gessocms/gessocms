//! What whoever runs this server sets for it: mail for the whole server, how
//! much a site may store, and what monitors ask for. A site can have mail
//! settings of its own, which then win.

use crate::config::Secret;

/// Local backups kept when nobody chose a number.
pub const BACKUPS_KEPT: u32 = 20;
/// Where the source of Gesso is.
const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");

#[derive(Debug, Clone, Default, clap::Args)]
pub struct HostConfig {
    /// Address that mail of this server comes from. Together with an SMTP
    /// server or a Resend key it lets every site here send mail, unless the site has
    /// a mail server of its own or switched mail off.
    #[arg(long, env = "GESSO_MAIL_FROM", value_name = "ADDRESS", global = true)]
    pub mail_from: Option<String>,

    /// Mail server for `--mail-from`. It may be on this machine or in a private
    /// network.
    #[arg(long, env = "GESSO_SMTP_HOST", value_name = "HOST")]
    pub smtp_host: Option<String>,

    /// Port of `--smtp-host`: 465 for TLS from the start, otherwise STARTTLS.
    #[arg(long, env = "GESSO_SMTP_PORT", default_value_t = 587)]
    pub smtp_port: u16,

    #[arg(long, env = "GESSO_SMTP_USERNAME", value_name = "NAME")]
    pub smtp_username: Option<String>,

    /// Never logged. Prefer the variable: other users of the machine can read
    /// a command line.
    #[arg(long, env = "GESSO_SMTP_PASSWORD", value_name = "PASSWORD")]
    pub smtp_password: Option<Secret>,

    /// Speak to `--smtp-host` without encryption. Only possible for a server on
    /// this machine or in a private network.
    #[arg(long, env = "GESSO_SMTP_PLAIN")]
    pub smtp_plain: bool,

    /// Send the mail of `--mail-from` through Resend instead of SMTP.
    #[arg(long, env = "GESSO_RESEND_API_KEY", value_name = "KEY")]
    pub resend_api_key: Option<Secret>,

    /// Most that pictures and files may take, in MiB. Uploads beyond it are
    /// refused with a message that says so. Without it only the disk sets a
    /// limit.
    #[arg(
        long,
        env = "GESSO_STORAGE_LIMIT_MIB",
        value_name = "MIB",
        global = true,
        value_parser = clap::value_parser!(u64).range(1..=u64::MAX >> 20)
    )]
    pub storage_limit_mib: Option<u64>,

    /// How many backups made in the editor stay on this server. The oldest go
    /// first.
    #[arg(
        long,
        env = "GESSO_BACKUPS_KEEP",
        value_name = "NUMBER",
        default_value_t = BACKUPS_KEPT,
        value_parser = clap::value_parser!(u32).range(1..=1000)
    )]
    pub backups_keep: u32,

    /// `GET /healthz/details` reports a problem when the last backup is older
    /// than this. Without it the age is only shown.
    #[arg(
        long,
        env = "GESSO_BACKUP_MAX_AGE_HOURS",
        value_name = "HOURS",
        value_parser = clap::value_parser!(u32).range(1..=8760)
    )]
    pub backup_max_age_hours: Option<u32>,

    /// Where people get the source of the Gesso that runs here. Set it when
    /// you run a changed version: the licence asks you to offer its source.
    #[arg(long, env = "GESSO_SOURCE_URL", value_name = "ADDRESS")]
    pub source_url: Option<String>,
}

/// The mail settings of the server, complete.
#[derive(Debug, Clone, Copy)]
pub struct ServerMail<'a> {
    pub from: &'a str,
    pub way: Way<'a>,
}

#[derive(Debug, Clone, Copy)]
pub enum Way<'a> {
    Smtp {
        host: &'a str,
        port: u16,
        username: &'a str,
        password: &'a Secret,
        plain: bool,
    },
    Resend {
        key: &'a Secret,
    },
}

/// An empty value, as Compose files pass for unset variables, means unset.
fn given(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

fn secret(value: &Option<Secret>) -> Option<&Secret> {
    value.as_ref().filter(|s| s.expose().is_some())
}

impl HostConfig {
    /// `None` when this server has no mail settings. [`Self::problem`] says
    /// what is missing when it has only some of them.
    pub fn mail(&self) -> Option<ServerMail<'_>> {
        static NONE: Secret = Secret::none();
        let from = given(&self.mail_from)?;
        let way = match (secret(&self.resend_api_key), given(&self.smtp_host)) {
            (Some(key), None) => Way::Resend { key },
            (None, Some(host)) => Way::Smtp {
                host,
                port: self.smtp_port,
                username: given(&self.smtp_username).unwrap_or_default(),
                password: secret(&self.smtp_password).unwrap_or(&NONE),
                plain: self.smtp_plain,
            },
            _ => return None,
        };
        Some(ServerMail { from, way })
    }

    /// Why these settings are unusable, if they are.
    pub fn problem(&self) -> Option<String> {
        let from = given(&self.mail_from);
        let host = given(&self.smtp_host);
        let resend = secret(&self.resend_api_key);
        if let Some(from) = from {
            if !crate::forms::valid_email(from) {
                return Some(format!("GESSO_MAIL_FROM ({from}) must be a mail address"));
            }
        }
        if host.is_some() && resend.is_some() {
            return Some("Set GESSO_SMTP_HOST or GESSO_RESEND_API_KEY, not both".into());
        }
        if from.is_none() && (host.is_some() || resend.is_some()) {
            return Some("GESSO_MAIL_FROM is missing: the address mail is sent from".into());
        }
        if from.is_some() && host.is_none() && resend.is_none() {
            return Some(
                "GESSO_MAIL_FROM needs a mail server: set GESSO_SMTP_HOST or GESSO_RESEND_API_KEY"
                    .into(),
            );
        }
        if host.is_some_and(|h| h.contains(['/', ':', ' ', '@']) || self.smtp_port == 0) {
            return Some(
                "GESSO_SMTP_HOST must be a name or an address without a port; the port is GESSO_SMTP_PORT"
                    .into(),
            );
        }
        if given(&self.source_url).is_some_and(|url| {
            !(url.starts_with("https://") || url.starts_with("http://"))
                || url.contains(char::is_whitespace)
        }) {
            return Some("GESSO_SOURCE_URL must be a web address".into());
        }
        None
    }

    pub fn storage_limit(&self) -> Option<u64> {
        self.storage_limit_mib.map(|mib| mib << 20)
    }

    pub fn source(&self) -> &str {
        given(&self.source_url).unwrap_or(SOURCE)
    }
}

/// `4.9 GB`, for people.
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        1_048_576..1_073_741_824 => tenths(bytes, 1_048_576, "MB"),
        _ => tenths(bytes, 1_073_741_824, "GB"),
    }
}

fn tenths(bytes: u64, unit: u64, name: &str) -> String {
    let tenths = bytes / (unit / 10);
    match tenths % 10 {
        0 => format!("{} {name}", tenths / 10),
        rest => format!("{}.{rest} {name}", tenths / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(text: &str) -> Option<String> {
        Some(text.into())
    }

    #[test]
    fn half_of_the_mail_settings_is_a_mistake_and_says_which() {
        let none = HostConfig::default();
        assert!(none.problem().is_none() && none.mail().is_none());
        // Compose files pass an unset variable as "".
        let empty = HostConfig {
            mail_from: some(""),
            smtp_host: some(" "),
            resend_api_key: Some(Secret::new("")),
            ..HostConfig::default()
        };
        assert!(empty.problem().is_none() && empty.mail().is_none());

        let smtp = HostConfig {
            mail_from: some("site@example.com"),
            smtp_host: some("mail.example.com"),
            smtp_port: 587,
            ..HostConfig::default()
        };
        assert_eq!(smtp.problem(), None);
        assert!(matches!(
            smtp.mail().unwrap().way,
            Way::Smtp {
                host: "mail.example.com",
                username: "",
                ..
            }
        ));
        for (wrong, says) in [
            (
                HostConfig {
                    mail_from: None,
                    ..smtp.clone()
                },
                "GESSO_MAIL_FROM is missing",
            ),
            (
                HostConfig {
                    smtp_host: None,
                    ..smtp.clone()
                },
                "needs a mail server",
            ),
            (
                HostConfig {
                    mail_from: some("me"),
                    ..smtp.clone()
                },
                "must be a mail address",
            ),
            (
                HostConfig {
                    smtp_host: some("a:25"),
                    ..smtp.clone()
                },
                "without a port",
            ),
            (
                HostConfig {
                    resend_api_key: Some(Secret::new("re_1")),
                    ..smtp.clone()
                },
                "not both",
            ),
            (
                HostConfig {
                    source_url: some("ftp://x"),
                    ..smtp.clone()
                },
                "web address",
            ),
        ] {
            let problem = wrong.problem().unwrap();
            assert!(problem.contains(says), "{problem}");
        }
    }

    #[test]
    fn sizes_read_well() {
        for (bytes, text) in [
            (0, "0 B"),
            (2048, "2 KB"),
            (5 << 20, "5 MB"),
            (5 << 30, "5 GB"),
            ((5 << 30) - (100 << 20), "4.9 GB"),
        ] {
            assert_eq!(size(bytes), text);
        }
    }
}
