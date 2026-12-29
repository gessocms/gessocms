//! The files in `deploy/` for a server of one's own, and what the docs say about them.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn read(path: &str) -> String {
    fs::read_to_string(format!("{REPO}/{path}")).unwrap()
}

/// The blocks of this kind on a page of the docs.
fn shown(page: &str, kind: &str) -> Vec<String> {
    let text = read(&format!("docs-site/content/{page}"));
    let blocks = text.split("```").skip(1).step_by(2);
    let of = blocks.filter_map(|block| block.strip_prefix(&format!("{kind}\n")));
    of.map(str::to_owned).collect()
}

/// Without what a file says about itself at the top.
fn body(path: &str) -> String {
    let text = read(path);
    let top = text.lines().take_while(|line| line.starts_with('#'));
    let skip = top.count();
    let rest: Vec<&str> = text.lines().skip(skip).collect();
    rest.join("\n").trim().to_owned() + "\n"
}

#[test]
fn the_docs_show_the_files_as_they_are() {
    let page = "run/internet.md";
    assert_eq!(shown(page, "yaml"), [body("deploy/docker-compose.yml")]);
    assert_eq!(shown(page, "caddy"), [body("deploy/Caddyfile")]);
}

/// What is run is what was fetched, and the file for Compose finds it under its name.
#[test]
fn an_image_that_the_docs_run_is_one_that_they_fetch() {
    let blocks = shown("run/install.md", "sh");
    let fetched = blocks
        .iter()
        .find_map(|block| block.strip_prefix("docker pull "));
    let name = fetched.unwrap().trim();
    assert_eq!(name, "ghcr.io/gessocms/gessocms:latest");
    let runs: Vec<&String> = blocks
        .iter()
        .filter(|block| block.starts_with("docker run "))
        .collect();
    assert!(!runs.is_empty());
    for run in runs {
        assert_eq!(run.split_whitespace().last(), Some(name), "{run}");
    }
    assert!(read("deploy/docker-compose.yml").contains("\n    image: gesso:latest\n"));
    for page in ["run/internet.md", "run/update.md"] {
        let steps = shown(page, "sh").concat();
        let way = format!("docker pull {name}\ndocker tag {name} gesso:latest\ndocker compose ");
        assert!(steps.contains(&way), "{page}");
    }
}

/// The image and every file for a host keep to what `deploy/README.md` and the page
/// about security promise.
#[test]
fn the_files_for_hosts_are_as_careful_as_the_docs_say() {
    assert!(read("Dockerfile").contains("\nUSER nonroot:nonroot\n"));
    let walls = [
        "read_only: true",
        "cap_drop: [ALL]",
        "security_opt: [no-new-privileges:true]",
    ];
    let own = read("deploy/docker-compose.yml");
    for wall in walls.iter().chain(&[
        "user: \"65532:65532\"",
        "\"127.0.0.1:${GESSO_PORT:-4848}:4848\"",
    ]) {
        assert!(own.contains(wall), "{wall}");
    }

    // Where the site is kept, how the host asks whether it runs, and the key. CasaOS
    // uses the question that is in the image.
    assert!(read("Dockerfile").contains("\nHEALTHCHECK "));
    let compose = "\"/gesso\", \"--healthcheck\"";
    for (file, keeps) in [
        (
            "docker-compose.yml",
            ["gesso-data:/data", compose, "GESSO_SECRET:"],
        ),
        (
            "coolify/docker-compose.yml",
            ["gesso-data:/data", compose, "GESSO_SECRET="],
        ),
        (
            "casaos/docker-compose.yml",
            ["target: /data", "gessocms:latest", "secret.key"],
        ),
        (
            "fly/fly.toml",
            [
                "destination = \"/data\"",
                "path = \"/healthz\"",
                "fly secrets set GESSO_SECRET=",
            ],
        ),
        (
            "render/render.yaml",
            [
                "mountPath: /data",
                "healthCheckPath: /healthz",
                "key: GESSO_SECRET",
            ],
        ),
        (
            "railway/README.md",
            ["mount path `/data`", "health check", "GESSO_SECRET="],
        ),
    ] {
        let text = read(&format!("deploy/{file}"));
        for one in keeps {
            assert!(text.contains(one), "{file}: {one}");
        }
        if file.ends_with("compose.yml") {
            for wall in walls {
                assert!(text.contains(wall), "{file}: {wall}");
            }
        }
    }
    assert!(read("deploy/railway/railway.json").contains("\"healthcheckPath\": \"/healthz\""));
    // Railway makes a disk only when somebody asks for one.
    let railway = read("deploy/railway/README.md");
    assert!(railway.contains("Without the volume"));
}

