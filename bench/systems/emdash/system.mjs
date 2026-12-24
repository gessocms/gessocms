import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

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
  setup_notes: "On Node, not on Cloudflare. Small pages of our own with the same style as the static site, no cache in front.",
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

  // Its owner signs in with a passkey, and only then there can be a token. A
  // script cannot do that, so the time of a change is not measured.
  retitle: null,
};
