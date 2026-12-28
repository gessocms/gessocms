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

  cannot: { api: "it has no content API", admin: "nobody can edit in a browser" },
  settings: [
    "nginx sends files that are compressed already (gzip_static), with one process for each core",
    "the whole site is built again beside the old one after each change, and then switched at once",
  ],

  async setup({ exec }) {
    exec("build", "publish");
  },

  retitle({ post, title, order }) {
    file(post, title);
    return order("build", `publish ${post.slug}.md`);
  },

  add({ post, order }) {
    file({ ...post, date: new Date().toISOString() }, post.title);
    return order("build", `publish ${post.slug}.md`);
  },
};
