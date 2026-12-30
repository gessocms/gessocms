//! Outgoing mail via Resend or SMTP, for form responses and site notifications.

use super::fields::Field;
use super::settings::{Secrets, Settings};
use crate::ai::egress::{self, is_blocked_ip, EgressError, LiveDial, Policy, Resolve, ResolverFor};
use crate::ai::names;
use crate::config::Secret;
use crate::host::{ServerMail, Way};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use zeroize::Zeroizing;

const RESEND_URL: &str = "https://api.resend.com/emails";
pub(crate) const RESEND_HOSTS: &[&str] = &["api.resend.com"];
const SMTP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub enum MailError {
    Config,
    /// A saved credential cannot be opened with the current server key.
    Locked,
    Blocked,
    Network,
    Smtp(&'static str),
    /// The mail server was not asked.
    Busy,
}

impl std::fmt::Display for MailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Config => "mail is not configured",
            Self::Locked => "the saved mail password cannot be opened, enter it again",
            Self::Blocked => "mail host is not allowed",
            Self::Network => "mail request failed",
            Self::Smtp(msg) => msg,
            Self::Busy => names::BUSY,
        })
    }
}

impl From<EgressError> for MailError {
    fn from(err: EgressError) -> Self {
        match err {
            EgressError::Busy => Self::Busy,
            _ => Self::Network,
        }
    }
}

/// One configured mail server, with its credentials opened. Never logged.
pub struct Mailer {
    from: String,
    transport: Transport,
}

enum Transport {
    Resend {
        key: Zeroizing<String>,
    },
    Smtp {
        host: String,
        port: u16,
        username: String,
        password: Zeroizing<String>,
        reach: Reach,
    },
}

/// Which mail servers may be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Somebody chose it in the editor.
    Public,
    /// Whoever runs this server chose it, so it may stand in the same network.
    /// Only there it may be spoken to without encryption.
    Near { plain: bool },
}

impl Mailer {
    /// The mail of the whole server.
    pub fn server(mail: ServerMail<'_>) -> Self {
        let open = |secret: &Secret| Zeroizing::new(secret.expose().unwrap_or_default().to_owned());
        Self {
            from: mail.from.to_owned(),
            transport: match mail.way {
                Way::Resend { key } => Transport::Resend { key: open(key) },
                Way::Smtp {
                    host,
                    port,
                    username,
                    password,
                    plain,
                } => Transport::Smtp {
                    host: host.to_owned(),
                    port,
                    username: username.to_owned(),
                    password: open(password),
                    reach: Reach::Near { plain },
                },
            },
        }
    }

    /// `None` when no mail server is set up.
    pub fn open(settings: &Settings, secrets: &Secrets<'_>) -> Result<Option<Self>, MailError> {
        if !settings.has_mail_server() {
            return Ok(None);
        }
        let open = |field, stored: &str| {
            secrets
                .open(field, stored)
                .map(Zeroizing::new)
                .map_err(|_| MailError::Locked)
        };
        let host = settings.smtp_host.trim();
        let transport = if host.is_empty() {
            Transport::Resend {
                key: open("resendApiKey", &settings.resend_api_key)?,
            }
        } else {
            Transport::Smtp {
                host: host.to_owned(),
                port: settings.smtp_port.unwrap_or(587),
                username: settings.smtp_username.trim().to_owned(),
                password: open("smtpPassword", &settings.smtp_password)?,
                reach: Reach::Public,
            }
        };
        let from = settings.notify_from.trim();
        Ok(Some(Self {
            from: if super::fields::valid_email(from) {
                from.to_owned()
            } else {
                "forms@localhost".into()
            },
            transport,
        }))
    }

    /// `names` finds the mail server for whoever sends.
    pub async fn send(
        &self,
        names: &ResolverFor,
        to: &str,
        subject: &str,
        text: &str,
    ) -> Result<(), MailError> {
        if !super::fields::valid_email(to) || to.contains(['<', '>']) {
            return Err(MailError::Config);
        }
        match &self.transport {
            Transport::Resend { key } => {
                send_resend(names, key, &self.from, to, subject, text).await
            }
            Transport::Smtp {
                host,
                port,
                username,
                password,
                reach,
            } => {
                let login = (username.as_str(), password.as_str());
                let mail = Envelope {
                    from: &self.from,
                    to,
                    message: &rfc822(&self.from, to, subject, text)?,
                };
                send_smtp(names, (host, *port, *reach), login, &mail).await
            }
        }
    }
}

