//! Process config from CLI flags and `GESSO_*` environment variables.

use crate::datadir;
use clap::Parser;
use gesso_db::Database;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;

/// Server secret that encrypts saved credentials. `Debug` never prints it.
#[derive(Clone, Default)]
pub struct Secret(Option<String>);

impl Secret {
    pub const fn none() -> Self {
        Self(None)
    }

    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        Self((!value.is_empty()).then_some(value))
    }

    pub fn expose(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_some() {
            f.write_str("Secret([redacted])")
        } else {
            f.write_str("Secret(none)")
        }
    }
}

impl std::str::FromStr for Secret {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::new(s))
    }
}

/// An empty value, as Compose files pass for unset variables, means unset.
fn site_url(raw: &str) -> Result<String, &'static str> {
    if raw.trim().is_empty() {
        return Ok(String::new());
    }
    crate::publish::parse_public_url(raw)
}

/// Flags and env vars for the `gesso` binary.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "gesso",
    version,
    about = "Open-source CMS: click your website and change it"
)]
pub struct Config {
    /// Address to listen on.
    #[arg(long, env = "GESSO_ADDR", default_value = "127.0.0.1:4848")]
    pub addr: SocketAddr,

    /// Directory for the SQLite file and uploads.
    #[arg(long, env = "GESSO_DATA_DIR", default_value = "./data", global = true)]
    pub data_dir: PathBuf,

    /// Directory of the built public site served at `/`. Default `{data_dir}/public`.
    #[arg(long, env = "GESSO_PUBLIC_DIR", global = true)]
    pub public_dir: Option<PathBuf>,

