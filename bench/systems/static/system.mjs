import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const content = fileURLToPath(new URL("../../out/static/", import.meta.url));

const file = (p, title) => {
  const body = p.blocks.map((b) => (b.kind === "h2" ? `## ${b.text}` : b.text)).join("\n\n");
  writeFileSync(`${content}${p.slug}.md`, `+++\ntitle = ${JSON.stringify(title)}\ndescription = ${JSON.stringify(p.summary)}\ndate = ${p.date}\n+++\n\n${body}\n`);
};

export default {
  name: "Zola",
  version: "0.23.6, nginx 1.30.9",
  setup_notes: "Static generator. A small template of our own, as it comes without one. Nobody can edit in a browser.",
  port: 4908,
  service: { host: "web", port: 80 },
  ready: "/ready",
  website: { post: (p) => `/${p.slug}/`, list: "/" },

  // The folder is mounted, so it has to exist before the containers do.
  prepare({ posts }) {
    rmSync(content, { recursive: true, force: true });
    mkdirSync(content, { recursive: true });
    writeFileSync(`${content}_index.md`, "+++\nsort_by = \"date\"\npaginate_by = 10\n+++\n");
    for (const p of posts) file(p, p.title);
  },

  async setup({ exec }) {
    exec("build", "publish");
  },

  async retitle({ post, title, exec }) {
    file(post, title);
    exec("build", "publish");
  },
};