struct Envelope<'a> {
    from: &'a str,
    to: &'a str,
    message: &'a str,
}

pub fn build_body(title: &str, fields: &[Field], answers: &[String]) -> (String, String) {
    let subject = format!("New response: {title}");
    let mut text = format!("A new response was submitted to {title}.\n\n");
    for (field, answer) in fields.iter().zip(answers.iter()) {
        text.push_str(&field.label);
        text.push_str(": ");
        text.push_str(answer);
        text.push('\n');
    }
    (subject, text)
}

async fn send_resend(
    names: &ResolverFor,
    key: &str,
    from: &str,
    to: &str,
    subject: &str,
    text: &str,
) -> Result<(), MailError> {
    let key = key.trim();
    if key.is_empty() || key.bytes().any(|b| b == b'\r' || b == b'\n') {
        return Err(MailError::Config);
    }
    let payload = serde_json::json!({
        "from": from,
        "to": [to],
        "subject": subject,
        "text": text,
    });
    let body = serde_json::to_vec(&payload).map_err(|_| MailError::Network)?;
    let auth = format!("Bearer {key}");
    egress::post_json(
        RESEND_URL,
        &[("Authorization", auth.as_str())],
        &body,
        &Policy::Allowlist(RESEND_HOSTS),
        names,
        &LiveDial,
    )
    .await?;
    Ok(())
}

async fn send_smtp(
    names: &ResolverFor,
    (host, port, reach): (&str, u16, Reach),
    login: (&str, &str),
    mail: &Envelope<'_>,
) -> Result<(), MailError> {
    if host.is_empty() || host.contains(['/', ' ', '\r', '\n']) || port == 0 {
        return Err(MailError::Config);
    }
    let addr = names
        .lookup(host, port)
        .await?
        .into_iter()
        .find(|ip| !is_blocked_ip(*ip) || (reach != Reach::Public && egress::is_near(*ip)))
        .ok_or(MailError::Blocked)?;
    let plain = reach == Reach::Near { plain: true };
    if plain && !egress::is_near(addr) {
        return Err(MailError::Config);
    }
    let stream = tokio::time::timeout(
        SMTP_TIMEOUT,
        crate::outbound::connect(SocketAddr::new(addr, port)),
    )
    .await
    .map_err(|_| MailError::Network)?
    .map_err(egress::broken)?;
    let _ = stream.set_nodelay(true);
    if plain {
        smtp_session(stream, host, login, mail, true).await
    } else if port == 465 {
        let tls = wrap_tls(host, stream).await?;
        smtp_session(tls, host, login, mail, true).await
    } else {
        smtp_starttls(stream, host, login, mail).await
    }
}

async fn wrap_tls(
    host: &str,
    stream: TcpStream,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, MailError> {
    let name =
        rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| MailError::Config)?;
    let config = egress::tls_config().map_err(|_| MailError::Network)?;
    tokio::time::timeout(
        SMTP_TIMEOUT,
        TlsConnector::from(config).connect(name, stream),
    )
    .await
    .map_err(|_| MailError::Network)?
    .map_err(|_| MailError::Network)
}

async fn smtp_starttls(
    stream: TcpStream,
    host: &str,
    login: (&str, &str),
    mail: &Envelope<'_>,
) -> Result<(), MailError> {
    let mut stream = BufReader::new(stream);
    expect(&mut stream, 220).await?;
    write_line(&mut stream, &format!("EHLO {host}")).await?;
    expect(&mut stream, 250).await?;
    write_line(&mut stream, "STARTTLS").await?;
    expect(&mut stream, 220).await?;
    let tcp = stream.into_inner();
    let tls = wrap_tls(host, tcp).await?;
    smtp_session(tls, host, login, mail, false).await
}