fn make_env(dir: &Path, host: &[&str]) -> Output {
    let mut script = Command::new(dir.join("make-env.sh"));
    script.args(host).output().unwrap()
}

/// The key is shown once, kept in a file that only its owner reads, and never replaced.
/// Nobody finds out by a build that is killed: whoever is told to build is told
/// what it takes, and there is a way for less.
#[test]
fn a_page_that_lets_people_build_says_what_it_needs() {
    let mut pages = vec!["README.md".to_owned()];
    for entry in fs::read_dir(Path::new(REPO).join("docs-site/content/run")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        pages.push(format!("docs-site/content/run/{name}"));
    }
    let builds = [
        "cargo build --release",
        "docker build -t",
        "--build -d",
        "docker-compose.yml build",
    ];
    let mut found = Vec::new();
    for page in pages {
        let text = read(&page);
        if builds.iter().any(|build| text.contains(build)) {
            assert!(
                text.contains("8 GB of memory") || text.contains("#what-building-needs"),
                "{page}"
            );
            found.push(page);
        }
    }
    assert!(found.len() >= 4, "{found:?}");
    // The website shows the commands from one file, and its words from one for each language.
    assert!(read("website/src/page.mjs").contains("cargo build --release"));
    for language in ["en", "pt-BR", "es"] {
        let words = read(&format!("website/src/words/{language}.mjs"));
        let note = words.lines().find(|line| line.contains("buildNote:"));
        assert!(note.unwrap().contains("8 GB"), "{language}");
    }

    let lean = read("deploy/lean.toml");
    assert!(lean.contains("lto = \"thin\""));
    assert!(read("Dockerfile").contains("cat /lean.toml >> .cargo/config.toml"));
    assert!(read("deploy/docker-compose.yml").contains("LEAN_BUILD: \"${LEAN_BUILD:-}\""));
}

/// What the image gives to the build of the editor holds every file that it reads.
#[test]
fn the_image_can_build_the_editor() {
    let dockerfile = read("Dockerfile");
    let stage = dockerfile.split("\nFROM ").nth(1).unwrap();
    assert!(stage.contains(" AS editor\n"));
    let whole = stage.contains("\nCOPY crates /src/crates\n");
    // The languages of the editor hold the texts of the starters.
    assert!(stage.contains("\nCOPY templates /src/templates\n"));
    let mut folders = ["editor/src", "editor/plugins"]
        .map(|dir| Path::new(REPO).join(dir))
        .to_vec();
    let mut found = 0;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            if name.contains(".test.") || !(name.ends_with(".ts") || name.ends_with(".tsx")) {
                continue;
            }
            let code = fs::read_to_string(&path).unwrap();
            for part in code.split(" from '").skip(1) {
                let file = part.split(['\'', '?']).next().unwrap();
                if let Some((_, file)) = file.split_once("../crates/") {
                    found += 1;
                    assert!(
                        whole || stage.contains(&format!("crates/{file} ")),
                        "{file}"
                    );
                }
            }
        }
    }
    assert!(found > 10);
}

