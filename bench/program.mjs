#!/usr/bin/env node
// Build the Gesso of a commit for Linux, with the tools, the settings and the steps of
// the Dockerfile, and nothing from the internet: the crates come from the registry of
// this computer (`cargo fetch` puts them there). For run.mjs --linux.
//
//   node program.mjs [--commit HEAD] [--here | --lean] [--out out/gesso-linux] [--cpus 4]
//
// The step that joins the program needs more memory than Docker has on many computers.
// With --here, this computer compiles, with the same version of Rust, and the container
// only does what the C compiler of the Dockerfile does there: the C parts and the last
// link. The files of Rust for the other system come out of the image. With --lean it is
// built as LEAN_BUILD=1 does (deploy/lean.toml) and 6 GB are enough: good for a trial,
// and not the program that ships.
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
    here: { type: "boolean", default: false },
    out: { type: "string", default: `${here}out/gesso-linux` },
    cpus: { type: "string", default: String(os.cpus().length) },
  },
});
const registry = `${process.env.CARGO_HOME ?? `${os.homedir()}/.cargo`}/registry`;
if (!existsSync(`${registry}/cache`)) throw new Error(`no crates in ${registry}: run "cargo fetch --locked" first`);
const run = (file, args, more) => execFileSync(file, args, { cwd: root, stdio: ["pipe", "inherit", "inherit"], ...more });
const git = (...words) => execFileSync("git", words, { cwd: root, encoding: "utf8" }).trim();
if (flags.here && flags.lean) throw new Error("--here or --lean");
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

  const file = path.resolve(flags.out);
  mkdirSync(path.dirname(file), { recursive: true });
  const made = flags.here ? compileHere() : compileThere();
  writeFileSync(file, made, { mode: 0o755 });
  const about = {
    commit,
    profile: flags.lean ? "LEAN_BUILD=1, as in deploy/lean.toml, and not the program that ships" : `release, as the Dockerfile builds it${flags.here ? `, compiled on ${os.type()}` : ""}`,
    sha256: createHash("sha256").update(made).digest("hex"),
    bytes: made.length,
  };
  writeFileSync(`${file}.json`, `${JSON.stringify(about, null, 1)}\n`);
  console.log(JSON.stringify({ file, ...about }, null, 1));
} finally {
  rmSync(folder, { recursive: true, force: true });
}

/** Everything in the container, as the Dockerfile does it. */
function compileThere() {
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
  const target = `bench-gesso-target-${flags.lean ? "lean" : "ships"}`;
  const built = spawnSync("docker", ["run", "--rm", "--pull", "never", "--network", "none", "--cpus", flags.cpus,
    "--env", "CARGO_INCREMENTAL=0", "--env", "SQLX_OFFLINE=true", "--env", "LIBSQLITE3_FLAGS=-DSQLITE_DEFAULT_MEMSTATUS=0",
    // The compiler gives memory back at once. That changes nothing in the program.
    "--env", "MALLOC_CONF=dirty_decay_ms:0,muzzy_decay_ms:0,narenas:1,thp:never",
    "--env", `SOURCE_DATE_EPOCH=${git("show", "-s", "--format=%ct", commit)}`,
    "--volume", `${registry}:/registry:ro`, "--volume", `${folder}:/source:ro`,
    "--volume", "bench-gesso-registry:/usr/local/cargo/registry", "--volume", `${target}:/src/target`,
    "bench/gesso-tools:local", "sh", "-c", `exec 3>&1 1>&2; ${inside}`], { stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1 << 28 });
  if (built.status !== 0) throw new Error(`the build ended with ${built.status ?? built.signal}`);
  return built.stdout;
}

/** The Rust here, and the C and the last link in the container, which sees the same folders. */
function compileHere() {
  const work = `${here}out/here`;
  const target = "aarch64-unknown-linux-musl";
  if (process.arch !== "arm64") throw new Error("--here is only made for arm64");
  mkdirSync(`${work}/tmp`, { recursive: true });
  const container = execFileSync("docker", ["run", "--detach", "--rm", "--init", "--pull", "never", "--network", "none",
    "--volume", `${here}out:${here}out`, "--volume", `${registry}:${registry}:ro`, "bench/gesso-tools:local", "sleep", "infinity"], { encoding: "utf8" }).trim();
  try {
    // The Rust of this computer with one more target. The one that is installed stays as it is.
    const version = (rustc) => execFileSync(rustc[0], [...rustc.slice(1), "--version"], { encoding: "utf8", cwd: folder }).trim();
    const installed = execFileSync("rustc", ["--print", "sysroot"], { encoding: "utf8", cwd: root }).trim();
    const [ours, theirs] = [version([`${installed}/bin/rustc`]), version(["docker", "exec", container, "rustc"])];
    if (ours !== theirs) throw new Error(`Rust is ${ours} here and ${theirs} in the image`);
    const rust = `${work}/rust`;
    rmSync(rust, { recursive: true, force: true });
    run("cp", [...(process.platform === "darwin" ? ["-cR"] : ["-R"]), installed, rust]);
    const sysroot = execFileSync("docker", ["exec", container, "rustc", "--print", "sysroot"], { encoding: "utf8" }).trim();
    run("docker", ["cp", "--quiet", `${container}:${sysroot}/lib/rustlib/${target}`, `${rust}/lib/rustlib/${target}`]);
    const tool = (name) => {
      writeFileSync(`${work}/${name}`, `#!/bin/sh\nexec docker exec --workdir "$PWD" ${container} ${name} "$@"\n`);
      chmodSync(`${work}/${name}`, 0o755);
      return `${work}/${name}`;
    };
    const [gcc, ar] = [tool("musl-gcc"), tool("ar")];
    // The file that the Dockerfile writes, with the linker above.
    mkdirSync(`${folder}/.cargo`, { recursive: true });
    writeFileSync(`${folder}/.cargo/config.toml`, `[target.${target}]\nlinker = "${gcc}"\nrustflags = ["-C", "target-feature=+crt-static", "-C", "relocation-model=static"]\n`);
    rmSync(`${folder}/rust-toolchain.toml`);
    run(`${rust}/bin/cargo`, ["build", "--release", "--locked", "--offline", "--target", target, "-p", "gesso", "--jobs", flags.cpus], {
      cwd: folder,
      env: {
        ...process.env, PATH: `${rust}/bin:${process.env.PATH}`, RUSTC: `${rust}/bin/rustc`, TMPDIR: `${work}/tmp`,
        CARGO_TARGET_DIR: `${work}/target`, CARGO_INCREMENTAL: "0", SQLX_OFFLINE: "true", LIBSQLITE3_FLAGS: "-DSQLITE_DEFAULT_MEMSTATUS=0",
        SOURCE_DATE_EPOCH: git("show", "-s", "--format=%ct", commit),
        CC_aarch64_unknown_linux_musl: gcc, AR_aarch64_unknown_linux_musl: ar,
      },
    });
    const program = `${work}/target/${target}/release/gesso`;
    run("docker", ["exec", container, "sh", "-c", `readelf -h "$1" | grep -q 'EXEC (Executable file)' && ! readelf -l "$1" | grep -q INTERP`, "sh", program]);
    return readFileSync(program);
  } finally {
    execFileSync("docker", ["stop", "--time", "1", container], { stdio: "ignore" });
  }
}