async fn smtp_session<S>(
    stream: S,
    host: &str,
    (user, pass): (&str, &str),
    mail: &Envelope<'_>,
    read_banner: bool,
) -> Result<(), MailError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut stream = BufReader::new(stream);
    if read_banner {
        expect(&mut stream, 220).await?;
    }
    write_line(&mut stream, &format!("EHLO {host}")).await?;
    expect(&mut stream, 250).await?;
    if !user.is_empty() {
        write_line(&mut stream, "AUTH LOGIN").await?;
        expect(&mut stream, 334).await?;
        write_line(&mut stream, &b64(user)).await?;
        expect(&mut stream, 334).await?;
        write_line(&mut stream, &b64(pass)).await?;
        expect(&mut stream, 235).await?;
    }
    write_line(&mut stream, &format!("MAIL FROM:<{}>", mail.from)).await?;
    expect(&mut stream, 250).await?;
    write_line(&mut stream, &format!("RCPT TO:<{}>", mail.to)).await?;
    expect(&mut stream, 250).await?;
    write_line(&mut stream, "DATA").await?;
    expect(&mut stream, 354).await?;
    tokio::time::timeout(SMTP_TIMEOUT, async {
        stream
            .get_mut()
            .write_all(mail.message.as_bytes())
            .await
            .map_err(|_| MailError::Network)?;
        stream
            .get_mut()
            .write_all(b".\r\n")
            .await
            .map_err(|_| MailError::Network)?;
        stream
            .get_mut()
            .flush()
            .await
            .map_err(|_| MailError::Network)
    })
    .await
    .map_err(|_| MailError::Network)?
    .map_err(|_| MailError::Network)?;
    expect(&mut stream, 250).await?;
    let _ = write_line(&mut stream, "QUIT").await;
    Ok(())
}

async fn write_line<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    stream: &mut BufReader<S>,
    line: &str,
) -> Result<(), MailError> {
    if line.bytes().any(|b| b == b'\r' || b == b'\n') {
        return Err(MailError::Config);
    }
    tokio::time::timeout(SMTP_TIMEOUT, async {
        stream
            .get_mut()
            .write_all(line.as_bytes())
            .await
            .map_err(|_| MailError::Network)?;
        stream
            .get_mut()
            .write_all(b"\r\n")
            .await
            .map_err(|_| MailError::Network)?;
        stream
            .get_mut()
            .flush()
            .await
            .map_err(|_| MailError::Network)
    })
    .await
    .map_err(|_| MailError::Network)?
}

async fn expect<S: tokio::io::AsyncRead + Unpin>(
    stream: &mut BufReader<S>,
    want: u16,
) -> Result<(), MailError> {
    let last = loop {
        let mut line = String::new();
        let n = tokio::time::timeout(SMTP_TIMEOUT, stream.read_line(&mut line))
            .await
            .map_err(|_| MailError::Network)?
            .map_err(|_| MailError::Network)?;
        if n == 0 {
            return Err(MailError::Smtp("mail server closed the connection"));
        }
        if line.len() < 4 {
            return Err(MailError::Smtp("mail server sent an invalid reply"));
        }
        let code: u16 = line[..3]
            .parse()
            .map_err(|_| MailError::Smtp("mail server sent an invalid reply"))?;
        if line.as_bytes().get(3) != Some(&b'-') {
            break code;
        }
    };
    if last == want {
        Ok(())
    } else {
        Err(MailError::Smtp("mail server rejected the message"))
    }
}

fn b64(value: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(value.as_bytes())
}

/// The whole message. Without its own date and number many mail servers take it
/// for spam, and nobody can find it in their logs.
fn rfc822(from: &str, to: &str, subject: &str, text: &str) -> Result<String, MailError> {
    let now = gesso_db::now_ms();
    let seconds = now.div_euclid(1000).rem_euclid(86_400);
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let day = crate::render::iso_date(now);
    let date = gesso_render::rfc822(&format!("{day}T{hour:02}:{minute:02}:{second:02}Z"));
    let date = date.ok_or(MailError::Config)?.replace("GMT", "+0000");
    let mut number = [0u8; 16];
    getrandom::fill(&mut number).map_err(|_| MailError::Config)?;
    let number = u128::from_be_bytes(number);
    let host = from.rsplit_once('@').map_or("localhost", |(_, host)| host);
    let subject = header_text(subject);
    // A mail has no line end but these two together, and some servers take one
    // of them alone for a line end of their own.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut body = text.replace('\n', "\r\n");
    if !body.ends_with("\r\n") {
        body.push_str("\r\n");
    }
    body = body.replace("\r\n.", "\r\n..");
    if body.starts_with('.') {
        body.insert(0, '.');
    }
    Ok(format!("Date: {date}\r\nMessage-ID: <{number:032x}@{host}>\r\nFrom: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body}"))
}

