import { generateKeyPairSync } from "node:crypto";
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

const headers = { authorization: "Bearer ec_pat_only-for-this-benchmark-only-for-this-bench" };
const CREDENTIAL = Buffer.from("only-for-this-benchmark");
let secret;

/** A passkey for the owner whom fill.mjs made: the public half in the database, and the other for the browser. */
function passkey(exec) {
  const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  secret = privateKey.export({ type: "pkcs8", format: "der" }).toString("base64");
  const { x, y } = publicKey.export({ format: "jwk" });
  const point = Buffer.concat([Buffer.from([4]), Buffer.from(x, "base64url"), Buffer.from(y, "base64url")]);
  exec("web", "node", "--no-warnings", "-e", `
    const { DatabaseSync } = require("node:sqlite");
    const db = new DatabaseSync("data/data.db", { timeout: 10000 });
    db.prepare("insert into credentials (id, user_id, public_key, device_type, transports, name) values (?, 'bench', ?, 'multiDevice', '[\\"internal\\"]', 'bench')")
      .run("${CREDENTIAL.toString("base64url")}", Buffer.from("${point.toString("base64")}", "base64"));
  `);
}

export default {
  name: "EmDash",
  version: "1.8.0, Astro 7.5.3, Node 24.24.0, SQLite",
  setup_notes: "On Node, not on Cloudflare. Small pages of our own with the same style as the static site. Its cache of finished pages is on.",
  port: 4907,
  service: { host: "web", port: 4321 },
  ready: "/",
  website: { post: (p) => `/${p.slug}/`, list: "/" },

  prepare({ posts }) {
    for (const p of posts) p.id = p.slug;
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

  async setup({ exec }) {
    passkey(exec);
  },

  cannot: { api: "its content API asks for a key" },
  settings: [
    "its cache of finished pages is on (memoryCache), and empties itself after a change",
    "production build, one Node process as it comes, SQLite with the settings it comes with",
  ],

  admin: {
    // People sign in with a passkey, and Chromium has one for tests.
    async enter(page, { url }) {
      const tools = await page.context().newCDPSession(page);
      await tools.send("WebAuthn.enable");
      const { authenticatorId } = await tools.send("WebAuthn.addVirtualAuthenticator", {
        options: { protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true },
      });
      await tools.send("WebAuthn.addCredential", { authenticatorId, credential: {
        credentialId: CREDENTIAL.toString("base64"), isResidentCredential: true, rpId: "localhost",
        privateKey: secret, userHandle: Buffer.from("bench").toString("base64"), // It has to be larger each time, or EmDash takes the passkey for a copy.
        signCount: Math.floor(Date.now() / 1000),
      } });
      await page.goto(`${url}/_emdash/admin/login`);
      await page.getByRole("button", { name: /passkey/i }).first().click();
      await page.waitForURL((to) => to.pathname.startsWith("/_emdash/admin") && !to.pathname.includes("login"));
      // It welcomes everybody, but only once.
      await page.getByRole("button", { name: "Get Started" }).click({ timeout: 3000 }).catch(() => {});
      await page.getByRole("dialog").waitFor({ state: "hidden" });
    },
    open: (post) => `/_emdash/admin/content/posts/${post.id}`,
    ready: (page, post) => [page.getByLabel(/^title/i), page.getByText(`End of post ${post.number}.`)],
  },

  // What its editor does for a new post: save it, then publish it.
  async add({ url, post }) {
    const all = `${url}/_emdash/api/content/posts`;
    const { data } = (await ask(all, { headers, body: { slug: post.slug, data: { title: post.title, summary: post.summary, body: portable(post.blocks), date: new Date().toISOString() } } })).json;
    await ask(`${all}/${(data.item ?? data).id}/publish`, { headers, body: {} });
  },

  // What its own command "content update" does: read, save, publish.
  async retitle({ url, post, title }) {
    const item = `${url}/_emdash/api/content/posts/${post.slug}`;
    const { data } = (await ask(item, { headers })).json;
    await ask(item, { method: "PUT", headers, body: { data: { title }, _rev: data._rev } });
    await ask(`${item}/publish`, { headers, body: {} });
  },
};