    /// Public address of the website, like `https://www.example.com`. Used for
    /// canonical links, the sitemap and feeds until the owner sets a Public URL
    /// in Settings. Not the editor's own address; that is `--origin`.
    #[arg(
        long,
        env = "GESSO_SITE_URL",
        global = true,
        value_parser = site_url
    )]
    pub site_url: Option<String>,

    /// Log filter when `RUST_LOG` is unset (for example `info` or `gesso_server=debug`).
    #[arg(long, env = "GESSO_LOG_LEVEL", default_value = "info")]
    pub log_level: String,

    /// How log lines look: `text` for people, `json` (one object per line)
    /// for log collectors. Logs go to stderr.
    #[arg(
        long,
        env = "GESSO_LOG_FORMAT",
        value_enum,
        default_value_t = LogFormat::Text,
        global = true
    )]
    pub log_format: LogFormat,

    /// Override the SQLite URL. Default is `{data_dir}/gesso.db`.
    #[arg(long, env = "GESSO_DATABASE_URL", global = true)]
    pub database_url: Option<String>,

    /// Requests one IP address may make at once to the editor's API and
    /// sign-in. The editor's own files follow the limits of the published site.
    #[arg(long, env = "GESSO_RATE_LIMIT_BURST", default_value_t = 120)]
    pub rate_limit_burst: u32,

    /// Tokens added to each IP bucket per second.
    #[arg(
        long = "rate-limit-refill",
        env = "GESSO_RATE_LIMIT_REFILL",
        default_value_t = 30
    )]
    pub rate_limit_refill_per_sec: u32,

    /// Peer addresses allowed to set `X-Forwarded-For`. Comma-separated IPs
    /// and CIDR ranges (for example `10.0.0.0/8,172.16.0.0/12,192.0.2.1`).
    /// IPv6 clients are keyed by /64. Leave unset unless gesso sits behind a
    /// reverse proxy you control.
    #[arg(long, env = "GESSO_TRUSTED_PROXY")]
    pub trusted_proxy: Option<TrustedProxies>,

    /// Shared secret for `GET /metrics`. When set, a matching bearer token
    /// grants access. Direct loopback scrapes (no `X-Forwarded-For`,
    /// `Forwarded`, or `X-Real-IP`) and owner sessions also work. At least
    /// 16 characters when set. Never logged.
    #[arg(long, env = "GESSO_METRICS_TOKEN")]
    pub metrics_token: Option<Secret>,

    /// WebAuthn relying-party ID: the site's registrable domain, no port.
    /// Passkeys are bound to it. Never taken from request headers.
    #[arg(long, env = "GESSO_RP_ID", default_value = "localhost")]
    pub rp_id: String,

    /// Exact origin browsers use to reach the editor (scheme://host[:port]).
    /// Must be https, except for localhost. Never taken from request headers.
    /// When unset and `--addr` is on loopback, the port follows `--addr`.
    #[arg(long, env = "GESSO_ORIGIN", default_value = DEFAULT_ORIGIN)]
    pub origin: String,

    /// Largest accepted image, in bytes. Enforced while streaming.
    #[arg(long, env = "GESSO_MEDIA_MAX_BYTES", default_value_t = 25 * 1024 * 1024)]
    pub media_max_bytes: usize,

    /// Largest accepted document, such as a PDF, in bytes.
    #[arg(long, env = "GESSO_MEDIA_MAX_DOCUMENT_BYTES", default_value_t = 50 * 1024 * 1024)]
    pub media_max_document_bytes: usize,

    /// Largest accepted audio or video file, in bytes.
    #[arg(long, env = "GESSO_MEDIA_MAX_AV_BYTES", default_value_t = 200 * 1024 * 1024)]
    pub media_max_av_bytes: usize,

    /// Largest accepted image, as width x height (animated GIFs: summed over
    /// all frames). A JPEG can have four times as many and is made smaller while
    /// it is read. Guards against decompression bombs.
    #[arg(long, env = "GESSO_MEDIA_MAX_PIXELS", default_value_t = 24_000_000)]
    pub media_max_pixels: u64,

    /// Uploads handled at once. Further uploads wait about a second for a
    /// slot, then get 503 + Retry-After without their body being read.
    #[arg(long, env = "GESSO_MEDIA_MAX_UPLOADS", default_value_t = 4)]
    pub media_max_uploads: usize,

    /// Memory budget, in MiB, shared by all image decodes. Each decode takes a
    /// share for its pixels and its file and waits when the budget is spent; an
    /// image that could never fit is refused with 422. When unset, it is 512, or
    /// half of the memory of the server if that is less, and an image that needs
    /// more is decoded alone.
    #[arg(long, env = "GESSO_MEDIA_MEMORY_MIB")]
    pub media_memory_mib: Option<u32>,

    /// Probe `/healthz` on loopback and exit. Used as the image HEALTHCHECK.
    /// Not an env var: that would make the main process exit instead of serve.
    #[arg(long)]
    pub healthcheck: bool,

    /// High-entropy secret that encrypts saved passwords and API keys at rest.
    /// At least 16 characters when set. Without it, a random key is created in
    /// `{data_dir}/secret.key` on first start. Never logged.
    #[arg(long, env = "GESSO_SECRET")]
    pub secret: Option<Secret>,

    /// Shared secret required to create the first owner. When unset, a one-time
    /// token is generated and printed; setup asks for it unless the browser is
    /// on this computer and the process listens on loopback only. At least 16
    /// characters when set. Never logged.
    #[arg(long, env = "GESSO_SETUP_TOKEN")]
    pub setup_token: Option<Secret>,

    /// Test-only AI provider origin. Loopback `http(s)://host:port` with no
    /// path. Read from process config; HTTP requests cannot set it. When set,
    /// provider calls go to this origin instead of the official hosts.
    #[arg(long, env = "GESSO_AI_TEST_BASE_URL")]
    pub ai_test_base_url: Option<String>,

    /// Allow custom OpenAI-compatible endpoints on loopback or RFC1918 LAN
    /// (Ollama, vLLM, LM Studio). Cloud metadata and link-local addresses stay
    /// blocked. Read from process config; HTTP requests cannot set it.
    #[arg(long, env = "GESSO_ALLOW_LOCAL_AI")]
    pub allow_local_ai: bool,

    /// Let the websites of a brand reach each other on this computer or in a
    /// private network, also with plain http. Link-local and cloud metadata
    /// addresses stay blocked.
    #[arg(long, env = "GESSO_BRAND_LOCAL")]
    pub brand_local: bool,

    /// Allow an identity provider on loopback or a private network, such as a
    /// Keycloak next to Gesso, and other installations there under Other sites.
    /// Plain http only on loopback.
    #[arg(long, env = "GESSO_ALLOW_LOCAL_SSO")]
    pub allow_local_sso: bool,

    /// Let anybody try Gesso. Each visitor gets a site of their own for an
    /// hour. It sends nothing out, takes small pictures only, and lives in
    /// `{data_dir}/demo`. The site in the data directory itself is not touched.
    #[arg(long, env = "GESSO_DEMO")]
    pub demo: bool,

    /// One locked-down site for the public playground. Off by default. Cannot
    /// be used with `--demo`.
    #[arg(long, env = "GESSO_PLAYGROUND")]
    pub playground: bool,

    /// Starter the playground builds on first start.
    #[arg(
        long,
        env = "GESSO_PLAYGROUND_STARTER",
        default_value = "local-business"
    )]
    pub playground_starter: String,

    /// Optional server-side AI key for the playground. Unset (the default)
    /// leaves AI switched off.
    #[arg(long, env = "GESSO_PLAYGROUND_AI_KEY", hide = true)]
    pub playground_ai_key: Option<Secret>,

    /// Hosts that add-ons may be loaded from when an owner asks for one, separated
    /// by commas, or `none`. Any public host when unset. Nothing is ever loaded
    /// without somebody asking, and the SHA-256 of the file has to fit.
    #[arg(long, env = "GESSO_ADDON_HOSTS", default_value = "")]
    pub addon_hosts: crate::addons::Hosts,

    /// Never run the program of an add-on, whatever the owner of a site allows.
    /// Blocks of add-ons have no program and stay.
    #[arg(long, env = "GESSO_NO_ADDON_PROGRAMS", global = true)]
    pub no_addon_programs: bool,

    #[command(flatten)]
    pub public_api: crate::api_rest::PublicApiConfig,

    #[command(flatten)]
    pub site_limits: crate::http::SiteLimits,

    #[command(flatten)]
    pub host: crate::host::HostConfig,

    /// Test-only stand-in for the font services. Loopback `http://host:port`;
    /// `https://fonts.example/x` is then fetched from `<this>/fonts.example/x`.
    #[arg(long, env = "GESSO_WEBFONT_TEST_BASE_URL", hide = true)]
    pub webfont_test_base_url: Option<String>,

    /// Allow webhook deliveries to loopback. Test-only; never taken from a
    /// request. Hidden so a production `--help` does not advertise it.
    #[arg(long, env = "GESSO_WEBHOOK_TEST_ALLOW_LOOPBACK", hide = true)]
    pub webhook_test_allow_loopback: bool,

    /// Allow imports to fetch feeds and files from loopback. Test-only.
    #[arg(long, env = "GESSO_IMPORT_TEST_ALLOW_LOOPBACK", hide = true)]
    pub import_test_allow_loopback: bool,

    /// Allow AI apps to describe themselves on loopback. Test-only.
    #[arg(long, env = "GESSO_CONNECT_TEST_ALLOW_LOOPBACK", hide = true)]
    pub connect_test_allow_loopback: bool,

    /// From the start before this one, in this process.
    #[arg(skip)]
    pub handed: crate::host::leave::Handed,

    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Shape of the log lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum LogFormat {
    #[default]
    Text,
    Json,
}

