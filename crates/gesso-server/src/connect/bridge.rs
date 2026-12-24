//! `gesso mcp`: for desktop apps that start a program and talk to it over
//! standard input, with a site on the same computer.
//!
//! It hands each line to `/mcp` and prints the answer. It decides nothing and
//! keeps nothing: rights and limits are those of the key.

use super::words::bridge as say;
use crate::ai::egress::SystemResolver;
use crate::config::Secret;
use crate::deploy::http::{send_with, DeployDial, HostPolicy};
use crate::http::is_loopback_host;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use url::Url;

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
    pub key: Secret,
}

pub async fn run_cli(args: McpArgs) -> Result<(), Box<dyn std::error::Error>> {
    let url = local(&args.url).ok_or(say::NOT_LOCAL)?;
    let key = args.key.expose().ok_or(say::NO_KEY)?.to_owned();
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
    let sent = send_with(
        url,
        "POST",
        &headers,
        line.as_bytes(),
        HostPolicy::Open,
        true,
        &SystemResolver,
        &DeployDial,
    )
    .await;
    let failed = |text: &str| {
        let id = message.get("id").filter(|id| !id.is_null())?;
        let error = json!({ "code": -32603, "message": text });
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string())
    };
    match sent {
        Ok(reply) if reply.status == 202 => None,
        Ok(reply) if reply.status == 401 => failed(say::KEY_ENDED),
        // One line, whatever the server sends.
        Ok(reply) => match serde_json::from_slice::<Value>(&reply.body) {
            Ok(answer) if answer["jsonrpc"] == "2.0" => Some(answer.to_string()),
            _ => failed(say::ODD),
        },
        Err(_) => failed(say::SILENT),
    }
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
}
