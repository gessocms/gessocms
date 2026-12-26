import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const content = fileURLToPath(new URL("../../out/astro/", import.meta.url));

const file = (p, title) => {
  const body = p.blocks.map((b) => (b.kind === "h2" ? `## ${b.text}` : b.text)).join("\n\n");
  writeFileSync(`${content}${p.slug}.md`, `---\ntitle: ${JSON.stringify(title)}\nsummary: ${JSON.stringify(p.summary)}\ndate: ${p.date}\n---\n\n${body}\n`);
};

export default {
  name: "Astro, static",
  version: "7.5.3, Node 24.24.0, nginx 1.30.9",
  setup_notes: "Static generator. The same small template as for EmDash, as it comes without one. Nobody can edit in a browser.",
  port: 4909,
  service: { host: "web", port: 80 },
  ready: "/ready",
  website: { post: (p) => `/${p.slug}/`, list: "/" },

  // The folder is mounted, so it has to exist before the containers do.
  prepare({ posts }) {
    rmSync(content, { recursive: true, force: true });
    mkdirSync(content, { recursive: true });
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