/// Subcommands. Without one, gesso runs the server.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum Command {
    /// Render published pages to a static folder.
    Publish(crate::publish::PublishArgs),
    /// Write a consistent SQLite + media archive.
    Backup(crate::backup::BackupArgs),
    /// Write every page, every item and every file of a site into one ZIP, as
    /// JSON and as Markdown, to move on with. Works while Gesso is running.
    Export(crate::takeout::ExportArgs),
    /// Replace the database and media in `--data-dir` with a backup. The
    /// replaced data is kept in a dated folder.
    Restore(crate::backup::RestoreArgs),
    /// Print a one-time link that lets an owner choose a new password. Works
    /// while Gesso is running.
    ResetOwner(crate::auth::ResetOwnerArgs),
    /// Delete everything: the site, its files, accounts, key and backups. The
    /// next start is like the first one. Gesso must not be running.
    Erase(crate::backup::EraseArgs),
    /// Close the site to changes or to visitors, or open it again. Works while
    /// Gesso is running, and no owner can turn it back in the editor.
    Switch(crate::host::switch::SwitchArgs),
    /// Connect a desktop AI app on this computer to the running Gesso, over
    /// standard input and output.
    Mcp(crate::connect::McpArgs),
    /// Read, change and publish pages and items of a site.
    Content(crate::cli::ContentArgs),
    /// Take the collections of a site into a file, and bring them to a site.
    Schema(crate::cli::SchemaArgs),
    /// Put files into the media library of a site.
    Media(crate::cli::MediaArgs),
    /// Show what is different between two installations of a site, and bring
    /// pages, design and menu from one to the other.
    Promote(crate::cli::PromoteArgs),
    /// Write the collections of a site as types of TypeScript.
    Types(crate::cli::TypesArgs),
    /// Check the folder or file of an add-on, make one file of it, and print
    /// its SHA-256.
    Addon(crate::addons::PackArgs),
    /// Make this website one of a head office, with the invitation from there.
    /// Gesso must not be running. The next start fetches the pages.
    Join(crate::brand::JoinArgs),
    /// Move in from another system: show what is in its export, and bring it to
    /// this website. Gesso must not be running.
    Import(crate::import::jobs::ImportArgs),
}

