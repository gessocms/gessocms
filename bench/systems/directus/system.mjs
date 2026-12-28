import { ask } from "../../lib/http.mjs";

const headers = { authorization: "Bearer only-for-this-benchmark" };

export default {
  name: "Directus",
  version: "12.8.0, PostgreSQL 17.12, Redis 7.4.12",
  setup_notes: "Content API only. Cache in Redis that empties itself after a change, as in its deployment guide.",
  port: 4906,
  service: { host: "web", port: 8055 },
  ready: "/server/ping",
  api: {
    post: (p) => `/items/posts?filter[slug][_eq]=${p.slug}&limit=1`,
    list: "/items/posts?sort=-date&limit=10",
  },

  async setup({ url, posts }) {
    const api = async (path, body) => (await ask(url + path, { body, headers })).json?.data;
    const text = (field, more) => ({ field, type: "text", schema: {}, meta: {}, ...more });
    await api("/collections", {
      collection: "posts",
      schema: {},
      meta: {},
      fields: [
        { field: "id", type: "integer", schema: { is_primary_key: true, has_auto_increment: true }, meta: { hidden: true } },
        { field: "slug", type: "string", schema: { is_unique: true }, meta: {} },
        text("title"),
        text("summary"),
        text("body"),
        { field: "date", type: "timestamp", schema: {}, meta: {} },
      ],
    });
    // Everybody may read posts. The policy for visitors has this name.
    const visitors = (await api("/policies?limit=-1")).find((p) => p.name === "$t:public_label");
    await api("/permissions", { policy: visitors.id, collection: "posts", action: "read", fields: ["*"], permissions: {}, validation: {} });
    for (let i = 0; i < posts.length; i += 100) {
      const some = posts.slice(i, i + 100);
      const made = await api("/items/posts", some.map((p) => ({ slug: p.slug, title: p.title, summary: p.summary, body: p.html, date: p.date })));
      made.forEach((item, n) => (some[n].id = item.id));
    }
  },

  admin: {
    async enter(page, { url }) {
      const answer = await page.request.post(`${url}/auth/login`, {
        data: { email: "bench@example.com", password: "only-for-this-benchmark", mode: "session" },
      });
      if (!answer.ok()) throw new Error(`Directus lets nobody in: ${answer.status()}`);
    },
    open: (post) => `/admin/content/posts/${post.id}`,
    ready: (page) => ["title", "body"].map((field) => page.locator(`[data-field="${field}"] :is(input, textarea)`)),
  },

  cannot: { website: "it has no website of its own" },
  settings: [
    "CACHE_ENABLED, CACHE_AUTO_PURGE and CACHE_STORE=redis, as its deployment guide says",
    "PRESSURE_LIMITER_ENABLED=false, or it answers 503 as soon as its process is busy",
    "one process as it comes, PostgreSQL and Redis with the settings they come with",
    "the address of a post is unique, so the database has an index for it",
  ],

  async add({ url, post }) {
    await ask(`${url}/items/posts`, { body: { slug: post.slug, title: post.title, summary: post.summary, body: post.html, date: new Date().toISOString() }, headers });
  },

  async retitle({ url, post, title }) {
    await ask(`${url}/items/posts/${post.id}`, { method: "PATCH", body: { title }, headers });
  },
};
