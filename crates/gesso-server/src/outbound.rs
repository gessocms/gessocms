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

/// To say why nothing was reached.
pub(crate) fn is_shut() -> bool {
    SHUT.load(Ordering::Relaxed)
}

fn open() -> io::Result<()> {
    match is_shut() {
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

/// The code of a file without what only tests have, for tests that read code.
/// Every such item goes, wherever it stands: what follows it is still read.
#[cfg(test)]
pub(crate) fn shipped(text: &str) -> String {
    let mut out = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim() != "#[cfg(test)]" {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        // rustfmt puts the end of an item below its beginning.
        let indent = &line[..line.len() - line.trim_start().len()];
        for line in lines.by_ref() {
            let ours = line.strip_prefix(indent).unwrap_or_default();
            let begins = ours.starts_with([' ', '\t', '#', '/']);
            if !begins && (ours.ends_with([';', ',', '}']) || ours == "})") {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::shipped;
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
    fn only_what_tests_have_is_left_out() {
        let code = "use a;\n#[cfg(test)]\nmod early;\nfn one() {\n    x();\n    #[cfg(test)]\n    hook();\n}\n#[cfg(test)]\n#[path = \"t.rs\"]\npub(crate) mod tests {\n    fn two() {\n        y();\n    }\n}\nstruct S {\n    #[cfg(test)]\n    gate: Gate,\n    kept: u8,\n}\nfn three() {}\n";
        assert_eq!(
            shipped(code),
            "use a;\nfn one() {\n    x();\n}\nstruct S {\n    kept: u8,\n}\nfn three() {}\n"
        );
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
            let shipped = shipped(&text);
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