#[test]
fn the_key_of_a_site_is_written_down_once() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!("{REPO}/deploy/make-env.sh");
    fs::copy(script, dir.path().join("make-env.sh")).unwrap();
    let file = dir.path().join(".env");
    for wrong in [&[][..], &["https://cms.example.com"], &["cms example"]] {
        assert_eq!(make_env(dir.path(), wrong).status.code(), Some(2));
        assert!(!file.exists());
    }

    let made = make_env(dir.path(), &["cms.example.com"]);
    let said = String::from_utf8(made.stdout).unwrap();
    assert!(made.status.success(), "{said}");
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let env = fs::read_to_string(&file).unwrap();
    let value = |name: &str| {
        let line = env.lines().find_map(|line| line.strip_prefix(name));
        line.and_then(|line| line.strip_prefix('=')).unwrap()
    };
    assert_eq!(value("GESSO_ORIGIN"), "https://cms.example.com");
    assert_eq!(value("GESSO_RP_ID"), "cms.example.com");
    let secrets = ["GESSO_SECRET", "GESSO_SETUP_TOKEN", "GESSO_METRICS_TOKEN"].map(value);
    assert!(secrets.iter().all(|secret| secret.len() == 32));
    assert!(secrets[0] != secrets[1] && secrets[1] != secrets[2]);
    assert!(said.contains(&format!("GESSO_SECRET={}", secrets[0])));
    assert!(said.contains(secrets[1]) && !said.contains(secrets[2]));

    let again = make_env(dir.path(), &["cms.example.com"]);
    assert_eq!(again.status.code(), Some(1));
    assert!(again.stdout.is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), env);

    // The Compose file asks for nothing that is not in it, and sends nobody to make a new key.
    let compose = read("deploy/docker-compose.yml");
    let used = compose
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'));
    for part in used.filter_map(|line| Some(line.split_once(": \"${")?.1)) {
        let (name, then) = part.split_once(':').unwrap();
        assert!(env.contains(&format!("\n{name}=")), "{name}");
        if name == "GESSO_SECRET" {
            assert!(then.contains("use the value you saved"), "{then}");
        }
    }
    assert!(!shown("run/internet.md", "sh").concat().contains("export "));
}

/// Each client gets a port, data and keys of its own, and nothing that is there
/// is written over.
#[test]
fn one_more_installation_shares_nothing_with_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("new-site.sh");
    fs::copy(format!("{REPO}/deploy/new-site.sh"), &script).unwrap();
    let run = |names: &[&str]| Command::new(&script).args(names).output().unwrap();
    for wrong in [
        &["cms.one.example"][..],
        &["cms.one.example", "cms.one.example"],
        &["../one", "www.one.example"],
        &["cms.one.example", "https://www.one.example"],
        &["cms.one.example", "www.one.example {"],
    ] {
        assert_eq!(run(wrong).status.code(), Some(2), "{wrong:?}");
    }
    assert!(!dir.path().join("sites").exists());

    // The second and the third differ only in where the dot is.
    let hosts = ["cms.one.example", "cms.a-b.example", "cms-a.b.example"];
    let mut seen = std::collections::BTreeSet::new();
    for (at, host) in hosts.iter().enumerate() {
        let made = run(&[host, &format!("www{at}.example")]);
        assert!(made.status.success(), "{made:?}");
        let said = String::from_utf8(made.stdout).unwrap();
        let folder = dir.path().join("sites").join(host);
        let env = folder.join(".env");
        assert_eq!(
            fs::metadata(&env).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let env = fs::read_to_string(env).unwrap();
        let value = |name: &str| {
            let line = env.lines().find_map(|line| line.strip_prefix(name));
            line.and_then(|line| line.strip_prefix('='))
                .unwrap()
                .to_owned()
        };
        assert_eq!(value("GESSO_ORIGIN"), format!("https://{host}"));
        assert_eq!(value("GESSO_RP_ID"), *host);
        // 4848 is the port of a site that was set up with make-env.sh.
        assert_eq!(value("GESSO_PORT"), (4849 + at).to_string());
        for own in ["COMPOSE_PROJECT_NAME", "GESSO_SECRET", "GESSO_SETUP_TOKEN"] {
            assert!(seen.insert(value(own)), "{own}");
        }
        assert!(said.contains(&value("GESSO_SECRET")));
        assert!(!said.contains(&value("GESSO_METRICS_TOKEN")));
        let caddy = fs::read_to_string(folder.join("Caddyfile")).unwrap();
        let to = format!("reverse_proxy 127.0.0.1:{}\n", 4849 + at);
        assert_eq!(caddy.matches(&to).count(), 2);

        assert_eq!(run(&[host, "www.example"]).status.code(), Some(1));
        assert_eq!(fs::read_to_string(folder.join(".env")).unwrap(), env);
    }

    // The Compose file reads what the script writes, and git leaves it out.
    let compose = read("deploy/docker-compose.yml");
    assert!(compose.contains("127.0.0.1:${GESSO_PORT:-4848}:4848"));
    assert!(read(".gitignore").contains("\n/deploy/sites/\n"));
}
