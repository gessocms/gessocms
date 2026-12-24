//! `gesso mcp`: for desktop apps that start a program and talk to it over
//! standard input, with a site on the same computer.
//!
//! It hands each line to `/mcp` and prints the answer. It decides nothing and
//! keeps nothing: rights and limits are those of the key.

use super::words::bridge as say;
use crate::ai::egress::{Feature, ResolverFor};
use crate::config::Secret;
use crate::deploy::http::{send_with, DeployDial, HostPolicy};
use crate::http::is_loopback_host;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::time::Duration;
use url::Url;

/// Longest wait for a site that asks for one. Apps give up themselves.
const MAX_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, clap::Args)]
pub struct McpArgs {
    /// Address for AI apps, as the editor shows it. Has to be on this computer.
    #[arg(
        long,
        env = "GESSO_MCP_URL",
        default_value = "http://127.0.0.1:4848/mcp"
    )]
    pub url: String,

    /// Key for this app, made in the editor under AI apps. Give it in the
    /// environment, where other programs cannot see it. Never logged.
    #[arg(long, env = "GESSO_MCP_KEY", hide_env_values = true)]
    pub key: Option<Secret>,
}

pub async fn run_cli(args: McpArgs) -> Result<(), Box<dyn std::error::Error>> {
    let url = local(&args.url).ok_or(say::NOT_LOCAL)?;
    let key = args.key.as_ref().and_then(Secret::expose);
    let key = key.ok_or(say::NO_KEY)?.to_owned();
    loop {
        let line = tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line).map(|_| line)
        })
        .await??;
        if line.is_empty() {
            return Ok(());
        }
        if let Some(answer) = pass(&url, &key, line.trim()).await {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{answer}")?;
            out.flush()?;
        }
    }
}

/// The address with the number of this computer in place of its name.
fn local(raw: &str) -> Option<String> {
    let mut url = Url::parse(raw).ok()?;
    if url.scheme() != "http" || !url.host_str().is_some_and(is_loopback_host) {
        return None;
    }
    if url.host_str() == Some("localhost") {
        url.set_host(Some("127.0.0.1")).ok()?;
    }
    Some(url.into())
}

/// The answer to one message on one line, or nothing for a notification.
async fn pass(url: &str, key: &str, line: &str) -> Option<String> {
    if line.is_empty() {
        return None;
    }
    let message: Value = serde_json::from_str(line).unwrap_or(Value::Null);
    let token = format!("Bearer {key}");
    let mut headers = vec![
        ("Authorization", token.as_str()),
        ("Content-Type", "application/json"),
        ("Accept", "application/json"),
    ];
    // Over HTTP the current revision repeats these in headers.
    let params = &message["params"];
    let version = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
    let encoded;
    if let Some(version) = version {
        headers.push(("MCP-Protocol-Version", version));
        headers.push(("Mcp-Method", message["method"].as_str().unwrap_or_default()));
        if let Some(name) = params["name"].as_str() {
            use base64::Engine;
            let name = base64::engine::general_purpose::STANDARD.encode(name);
            encoded = format!("=?base64?{name}?=");
            headers.push(("Mcp-Name", &encoded));
        }
    }
    let resolver = ResolverFor::feature(Feature::Bridge);
    let send = || {
        send_with(
            url,
            "POST",
            &headers,
            line.as_bytes(),
            HostPolicy::Open,
            true,
            &resolver,
            &DeployDial,
        )
    };
    let mut sent = send().await;
    if let Ok(reply) = &sent {
        if reply.status == 429 {
            let seconds = reply.header("retry-after").and_then(|s| s.parse().ok());
            let wait = Duration::from_secs(seconds.unwrap_or(1)).min(MAX_WAIT);
            tokio::time::sleep(wait).await;
            sent = send().await;
        }
    }
    let failed = |text: &str| failure(&message, text).map(|answer| answer.to_string());
    match sent {
        Ok(reply) if reply.status == 202 => None,
        Ok(reply) if reply.status == 401 => failed(say::KEY_ENDED),
        Ok(reply) if reply.status == 429 => failed(say::TOO_MANY),
        // One line, whatever the server sends.
        Ok(reply) => match serde_json::from_slice::<Value>(&reply.body) {
            // Several messages at once have a list of answers.
            Ok(answer) if answer["jsonrpc"] == "2.0" || answer[0]["jsonrpc"] == "2.0" => {
                Some(answer.to_string())
            }
            _ if reply.status >= 500 => failed(say::BUSY),
            _ => failed(say::ODD),
        },
        Err(_) => failed(say::SILENT),
    }
}

