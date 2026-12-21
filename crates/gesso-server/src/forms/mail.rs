//! Asynchronous submission mail via Resend or SMTP.

use super::fields::Field;
use super::Settings;
use crate::ai::egress::{self, is_blocked_ip, LiveDial, Policy, SystemResolver};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

const RESEND_URL: &str = "https://api.resend.com/emails";
const RESEND_HOSTS: &[&str] = &["api.resend.com"];
const SMTP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub enum MailError {
    Config,
    Blocked,
    Network,
    Smtp(&'static str),
}

impl std::fmt::Display for MailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Config => "mail is not configured",
            Self::Blocked => "mail host is not allowed",
            Self::Network => "mail request failed",
            Self::Smtp(msg) => msg,
        })
    }
}

pub fn enabled(settings: &Settings) -> bool {
    !settings.notify_email.trim().is_empty()
        && (!settings.resend_api_key.is_empty() || !settings.smtp_host.trim().is_empty())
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

pub async fn send(
    settings: &Settings,
    title: &str,
    fields: &[Field],
    answers: &[String],
) -> Result<(), MailError> {
    if !enabled(settings) {
        return Err(MailError::Config);
    }
    let (subject, text) = build_body(title, fields, answers);
    let from = from_address(settings);
    if !settings.smtp_host.trim().is_empty() {
        send_smtp(settings, &from, &subject, &text).await
    } else {
        send_resend(settings, &from, &subject, &text).await
    }
}

fn from_address(settings: &Settings) -> String {
    let from = settings.notify_from.trim();
    if super::fields::valid_email(from) {
        from.to_owned()
    } else {
        "forms@localhost".into()
    }
}

async fn send_resend(
    settings: &Settings,
    from: &str,
    subject: &str,
    text: &str,
) -> Result<(), MailError> {
    let key = settings.resend_api_key.trim();
    if key.is_empty() || key.bytes().any(|b| b == b'\r' || b == b'\n') {
        return Err(MailError::Config);
    }
    let payload = serde_json::json!({
        "from": from,
        "to": [settings.notify_email.trim()],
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
        &SystemResolver,
        &LiveDial,
    )
    .await
    .map_err(|_| MailError::Network)?;
    Ok(())
}

async fn send_smtp(
    settings: &Settings,
    from: &str,
    subject: &str,
    text: &str,
) -> Result<(), MailError> {
    let host = settings.smtp_host.trim();
    if host.is_empty() || host.contains(['/', ' ', '\r', '\n']) {
        return Err(MailError::Config);
    }
    let port = settings.smtp_port.unwrap_or(587);
    if port == 0 {
        return Err(MailError::Config);
    }
    let looked = tokio::time::timeout(SMTP_TIMEOUT, tokio::net::lookup_host((host, port)))
        .await
        .map_err(|_| MailError::Network)?
        .map_err(|_| MailError::Network)?;
    let addr = looked
        .map(|addr| addr.ip().to_canonical())
        .find(|ip| !is_blocked_ip(*ip))
        .ok_or(MailError::Blocked)?;
    let stream = tokio::time::timeout(
        SMTP_TIMEOUT,
        TcpStream::connect(SocketAddr::new(addr, port)),
    )
    .await
    .map_err(|_| MailError::Network)?
    .map_err(|_| MailError::Network)?;
    let _ = stream.set_nodelay(true);
    let message = rfc822(from, settings.notify_email.trim(), subject, text);
    if port == 465 {
        let tls = wrap_tls(host, stream).await?;
        smtp_session(tls, settings, from, &message, true).await
    } else {
        smtp_starttls(stream, host, settings, from, &message).await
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
    settings: &Settings,
    from: &str,
    message: &str,
) -> Result<(), MailError> {
    let mut stream = BufReader::new(stream);
    expect(&mut stream, 220).await?;
    write_line(&mut stream, &format!("EHLO {host}")).await?;
    expect(&mut stream, 250).await?;
    write_line(&mut stream, "STARTTLS").await?;
    expect(&mut stream, 220).await?;
    let tcp = stream.into_inner();
    let tls = wrap_tls(host, tcp).await?;
    smtp_session(tls, settings, from, message, false).await
}

async fn smtp_session<S>(
    stream: S,
    settings: &Settings,
    from: &str,
    message: &str,
    read_banner: bool,
) -> Result<(), MailError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let host = settings.smtp_host.trim();
    let mut stream = BufReader::new(stream);
    if read_banner {
        expect(&mut stream, 220).await?;
    }
    write_line(&mut stream, &format!("EHLO {host}")).await?;
    expect(&mut stream, 250).await?;
    let user = settings.smtp_username.trim();
    let pass = settings.smtp_password.as_str();
    if !user.is_empty() {
        write_line(&mut stream, "AUTH LOGIN").await?;
        expect(&mut stream, 334).await?;
        write_line(&mut stream, &b64(user)).await?;
        expect(&mut stream, 334).await?;
        write_line(&mut stream, &b64(pass)).await?;
        expect(&mut stream, 235).await?;
    }
    write_line(&mut stream, &format!("MAIL FROM:<{from}>")).await?;
    expect(&mut stream, 250).await?;
    write_line(
        &mut stream,
        &format!("RCPT TO:<{}>", settings.notify_email.trim()),
    )
    .await?;
    expect(&mut stream, 250).await?;
    write_line(&mut stream, "DATA").await?;
    expect(&mut stream, 354).await?;
    tokio::time::timeout(SMTP_TIMEOUT, async {
        stream
            .get_mut()
            .write_all(message.as_bytes())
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

fn rfc822(from: &str, to: &str, subject: &str, text: &str) -> String {
    let subject = subject.replace(['\r', '\n'], " ");
    let mut body = text.replace('\n', "\r\n");
    if !body.ends_with("\r\n") {
        body.push_str("\r\n");
    }
    body = body.replace("\r\n.", "\r\n..");
    format!("From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}")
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
        let msg = rfc822("a@b.test", "c@d.test", "Hi", "hello\n.\nthere");
        assert!(msg.contains("\r\n..\r\n"));
    }
}
