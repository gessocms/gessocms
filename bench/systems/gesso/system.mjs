import { ask, each } from "../../lib/http.mjs";

const csrf = "0".repeat(64);
let api;
let collection;

export default {
  name: "Gesso",
  version: "this checkout",
  setup_notes: "Built from source. Starter \"Blog\", served by Gesso itself.",
  port: 4900,
  service: { host: "web", port: 4848 },
  website: { post: (p) => `/blog/${p.slug}`, list: "/blog" },
  api: { post: (p) => `/api/v1/collections/posts/items/${p.slug}`, list: "/api/v1/collections/posts/items?limit=10&sort=-title" },

  async setup({ url, posts }) {
    const made = await ask(`${url}/api/auth/setup`, {
      body: { name: "Bench", email: "bench@example.com", password: "only for this benchmark 4848", setupToken: "only-for-this-benchmark" },
      headers: { origin: url, cookie: `gesso_csrf=${csrf}`, "x-csrf-token": csrf },
    });
    const session = made.headers.getSetCookie().map((c) => c.split(";")[0]).find((c) => c.includes("gesso_session"));
    const headers = { origin: url, cookie: `${session}; gesso_csrf=${csrf}`, "x-csrf-token": csrf };
    api = async (path, body, method) => (await ask(`${url}/api/editor${path}`, { body, method, headers })).json;

    const home = await api("/pages", { title: "Bench", starter: "blog" });
    const [site] = await api("/sites").then((s) => s.sites ?? s);
    const collections = await api(`/sites/${site.id}/collections`).then((c) => c.collections ?? c);
    const id = (slug) => collections.find((c) => c.slug === slug).id;
    // Only the posts of the benchmark, as in every other system.
    for (const slug of ["posts", "authors", "tags"]) {
      const { items } = await api(`/collections/${id(slug)}/items?limit=100`);
      if (items.length) await api(`/collections/${id(slug)}/items/bulk`, { action: "trash", ids: items.map((i) => i.id), detach: true });
    }
    collection = id("posts");
    const ids = [];
    await each(posts, 4, async (p) => {
      const item = await api(`/collections/${id("posts")}/items`, {
        slug: p.slug,
        data: { title: p.title, summary: p.summary, body: p.html },
      });
      ids.push(item.id);
      p.id = item.id;
    });
    for (let i = 0; i < ids.length; i += 100) {
      await api(`/collections/${id("posts")}/items/bulk`, { action: "publish", ids: ids.slice(i, i + 100) });
    }
    const pages = await api(`/sites/${site.id}/pages`).then((p) => p.pages ?? p);
    await api(`/pages/${home.id}/publish`, { with: pages.map((p) => p.id).filter((p) => p !== home.id) });
    return { api, site: site.id };
  },

  admin: {
    async enter(page, { url }) {
      await page.goto(`${url}/editor/`);
      await page.getByLabel("Email").fill("bench@example.com");
      await page.getByLabel("Password", { exact: true }).fill("only for this benchmark 4848");
      await page.keyboard.press("Enter");
      await page.getByRole("navigation").first().waitFor();
    },
    open: (post) => `/editor/?item=${post.id}`,
    ready: (page, post) => [page.getByRole("textbox", { name: "Title" }), page.getByText(`End of post ${post.number}.`)],
  },

  async retitle({ post, title }) {
    await api(`/items/${post.id}`, { set: { title } }, "PATCH");
    await api(`/collections/${collection}/items/bulk`, { action: "publish", ids: [post.id] });
  },
};
