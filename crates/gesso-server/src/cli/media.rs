//! `gesso media`.

use super::api::{Api, With};
use super::Done;
use gesso_core::content::new_id;
use serde_json::json;
use std::path::PathBuf;

#[derive(Debug, Clone, clap::Subcommand)]
pub enum MediaCommand {
    /// Put files into the media library and print the id and address of each.
    /// A file that is there already is not added twice.
    Upload {
        #[arg(required = true)]
        file: Vec<PathBuf>,
        /// What the image shows, for people who do not see it.
        #[arg(long)]
        alt: Option<String>,
    },
}

pub(super) async fn run(api: &Api, command: MediaCommand) -> Done<String> {
    let MediaCommand::Upload { file: files, alt } = command;
    if alt.is_some() && files.len() > 1 {
        return Err("--alt describes one image. Upload it by itself.".into());
    }
    let mut out = String::new();
    for path in files {
        let shown = path.display();
        let bytes = std::fs::read(&path).map_err(|err| format!("{shown}: {err}"))?;
        let name = path.file_name().map(|name| name.to_string_lossy());
        let (kind, body) = form(name.as_deref().unwrap_or("file"), &bytes);
        let with = With {
            raw: Some((&kind, &body)),
            ..With::default()
        };
        let sent = api.ask("POST", &["media"], with).await;
        let file = sent.map_err(|err| format!("{shown}: {err}"))?.data();
        let id = file["id"].as_str().unwrap_or_default();
        if let Some(alt) = &alt {
            let body = json!({ "alt": alt });
            api.send("PATCH", &["media", id], &body).await?;
        }
        out += &format!("{id}  {}\n", file["url"].as_str().unwrap_or_default());
    }
    Ok(out)
}

/// A form with one file, with its type.
pub(super) fn form(name: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    let cut = format!("gesso-{}", new_id());
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '"' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut body = format!(
        "--{cut}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{cut}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={cut}"), body)
}
