import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { ask } from "../../lib/http.mjs";

const folder = fileURLToPath(new URL("../../out/emdash/", import.meta.url));

const portable = (blocks) =>
  blocks.map((block, i) => ({
    _type: "block",
    _key: `b${i}`,
    style: block.kind === "h2" ? "h2" : "normal",
    markDefs: [],
    children: [{ _type: "span", _key: `s${i}`, text: block.text, marks: [] }],
  }));

export default {
  name: "EmDash",
  version: "1.8.0, Astro 7.5.3, Node 24.24.0, SQLite",
  setup_notes: "On Node, not on Cloudflare. Small pages of our own with the same style as the static site. Its cache of finished pages is on.",
  port: 4907,
  service: { host: "web", port: 4321 },
  ready: "/",
  website: { post: (p) => `/${p.slug}/`, list: "/" },

  prepare({ posts }) {
    const field = (slug, type, more) => ({ slug, type, label: slug, ...more });
    mkdirSync(folder, { recursive: true });
    writeFileSync(`${folder}seed.json`, JSON.stringify({
      version: "1",
      settings: { title: "Bench" },
      collections: [{
        slug: "posts",
        label: "Posts",
        labelSingular: "Post",
        supports: ["drafts", "revisions"],
        fields: [
          field("title", "string", { required: true }),
          field("summary", "text"),
          field("body", "portableText"),
          field("date", "datetime", { indexed: true }),
        ],
      }],
      content: {
        posts: posts.map((p) => ({
          id: p.slug,
          slug: p.slug,
          status: "published",
          data: { title: p.title, summary: p.summary, body: portable(p.blocks), date: p.date },
        })),
      },
    }));
  },

  async setup() {},

  // What its own command "content update" does: read, save, publish.
  async retitle({ url, post, title }) {
    const headers = { authorization: "Bearer ec_pat_only-for-this-benchmark-only-for-this-bench" };
    const item = `${url}/_emdash/api/content/posts/${post.slug}`;
    const { data } = (await ask(item, { headers })).json;
    await ask(item, { method: "PUT", headers, body: { data: { title }, _rev: data._rev } });
    await ask(`${item}/publish`, { headers, body: {} });
  },
};
