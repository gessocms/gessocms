//! The one door to other computers. Everything that leaves this process
//! (imports, mail, webhooks, deploys, AI, fonts) asks for its connection here,
//! so that `gesso --demo` can keep the door shut.

use std::io;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::net::TcpStream;

static SHUT: AtomicBool = AtomicBool::new(false);

/// Nothing leaves this process from here on, not even a question for a name.
pub(crate) fn shut() {
    SHUT.store(true, Ordering::Relaxed);
}

fn open() -> io::Result<()> {
    match SHUT.load(Ordering::Relaxed) {
        true => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the demo makes no connections",
        )),
        false => Ok(()),
    }
}

pub(crate) async fn connect(addr: SocketAddr) -> io::Result<TcpStream> {
    open()?;
    TcpStream::connect(addr).await
}

/// Blocks for as long as the name servers take. Only for [`crate::ai::names`].
pub(crate) fn lookup(host: &str) -> io::Result<Vec<IpAddr>> {
    open()?;
    let found = (host, 0).to_socket_addrs()?;
    Ok(found.map(|found| found.ip()).collect())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }

    #[test]
    fn nothing_connects_around_this_module() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&src, &mut files);
        assert!(files.len() > 50);
        for file in files {
            let name = file.strip_prefix(&src).unwrap().display().to_string();
            if name == "outbound.rs" || name.contains("test") {
                continue;
            }
            let text = fs::read_to_string(&file).unwrap();
            let shipped = text.split("#[cfg(test)]\nmod ").next().unwrap();
            for call in [
                "TcpStream::connect(",
                "TcpSocket::",
                "UdpSocket::",
                "lookup_host((",
                "net::lookup_host(",
                "to_socket_addrs(",
                "Command::new(",
            ] {
                assert!(
                    !shipped.contains(call),
                    "{name} uses {call}. Use crate::outbound, or `gesso --demo` can no longer promise that it sends nothing out"
                );
            }
        }
    }
}