/// One IP or CIDR that may set `X-Forwarded-For`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpNet {
    V4 { addr: Ipv4Addr, prefix: u8 },
    V6 { addr: Ipv6Addr, prefix: u8 },
}

impl IpNet {
    pub fn contains(self, ip: IpAddr) -> bool {
        match (self, ip.to_canonical()) {
            (Self::V4 { addr, prefix }, IpAddr::V4(ip)) => {
                let mask = if prefix == 0 {
                    0
                } else {
                    u32::MAX << (32 - prefix)
                };
                (u32::from(addr) & mask) == (u32::from(ip) & mask)
            }
            (Self::V6 { addr, prefix }, IpAddr::V6(ip)) => {
                let mask = if prefix == 0 {
                    0
                } else {
                    u128::MAX << (128 - prefix)
                };
                (u128::from(addr) & mask) == (u128::from(ip) & mask)
            }
            _ => false,
        }
    }
}

impl FromStr for IpNet {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            return Err("empty trusted-proxy entry".into());
        }
        if let Some((addr, prefix)) = s.split_once('/') {
            let prefix: u8 = prefix
                .parse()
                .map_err(|_| format!("invalid prefix in {s}"))?;
            match addr
                .parse::<IpAddr>()
                .map_err(|_| format!("invalid IP in {s}"))?
            {
                IpAddr::V4(addr) if prefix <= 32 => Ok(Self::V4 { addr, prefix }),
                IpAddr::V6(addr) if prefix <= 128 => Ok(Self::V6 { addr, prefix }),
                _ => Err(format!("prefix out of range in {s}")),
            }
        } else {
            match s.parse::<IpAddr>().map_err(|_| format!("invalid IP {s}"))? {
                IpAddr::V4(addr) => Ok(Self::V4 { addr, prefix: 32 }),
                IpAddr::V6(addr) => Ok(Self::V6 { addr, prefix: 128 }),
            }
        }
    }
}

/// Parsed `GESSO_TRUSTED_PROXY` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedProxies(pub Vec<IpNet>);

impl TrustedProxies {
    pub fn contains(&self, ip: IpAddr) -> bool {
        self.0.iter().any(|net| net.contains(ip))
    }
}

impl FromStr for TrustedProxies {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let nets = s
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(IpNet::from_str)
            .collect::<Result<Vec<_>, _>>()?;
        if nets.is_empty() {
            return Err("GESSO_TRUSTED_PROXY must list at least one IP or CIDR".into());
        }
        Ok(Self(nets))
    }
}

/// Where a fresh install is opened, and the sign of an origin nobody set.
pub const DEFAULT_ORIGIN: &str = "http://localhost:4848";

impl Config {
    /// Parse the command line, or print why it is wrong and exit.
    pub fn from_command_line() -> Self {
        let matches = <Self as clap::CommandFactory>::command().get_matches();
        Self::from_matches(&matches).unwrap_or_else(|e| e.exit())
    }

    fn from_matches(matches: &clap::ArgMatches) -> Result<Self, clap::Error> {
        let mut config = <Self as clap::FromArgMatches>::from_arg_matches(matches)?;
        // Behind a container port map the browser's port can differ, so only
        // a loopback address says what it is.
        let unset = matches.value_source("origin") == Some(clap::parser::ValueSource::DefaultValue);
        if unset && config.addr.ip().is_loopback() && config.addr.port() != 0 {
            config.origin = format!("http://localhost:{}", config.addr.port());
        }
        Ok(config)
    }

