import { ask, each } from "../../lib/http.mjs";

let admin;

const system = {
  name: "Ghost",
  version: "6.85.0, MySQL 8.4.13",
  setup_notes: "Theme that comes with it, no server in front. Its documentation puts Caddy in front for https, which does not cache.",
  port: 4903,
  service: { host: "web", port: 2368 },
  ready: "/ghost/api/admin/site/",
  website: { post: (p) => `/${p.slug}/`, list: "/" },
  api: { post: null, list: null },

  async setup({ url, posts }) {
    const origin = { origin: url };
    const base = `${url}/ghost/api/admin`;
    const email = "bench@example.com";
    const password = "only-for-this-benchmark";
    await ask(`${base}/authentication/setup/`, { headers: origin, body: { setup: [{ name: "Bench", email, password, blogTitle: "Bench" }] } });
    const session = await ask(`${base}/session/`, { headers: origin, body: { username: email, password } });
    const cookie = session.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
    admin = async (path, body, method) => (await ask(`${base}${path}`, { body, method, headers: { ...origin, cookie } })).json;

    // The post that welcomes a new owner.
    for (const old of (await admin("/posts/?limit=all&fields=id")).posts) await admin(`/posts/${old.id}/`, undefined, "DELETE");
    await each(posts, 4, async (p) => {
      const made = await admin("/posts/?source=html", {
        posts: [{ title: p.title, slug: p.slug, custom_excerpt: p.summary.slice(0, 300), html: p.html, status: "published", published_at: p.date }],
      });
      p.id = made.posts[0].id;
    });
    const { integrations: [{ api_keys: keys }] } = await admin("/integrations/?include=api_keys", { integrations: [{ name: "Bench" }] });
    const key = keys.find((k) => k.type === "content").secret;
    system.api.post = (p) => `/ghost/api/content/posts/slug/${p.slug}/?key=${key}`;
    system.api.list = `/ghost/api/content/posts/?limit=10&key=${key}`;
  },

  admin: {
    async enter(page, { url }) {
      const answer = await page.request.post(`${url}/ghost/api/admin/session/`, {
        headers: { origin: url },
        data: { username: "bench@example.com", password: "only-for-this-benchmark" },
      });
      if (!answer.ok()) throw new Error(`Ghost lets nobody in: ${answer.status()}`);
    },
    open: (post) => `/ghost/#/editor/post/${post.id}`,
    ready: (page, post) => [page.locator("[data-test-editor-title-input]"), page.getByText(`End of post ${post.number}.`)],
  },

  async retitle({ post, title }) {
    const { posts: [now] } = await admin(`/posts/${post.id}/?fields=updated_at`);
    await admin(`/posts/${post.id}/`, { posts: [{ title, updated_at: now.updated_at }] }, "PUT");
  },
};

export default system;