/// An error for a message that waits for an answer. For several at once it is
/// a list with one for each that does.
fn failure(message: &Value, text: &str) -> Option<Value> {
    let one = |message: &Value| {
        let id = message.get("id").filter(|id| !id.is_null())?;
        let error = json!({ "code": -32603, "message": text });
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }))
    };
    let Some(several) = message.as_array() else {
        return one(message);
    };
    let answers: Vec<Value> = several.iter().filter_map(one).collect();
    (!answers.is_empty()).then_some(Value::Array(answers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect::tests::key;
    use crate::testkit::App;
    use gesso_db::connections::Level;

    #[test]
    fn only_an_address_on_this_computer_is_used() {
        let to = |raw| local(raw);
        assert_eq!(
            to("http://localhost:4848/mcp").as_deref(),
            Some("http://127.0.0.1:4848/mcp")
        );
        assert!(to("http://[::1]:4848/mcp").is_some());
        for raw in ["http://studio.test/mcp", "https://localhost/mcp", "mcp"] {
            assert_eq!(to(raw), None, "{raw}");
        }
    }

    #[tokio::test]
    async fn lines_go_to_the_site_and_come_back() {
        let app = App::new().await;
        let key = key(&app, "owner", Level::Look).await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let router = crate::http::app_for_test(app.state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, router).await });
        let send = async |key: &str, message: Value| {
            let answer = pass(&url, key, &message.to_string()).await;
            answer.map(|line| {
                assert!(!line.contains('\n'));
                serde_json::from_str::<Value>(&line).unwrap()
            })
        };
        let hello = json!({
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": "2025-11-25", "capabilities": {} },
        });
        let answer = send(&key, hello).await.unwrap();
        assert_eq!(answer["result"]["protocolVersion"], "2025-11-25");
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert_eq!(send(&key, ready).await, None);
        let call = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "get_site", "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {},
            } },
        });
        let answer = send(&key, call.clone()).await.unwrap();
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("site \"Studio\""));
        let answer = send("gso_that-is-not-there-at-all", call.clone()).await;
        assert_eq!(answer.unwrap()["error"]["message"], say::KEY_ENDED);
        assert!(pass(&url, &key, "").await.is_none());
        server.abort();
        let _ = server.await;
        let answer = send(&key, call).await.unwrap();
        assert_eq!(answer["id"], 1);
        assert_eq!(answer["error"]["message"], say::SILENT);
    }

    /// Answers each connection with the next of these, and counts them.
    async fn answers(replies: Vec<String>) -> (String, tokio::task::JoinHandle<usize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let served = tokio::spawn(async move {
            let mut served = 0;
            for reply in replies {
                let next = tokio::time::timeout(Duration::from_secs(3), listener.accept());
                let Ok(Ok((mut stream, _))) = next.await else {
                    break;
                };
                served += 1;
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request).await;
                let _ = stream.write_all(reply.as_bytes()).await;
            }
            served
        });
        (url, served)
    }

    fn reply(status: &str, body: &str) -> String {
        let length = body.len();
        format!("HTTP/1.1 {status} X\r\nRetry-After: 1\r\nContent-Length: {length}\r\n\r\n{body}")
    }

    #[tokio::test]
    async fn a_busy_site_is_asked_once_more_and_named_as_what_it_is() {
        let busy = || reply("429", r#"{"error":"rate_limited"}"#);
        let fine = reply("200", r#"{"jsonrpc":"2.0","id":1,"result":{}}"#);
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let message = |line: Option<String>| {
            let line: Value = serde_json::from_str(&line.unwrap()).unwrap();
            line["error"]["message"].clone()
        };
        let (url, served) = answers(vec![busy(), fine]).await;
        let began = std::time::Instant::now();
        let line = pass(&url, "key", ping).await.unwrap();
        assert!(line.contains("\"result\""), "{line}");
        assert!(began.elapsed() >= Duration::from_secs(1));
        assert_eq!(served.await.unwrap(), 2);

        let (url, served) = answers(vec![busy(), busy()]).await;
        assert_eq!(message(pass(&url, "key", ping).await), say::TOO_MANY);
        assert_eq!(served.await.unwrap(), 2);

        let (url, _) = answers(vec![reply("503", r#"{"error":"busy"}"#)]).await;
        assert_eq!(message(pass(&url, "key", ping).await), say::BUSY);
        let (url, _) = answers(vec![reply("404", "<html>")]).await;
        assert_eq!(message(pass(&url, "key", ping).await), say::ODD);

        // Several at once: each that waits hears it, in one list.
        let several = r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},
            {"jsonrpc":"2.0","method":"notifications/initialized"},
            {"jsonrpc":"2.0","id":"b","method":"ping"}]"#;
        let (nobody, served) = answers(vec![]).await;
        served.await.unwrap();
        for (replies, text) in [
            (vec![reply("401", "{}")], say::KEY_ENDED),
            (vec![busy(), busy()], say::TOO_MANY),
            (vec![reply("503", "{}")], say::BUSY),
            (vec![reply("404", "<html>")], say::ODD),
            (vec![], say::SILENT),
        ] {
            let url = match replies.is_empty() {
                true => nobody.clone(),
                false => answers(replies).await.0,
            };
            let line = pass(&url, "key", several).await.unwrap();
            assert!(!line.contains('\n'));
            let error = json!({ "code": -32603, "message": text });
            assert_eq!(
                serde_json::from_str::<Value>(&line).unwrap(),
                json!([
                    { "jsonrpc": "2.0", "id": 1, "error": error },
                    { "jsonrpc": "2.0", "id": "b", "error": error },
                ])
            );
        }
        let ready = r#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#;
        assert_eq!(pass(&nobody, "key", ready).await, None);

        // The answer to several messages at once.
        let many = r#"[{"jsonrpc":"2.0","id":1,"result":{}}]"#;
        let (url, _) = answers(vec![reply("200", many)]).await;
        let line = pass(&url, "key", &format!("[{ping}]")).await.unwrap();
        let line: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(line[0]["result"], json!({}));
    }

    #[test]
    fn without_a_key_it_says_where_one_comes_from() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(flatten)]
            args: McpArgs,
        }
        let args = Cli::try_parse_from(["mcp"]).map(|cli| cli.args.key);
        assert!(args.is_ok_and(|key| key.is_none()));
        assert!(say::NO_KEY.contains("GESSO_MCP_KEY"));
    }
}