    /// Media files (originals and variants) live under the data directory.
    pub fn media_dir(&self) -> PathBuf {
        self.data_dir.join("media")
    }

    /// Built static HTML served at `/`. Override with `--public-dir`.
    pub fn public_dir(&self) -> PathBuf {
        self.public_dir
            .clone()
            .unwrap_or_else(|| self.data_dir.join("public"))
    }

    /// The public demo or the playground: nothing leaves the computer.
    pub fn sandbox(&self) -> bool {
        self.demo || self.playground
    }

    /// Why the passkey settings are unusable, if they are.
    pub fn auth_problem(&self) -> Option<String> {
        if self.demo && self.playground {
            return Some("--demo and --playground cannot be used together".into());
        }
        let host = if let Some(rest) = self.origin.strip_prefix("https://") {
            rest
        } else if let Some(rest) = self.origin.strip_prefix("http://") {
            if !(rest == "localhost" || rest.starts_with("localhost:")) {
                return Some(format!(
                    "GESSO_ORIGIN must be https (http is only allowed for localhost). Did you mean https://{rest}?"
                ));
            }
            rest
        } else {
            return Some(format!(
                "GESSO_ORIGIN ({}) must start with https:// or http://localhost",
                self.origin
            ));
        };
        if host.is_empty() || host.contains(['/', '?', '#', '@']) {
            return Some(format!(
                "GESSO_ORIGIN ({}) must be scheme://host[:port] with no path",
                self.origin
            ));
        }
        let host_only = host.rsplit_once(':').map_or(host, |(h, _)| h);
        let ok = host_only == self.rp_id
            || host_only
                .strip_suffix(self.rp_id.as_str())
                .is_some_and(|p| p.ends_with('.'));
        if self.rp_id.is_empty() || !ok {
            return Some(format!(
                "GESSO_RP_ID ({}) must equal the host in GESSO_ORIGIN or be a parent domain of it. For {} use --rp-id {host_only}",
                self.rp_id, self.origin
            ));
        }
        if let Some(secret) = self.secret.as_ref().and_then(Secret::expose) {
            if secret.len() < 16 {
                return Some("GESSO_SECRET must be at least 16 characters".into());
            }
        }
        if let Some(token) = self.setup_token.as_ref().and_then(Secret::expose) {
            if token.len() < 16 {
                return Some("GESSO_SETUP_TOKEN must be at least 16 characters".into());
            }
            if token.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Some(
                    "GESSO_SETUP_TOKEN must not contain whitespace or control characters".into(),
                );
            }
        }
        if let Some(token) = self.metrics_token.as_ref().and_then(Secret::expose) {
            if token.len() < 16 {
                return Some("GESSO_METRICS_TOKEN must be at least 16 characters".into());
            }
            if token.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Some(
                    "GESSO_METRICS_TOKEN must not contain whitespace or control characters".into(),
                );
            }
        }
        self.host.problem()
    }

    /// Create the data directory (private to this user) and its folders if
    /// they are missing. Never the database: a start that fails early must not
    /// leave one behind.
    pub fn ensure_data_dirs(&self) -> std::io::Result<()> {
        datadir::create_private(&self.data_dir)?;
        std::fs::create_dir_all(self.uploads_dir())?;
        std::fs::create_dir_all(self.media_dir())?;
        Ok(())
    }

    /// Uploads live under the data directory.
    pub fn uploads_dir(&self) -> PathBuf {
        self.data_dir.join("uploads")
    }

    /// The explicit `--database-url`, or `gesso.db` inside the data directory.
    pub fn database(&self) -> Database {
        if let Some(url) = self.database_url.as_deref().filter(|s| !s.is_empty()) {
            return Database::Url(url.to_owned());
        }
        let file = self.data_dir.join("gesso.db");
        // Keeps working if the process changes its working directory.
        Database::File(std::path::absolute(&file).unwrap_or(file))
    }

    /// [`Config::database`] as a URL for tools that only take one. The
    /// characters a URL gives a meaning to are escaped.
    pub fn database_url(&self) -> String {
        match self.database() {
            Database::Url(url) => url,
            Database::File(path) => format!(
                "sqlite://{}",
                path.display()
                    .to_string()
                    .replace('%', "%25")
                    .replace('?', "%3F")
                    .replace('#', "%23")
            ),
        }
    }
}

