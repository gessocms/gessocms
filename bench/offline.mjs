#!/usr/bin/env node
// Make the images of the other systems from what is on this computer, and load
// nothing: a step that Docker has not kept from an earlier build fails. After that,
// run.mjs --built uses them.
//
//   node offline.mjs --zola <zola-v0.23.6-….tar.gz> [system…]
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const here = fileURLToPath(new URL(".", import.meta.url));
const { values: flags, positionals: names } = parseArgs({ allowPositionals: true, options: { zola: { type: "string" } } });
const nowhere = ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"].flatMap((name) => ["--build-arg", `${name}=http://127.0.0.1:9`]);
const build = (name, ...more) => execFileSync("docker", ["build", "--pull=false", ...nowhere, "--tag", `bench/${name}:local`, ...more], { cwd: `${here}systems`, stdio: "inherit" });
const all = {
  astro: () => build("astro", "--file", "astro/Dockerfile", "."),
  emdash: () => build("emdash", "emdash"),
  payload: () => build("payload", "payload"),
  strapi: () => build("strapi", "strapi"),
  static() {
    if (!flags.zola) throw new Error("static needs --zola <the file of the release>");
    const sha = createHash("sha256").update(readFileSync(flags.zola)).digest("hex");
    // The stage of the Dockerfile that names this file is the one that is replaced.
    const stage = new RegExp(`AS (build-\\w+)\\nADD --checksum=sha256:${sha} `).exec(readFileSync(`${here}systems/static/Dockerfile`, "utf8"))?.[1];
    if (!stage) throw new Error(`${flags.zola} is no file that static/Dockerfile names`);
    mkdirSync(`${here}out/zola`, { recursive: true });
    copyFileSync(flags.zola, `${here}out/zola/zola.tgz`);
    build("static", "--build-context", `${stage}=${here}out/zola`, "static");
  },
};
for (const name of names.length ? names : Object.keys(all)) all[name]();
