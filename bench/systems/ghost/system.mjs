import { ask, each } from "../../lib/http.mjs";
import { square } from "../../lib/picture.mjs";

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
    // Each page says how large the logo and the cover of the site are. Those of a new
    // site are on the server of Ghost, which cannot be reached from here, and each
    // page waited five seconds for it. A real site has pictures of its own.
    const form = new FormData();
    form.set("file", new Blob([square(256)], { type: "image/png" }), "logo.png");
    form.set("purpose", "image");
    const uploaded = await fetch(`${base}/images/upload/`, { method: "POST", headers: { ...origin, cookie }, body: form });
    if (!uploaded.ok) throw new Error(`the logo: ${uploaded.status} ${await uploaded.text()}`);
    const logo = (await uploaded.json()).images[0].url;
    await admin("/settings/", { settings: [{ key: "logo", value: logo }, { key: "icon", value: logo }, { key: "cover_image", value: logo }] }, "PUT");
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
    ready: (page, post) => [page.getByLabel("Post title"), page.getByText(`End of post ${post.number}.`)],
  },

  settings: [
    "NODE_ENV=production, which its image sets, one process as it comes",
    "MySQL 8 with the settings it comes with, the only database it supports for production",
    "no server in front: its documentation puts Caddy or nginx there for https, without a cache",
    "limits on sign-ins do not matter here, and each request writes no line (logging__level=error)",
  ],

  async add({ post }) {
    await admin("/posts/?source=html", {
      posts: [{ title: post.title, slug: post.slug, custom_excerpt: post.summary.slice(0, 300), html: post.html, status: "published" }],
    });
  },

  async retitle({ post, title }) {
    const { posts: [now] } = await admin(`/posts/${post.id}/?fields=updated_at`);
    await admin(`/posts/${post.id}/`, { posts: [{ title, updated_at: now.updated_at }] }, "PUT");
  },
};

export default system;