#[cfg(test)]
pub(crate) fn test_config() -> Config {
    // One per caller: tests that publish must not be seen by the others.
    let public = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-public")
        .join(gesso_core::content::new_id());
    Config {
        handed: Default::default(),
        addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: PathBuf::from("./data"),
        public_dir: Some(public),
        site_url: None,
        log_level: "info".into(),
        log_format: LogFormat::Text,
        database_url: Some("sqlite::memory:".into()),
        rate_limit_burst: 120,
        rate_limit_refill_per_sec: 30,
        trusted_proxy: None,
        metrics_token: None,
        rp_id: "localhost".into(),
        origin: "http://localhost:4848".into(),
        media_max_bytes: 10 * 1024 * 1024,
        media_max_document_bytes: 10 * 1024 * 1024,
        media_max_av_bytes: 10 * 1024 * 1024,
        media_max_pixels: 24_000_000,
        media_max_uploads: 4,
        media_memory_mib: Some(512),
        addon_hosts: Default::default(),
        no_addon_programs: false,
        public_api: Default::default(),
        site_limits: Default::default(),
        host: crate::host::HostConfig {
            backups_keep: crate::host::BACKUPS_KEPT,
            ..Default::default()
        },
        webfont_test_base_url: None,
        command: None,
        healthcheck: false,
        secret: Some(Secret::new("test-secret-value")),
        setup_token: None,
        ai_test_base_url: None,
        allow_local_ai: false,
        brand_local: false,
        allow_local_sso: false,
        demo: false,
        playground: false,
        playground_starter: "local-business".into(),
        playground_ai_key: None,
        webhook_test_allow_loopback: false,
        import_test_allow_loopback: false,
        connect_test_allow_loopback: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::path::Path;

    #[test]
    fn version_flag_is_defined() {
        let err = Config::try_parse_from(["gesso", "--version"]).unwrap_err();
        assert!(err.to_string().contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn defaults_listen_locally_and_use_data_dir() {
        let cfg = Config::try_parse_from(["gesso"]).unwrap();
        assert_eq!(cfg.addr, "127.0.0.1:4848".parse().unwrap());
        assert_eq!(cfg.data_dir, PathBuf::from("./data"));
        assert_eq!(cfg.log_level, "info");
        assert_eq!(cfg.rate_limit_burst, 120);
        assert_eq!(cfg.rate_limit_refill_per_sec, 30);
        assert!(!cfg.healthcheck);
    }

    #[test]
    fn healthcheck_is_a_flag() {
        let cfg = Config::try_parse_from(["gesso", "--healthcheck"]).unwrap();
        assert!(cfg.healthcheck);
    }

    #[test]
    fn playground_is_off_unless_asked() {
        let cfg = Config::try_parse_from(["gesso"]).unwrap();
        assert!(!cfg.playground);
        assert!(!cfg.sandbox());
        let cfg = Config::try_parse_from(["gesso", "--playground"]).unwrap();
        assert!(cfg.playground);
        assert!(cfg.sandbox());
        assert_eq!(cfg.playground_starter, "local-business");
        let both = Config::try_parse_from(["gesso", "--demo", "--playground"]).unwrap();
        assert!(both
            .auth_problem()
            .unwrap()
            .contains("--demo and --playground"));
    }

    fn parsed(args: &[&str]) -> Config {
        let matches = <Config as clap::CommandFactory>::command()
            .try_get_matches_from(args)
            .unwrap();
        Config::from_matches(&matches).unwrap()
    }

    #[test]
    fn an_empty_secret_is_an_unset_one() {
        // Compose files and service panels pass an unset variable as "".
        let cfg = parsed(&["gesso", "--secret=", "--setup-token=", "--metrics-token="]);
        assert_eq!(cfg.auth_problem(), None);
        for secret in [cfg.secret, cfg.setup_token, cfg.metrics_token] {
            assert!(secret.is_none_or(|s| s.expose().is_none()));
        }
        assert!(parsed(&["gesso", "--secret= "]).auth_problem().is_some());
    }

    #[test]
    fn an_unset_origin_follows_a_loopback_port() {
        let origin = |args: &[&str]| parsed(args).origin;
        assert_eq!(origin(&["gesso"]), DEFAULT_ORIGIN);
        assert_eq!(
            origin(&["gesso", "--addr", "127.0.0.1:5000"]),
            "http://localhost:5000"
        );
        // A published container port, and an origin someone chose.
        assert_eq!(origin(&["gesso", "--addr", "0.0.0.0:8080"]), DEFAULT_ORIGIN);
        let chosen = [
            "gesso",
            "--addr",
            "127.0.0.1:5000",
            "--origin",
            DEFAULT_ORIGIN,
        ];
        assert_eq!(origin(&chosen), DEFAULT_ORIGIN);
    }

    #[test]
    fn backup_and_restore_subcommands() {
        let cfg = Config::try_parse_from(["gesso", "backup", "--out", "snap.tar.gz"]).unwrap();
        match cfg.command {
            Some(Command::Backup(args)) => {
                assert_eq!(args.out.as_deref(), Some(Path::new("snap.tar.gz")));
            }
            other => panic!("expected backup, got {other:?}"),
        }
        let cfg = Config::try_parse_from([
            "gesso",
            "restore",
            "snap.tar.gz",
            "--data-dir",
            "/tmp/gesso-restored",
        ])
        .unwrap();
        assert_eq!(cfg.data_dir, PathBuf::from("/tmp/gesso-restored"));
        match cfg.command {
            Some(Command::Restore(args)) => {
                assert_eq!(args.archive, PathBuf::from("snap.tar.gz"));
                assert!(!args.yes);
            }
            other => panic!("expected restore, got {other:?}"),
        }
        let cfg = Config::try_parse_from(["gesso", "restore", "--yes", "x.tar.gz"]).unwrap();
        assert!(matches!(cfg.command, Some(Command::Restore(args)) if args.yes));
    }

    #[test]
    fn flags_and_database_override() {
        let cfg = Config::try_parse_from([
            "gesso",
            "--addr",
            "0.0.0.0:9000",
            "--data-dir",
            "/tmp/gesso-data",
            "--log-level",
            "debug",
            "--database-url",
            "sqlite::memory:",
            "--rate-limit-burst",
            "4",
            "--rate-limit-refill",
            "1",
        ])
        .unwrap();
        assert_eq!(cfg.addr, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(cfg.data_dir, PathBuf::from("/tmp/gesso-data"));
        assert_eq!(cfg.log_level, "debug");
        assert_eq!(cfg.database_url(), "sqlite::memory:");
        assert_eq!(cfg.rate_limit_burst, 4);
        assert_eq!(cfg.rate_limit_refill_per_sec, 1);
        assert_eq!(cfg.trusted_proxy, None);
    }

    #[test]
    fn auth_settings_are_validated() {
        let mut cfg = test_config();
        assert_eq!(cfg.auth_problem(), None);
        cfg.origin = "http://example.com".into();
        cfg.rp_id = "example.com".into();
        assert!(cfg.auth_problem().is_some(), "plain http off localhost");
        cfg.origin = "https://cms.example.com".into();
        assert_eq!(cfg.auth_problem(), None, "parent domain is a valid rp id");
        cfg.rp_id = "other.com".into();
        assert!(cfg.auth_problem().is_some());
        cfg.rp_id = "ample.com".into();
        assert!(
            cfg.auth_problem().is_some(),
            "suffix must be a label boundary"
        );
        cfg.origin = "https://cms.example.com/path".into();
        cfg.rp_id = "example.com".into();
        assert!(cfg.auth_problem().is_some());
        cfg.origin = "https://cms.example.com".into();
        cfg.setup_token = Some(Secret::new("short"));
        assert!(cfg.auth_problem().is_some(), "short setup token");
        cfg.setup_token = Some(Secret::new("long-enough-setup"));
        assert_eq!(cfg.auth_problem(), None);
    }

    #[test]
    fn secret_is_redacted_in_debug() {
        let cfg = Config::try_parse_from(["gesso", "--secret", "super-secret-value-xx"]).unwrap();
        let rendered = format!("{cfg:?}");
        assert!(!rendered.contains("super-secret-value-xx"));
        assert_eq!(
            cfg.secret.as_ref().and_then(Secret::expose),
            Some("super-secret-value-xx")
        );
        assert!(cfg.ai_test_base_url.is_none());
        assert!(!cfg.allow_local_ai);
    }

    #[test]
    fn allow_local_ai_flag_and_env() {
        let cfg = Config::try_parse_from(["gesso", "--allow-local-ai"]).unwrap();
        assert!(cfg.allow_local_ai);
    }

    #[test]
    fn trusted_proxy_flag() {
        let cfg = Config::try_parse_from(["gesso", "--trusted-proxy", "192.0.2.1"]).unwrap();
        assert_eq!(
            cfg.trusted_proxy,
            Some("192.0.2.1".parse::<TrustedProxies>().unwrap())
        );
    }

    #[test]
    fn trusted_proxy_accepts_cidr_lists() {
        let cfg = Config::try_parse_from([
            "gesso",
            "--trusted-proxy",
            "10.0.0.0/8, 172.16.0.0/12,192.0.2.1",
        ])
        .unwrap();
        let nets = cfg.trusted_proxy.as_ref().unwrap();
        assert!(nets.contains("10.9.8.7".parse().unwrap()));
        assert!(nets.contains("172.20.0.1".parse().unwrap()));
        assert!(nets.contains("192.0.2.1".parse().unwrap()));
        assert!(!nets.contains("11.0.0.1".parse().unwrap()));
        assert!(!nets.contains("192.0.2.2".parse().unwrap()));
        let v6: TrustedProxies = "2001:db8::/32".parse().unwrap();
        assert!(v6.contains("2001:db8::1".parse().unwrap()));
        assert!(!v6.contains("2001:db9::1".parse().unwrap()));
    }

    #[test]
    fn creates_data_dir_and_uploads() {
        let mut raw = [0u8; 8];
        getrandom::fill(&mut raw).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "gesso-cfg-{}-{:x}",
            std::process::id(),
            u64::from_le_bytes(raw)
        ));
        let cfg = Config {
            data_dir: dir.clone(),
            database_url: None,
            ..test_config()
        };
        cfg.ensure_data_dirs().unwrap();
        assert!(dir.is_dir());
        assert!(dir.join("uploads").is_dir());
        assert!(dir.join("media").is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir), 0o700);
            // An older version left it readable by everyone.
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            cfg.ensure_data_dirs().unwrap();
            assert_eq!(mode(&dir), 0o700);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_format_flag_works_before_and_after_a_subcommand() {
        assert_eq!(
            Config::try_parse_from(["gesso"]).unwrap().log_format,
            LogFormat::Text
        );
        for args in [
            ["gesso", "--log-format", "json", "backup"],
            ["gesso", "backup", "--log-format", "json"],
        ] {
            let cfg = Config::try_parse_from(args).unwrap();
            assert_eq!(cfg.log_format, LogFormat::Json);
        }
        assert!(Config::try_parse_from(["gesso", "--log-format", "xml"]).is_err());
    }

    #[test]
    fn the_default_database_is_a_path_not_a_url() {
        let cfg = Config {
            data_dir: PathBuf::from("what?/100% data"),
            database_url: None,
            ..test_config()
        };
        let file = cfg.database().file().unwrap();
        assert!(file.is_absolute());
        assert!(file.ends_with("what?/100% data/gesso.db"));
        // The URL form names the same file.
        assert_eq!(Database::Url(cfg.database_url()).file(), Some(file));
    }

    #[tokio::test]
    async fn fresh_start_creates_sqlite_file() {
        let mut raw = [0u8; 8];
        getrandom::fill(&mut raw).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "gesso-db-{}-{:x}",
            std::process::id(),
            u64::from_le_bytes(raw)
        ));
        let cfg = Config {
            data_dir: dir.clone(),
            database_url: None,
            ..test_config()
        };
        cfg.ensure_data_dirs().unwrap();
        assert!(!dir.join("gesso.db").exists());
        let pool = crate::startup::open_database(&cfg).await.unwrap();
        assert!(dir.join("gesso.db").is_file());
        #[cfg(unix)]
        for name in ["gesso.db", "gesso.db-wal", "gesso.db-shm"] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "{name} must be private");
        }
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
