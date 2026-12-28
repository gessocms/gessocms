#!/usr/bin/env node
// Build the Gesso of a commit for Linux, with the tools, the settings and the steps of
// the Dockerfile, and nothing from the internet: the crates come from the registry of
// this computer (`cargo fetch` puts them there). For run.mjs --linux.
//
//   node program.mjs [--commit HEAD] [--lean] [--out out/gesso-linux] [--cpus 4]
//
// The step that joins the program needs about 8 GB of memory. With --lean it is built as
// LEAN_BUILD=1 does (deploy/lean.toml): good for a trial, and not the program that ships.
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = path.resolve(here, "..");
const { values: flags } = parseArgs({
  options: {
    commit: { type: "string", default: "HEAD" },
    lean: { type: "boolean", default: false },
    out: { type: "string", default: `${here}out/gesso-linux` },
    cpus: { type: "string", default: String(os.cpus().length) },
  },
});
const registry = `${process.env.CARGO_HOME ?? `${os.homedir()}/.cargo`}/registry`;
if (!existsSync(`${registry}/cache`)) throw new Error(`no crates in ${registry}: run "cargo fetch --locked" first`);
const run = (file, args, more) => execFileSync(file, args, { cwd: root, stdio: ["pipe", "inherit", "inherit"], ...more });
const git = (...words) => execFileSync("git", words, { cwd: root, encoding: "utf8" }).trim();
const commit = git("rev-parse", flags.commit);

// The Dockerfile until it takes the source. Names of images that are here already. A
// dead address as proxy: a step that is not in the cache of Docker fails, and loads nothing.
const [tools] = readFileSync(`${root}/Dockerfile`, "utf8").split("\nCOPY Cargo.toml Cargo.lock");
const nowhere = ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"].flatMap((name) => ["--build-arg", `${name}=http://127.0.0.1:9`]);
run("docker", ["build", "--quiet", "--target", "builder", "--tag", "bench/gesso-tools:local", ...nowhere, "--file", "-", "."], { input: tools });

// The files of the commit, and not what lies in the folder.
const folder = mkdtempSync(`${here}out/source-`);
try {
  run("tar", ["-xf", "-", "-C", folder], { input: execFileSync("git", ["archive", commit], { cwd: root, maxBuffer: 1 << 30 }) });
  // Its packages are those of the checkout, so the lock file has to be the same.
  if (readFileSync(`${folder}/editor/package-lock.json`, "utf8") !== readFileSync(`${root}/editor/package-lock.json`, "utf8")) {
    throw new Error("the editor of that commit has other packages: check it out and run npm ci in editor/");
  }
  run("cp", [...(process.platform === "darwin" ? ["-cR"] : ["-R"]), `${root}/editor/node_modules`, `${folder}/editor/node_modules`]);
  run("npm", ["run", "build"], { cwd: `${folder}/editor`, stdio: ["ignore", "ignore", "inherit"] });
  rmSync(`${folder}/editor/node_modules`, { recursive: true });

  mkdirSync(path.dirname(path.resolve(flags.out)), { recursive: true });
  const inside = `
    set -eu
    cp -Rn /registry/cache /registry/index /usr/local/cargo/registry/ || true
    # What the Dockerfile takes. With rust-toolchain.toml, rustup would ask for more tools.
    for part in Cargo.toml Cargo.lock crates .sqlx templates; do cp -R "/source/$part" /src/; done
    mkdir -p /src/editor && cp -R /source/editor/dist /src/editor/
    find /src/crates -name '*.rs' -exec touch {} +
    cargo build --release --locked --offline --target "$(cat /rust-target)" -p gesso ${flags.lean ? "--config /source/deploy/lean.toml" : ""}
    cp "target/$(cat /rust-target)/release/gesso" /tmp/gesso
    readelf -h /tmp/gesso | grep -q 'EXEC (Executable file)'
    ! readelf -l /tmp/gesso | grep -q INTERP
    cat /tmp/gesso >&3`;
  const file = path.resolve(flags.out);
  const target = `bench-gesso-target-${flags.lean ? "lean" : "ships"}`;
  const built = spawnSync("docker", ["run", "--rm", "--pull", "never", "--network", "none", "--cpus", flags.cpus,
    "--env", "CARGO_INCREMENTAL=0", "--env", "SQLX_OFFLINE=true", "--env", "LIBSQLITE3_FLAGS=-DSQLITE_DEFAULT_MEMSTATUS=0",
    "--env", `SOURCE_DATE_EPOCH=${git("show", "-s", "--format=%ct", commit)}`,
    "--volume", `${registry}:/registry:ro`, "--volume", `${folder}:/source:ro`,
    "--volume", "bench-gesso-registry:/usr/local/cargo/registry", "--volume", `${target}:/src/target`,
    "bench/gesso-tools:local", "sh", "-c", `exec 3>&1 1>&2; ${inside}`], { stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1 << 28 });
  if (built.status !== 0) throw new Error(`the build ended with ${built.status ?? built.signal}`);
  writeFileSync(file, built.stdout, { mode: 0o755 });
  const about = {
    commit,
    profile: flags.lean ? "LEAN_BUILD=1, as in deploy/lean.toml, and not the program that ships" : "release, as the Dockerfile builds it",
    sha256: createHash("sha256").update(built.stdout).digest("hex"),
    bytes: built.stdout.length,
  };
  writeFileSync(`${file}.json`, `${JSON.stringify(about, null, 1)}\n`);
  console.log(JSON.stringify({ file, ...about }, null, 1));
} finally {
  rmSync(folder, { recursive: true, force: true });
}