/// Header values are ASCII. Other text is sent as RFC 2047 encoded words, each
/// short enough for the 75-character limit.
fn header_text(value: &str) -> String {
    let value = value.replace(['\r', '\n'], " ");
    if value.is_ascii() {
        return value;
    }
    let mut words = vec![String::new()];
    for c in value.chars() {
        if words
            .last()
            .is_some_and(|word| word.len() + c.len_utf8() > 42)
        {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut() {
            word.push(c);
        }
    }
    words
        .iter()
        .map(|word| format!("=?UTF-8?B?{}?=", b64(word)))
        .collect::<Vec<_>>()
        .join("\r\n ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forms::fields::{Field, Kind};

    #[test]
    fn builds_a_plain_text_body() {
        let fields = [Field {
            label: "Email".into(),
            kind: Kind::Email,
            required: true,
            options: vec![],
        }];
        let (subject, text) = build_body("Studio", &fields, &["a@b.test".into()]);
        assert_eq!(subject, "New response: Studio");
        assert!(text.contains("Email: a@b.test"));
    }

    #[test]
    fn dots_at_line_start_are_stuffed() {
        let msg = rfc822("a@b.test", "c@d.test", "Hi", "hello\n.\nthere").unwrap();
        assert!(msg.contains("\r\n..\r\n"));
        let msg = rfc822("a@b.test", "c@d.test", "Hi", ".\nthere").unwrap();
        assert!(msg.ends_with("\r\n\r\n..\r\nthere\r\n"));
    }

    #[test]
    fn every_line_ends_the_same_way() {
        let text = "one\r\ntwo\rthree\n.four\r.five\r\n\r\rsix\r";
        let msg = rfc822("a@b.test", "c@d.test", "Hi", text).unwrap();
        let (_, body) = msg.split_once("\r\n\r\n").unwrap();
        assert_eq!(
            body,
            "one\r\ntwo\r\nthree\r\n..four\r\n..five\r\n\r\n\r\nsix\r\n"
        );
        assert!(!msg.replace("\r\n", "").contains(['\r', '\n']));
    }

    #[test]
    fn subjects_cannot_add_headers_and_keep_other_languages() {
        let msg = rfc822("a@b.test", "c@d.test", "Hi\r\nBcc: x@y.test", "t").unwrap();
        assert!(msg.contains("Subject: Hi  Bcc: x@y.test\r\n"));
        let msg = rfc822("a@b.test", "c@d.test", "Revis\u{e3}o", "t").unwrap();
        assert!(msg.contains("Subject: =?UTF-8?B?UmV2aXPDo28=?=\r\n"));
    }

    #[tokio::test]
    async fn smtp_signs_in_and_addresses_only_the_recipient() {
        let (client, server) = tokio::io::duplex(8192);
        let fake = tokio::spawn(async move {
            let mut io = BufReader::new(server);
            let mut seen = Vec::new();
            for reply in [
                "250 hi", "334 u", "334 p", "235 ok", "250 ok", "250 ok", "354 go",
            ] {
                let mut line = String::new();
                io.read_line(&mut line).await.unwrap();
                seen.push(line.trim_end().to_owned());
                let reply = format!("{reply}\r\n");
                io.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
            loop {
                let mut line = String::new();
                io.read_line(&mut line).await.unwrap();
                if line == ".\r\n" {
                    break;
                }
                seen.push(line.trim_end().to_owned());
            }
            io.get_mut().write_all(b"250 queued\r\n").await.unwrap();
            seen
        });
        let mail = Envelope {
            from: "site@studio.test",
            to: "ann@studio.test",
            message: &rfc822("site@studio.test", "ann@studio.test", "Review", "Body").unwrap(),
        };
        smtp_session(
            client,
            "mail.studio.test",
            ("user", "pass word"),
            &mail,
            false,
        )
        .await
        .unwrap();
        let seen = fake.await.unwrap();
        assert_eq!(seen[2], b64("user"));
        assert_eq!(seen[3], b64("pass word"));
        assert_eq!(seen[4], "MAIL FROM:<site@studio.test>");
        assert_eq!(seen[5], "RCPT TO:<ann@studio.test>");
        assert!(seen.contains(&"Body".to_owned()));
        let of = |name: &str| {
            let mut all = seen.iter().filter_map(|line| line.strip_prefix(name));
            let first = all.next().unwrap().to_owned();
            assert_eq!(all.next(), None, "{name} is there once");
            first
        };
        // `Sun, 27 Dec 2026 09:30:05 +0000`
        let date = of("Date: ");
        assert_eq!((date.len(), &date[25..]), (31, " +0000"), "{date}");
        let year = &crate::render::iso_date(gesso_db::now_ms())[..4];
        assert_eq!(&date[12..16], year, "{date}");
        let number = of("Message-ID: ");
        let number = number.strip_prefix('<').unwrap();
        let number = number.strip_suffix("@studio.test>").unwrap();
        assert_eq!(number.len(), 32);
        assert_ne!(number, "0".repeat(32));
    }
}
