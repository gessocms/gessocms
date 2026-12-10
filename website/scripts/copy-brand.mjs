// Copies the brand SVGs from assets/brand/ into public/ so the site never
// keeps its own copies that can drift. Runs through wrangler's build.command.
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const brand = join(here, "..", "..", "assets", "brand");
const out = join(here, "..", "public");

mkdirSync(out, { recursive: true });
for (const [from, to] of [
  ["icon.svg", "favicon.svg"],
  ["wordmark.svg", "wordmark.svg"],
]) {
  copyFileSync(join(brand, from), join(out, to));
}
