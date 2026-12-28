import { ask, until } from "../../lib/http.mjs";

let headers;

export default {
  name: "Payload",
  version: "3.97.0, Next.js 16.5.3, Node 24.24.0, PostgreSQL 17.12",
  setup_notes: "Content API only, with the address of the post indexed. Its websites are Next.js apps that everybody writes for themselves.",
  port: 4905,
  service: { host: "web", port: 3000 },
  ready: "/api/posts?limit=1",
  api: {
    post: (p) => `/api/posts?where[slug][equals]=${p.slug}&limit=1&pagination=false`,
    list: "/api/posts?sort=-date&limit=10",
  },

  async setup({ url, posts }) {
    // The user is made after the last post.
    let token;
    await until(`${url}/api/posts?limit=1`, (text) => JSON.parse(text).totalDocs === posts.length, { limit: 3_600_000 });
    for (let i = 0; !token; i++) {
      try {
        ({ token } = (await ask(`${url}/api/users/login`, { body: { email: "bench@example.com", password: "only-for-this-benchmark" } })).json);
      } catch (error) {
        if (i === 20) throw error;
        await new Promise((resolve) => setTimeout(resolve, 500));
      }
    }
    headers = { authorization: `JWT ${token}` };
    const { docs } = (await ask(`${url}/api/posts?limit=${posts.length}&select[slug]=true`)).json;
    const own = new Map(posts.map((p) => [p.slug, p]));
    for (const item of docs) own.get(item.slug).id = item.id;
  },

  admin: {
    async enter(page, { url }) {
      const answer = await page.request.post(`${url}/api/users/login`, { data: { email: "bench@example.com", password: "only-for-this-benchmark" } });
      if (!answer.ok()) throw new Error(`Payload lets nobody in: ${answer.status()}`);
    },
    open: (post) => `/admin/collections/posts/${post.id}`,
    ready: (page) => [page.locator('input[name="title"]'), page.locator('textarea[name="body"]')],
  },

  cannot: { website: "it has no website of its own" },
  settings: [
    "production build of Next.js, one process as it comes, PostgreSQL with the settings it comes with",
    "slug and date have an index, and a post is asked for with pagination=false, which counts nothing",
    "it has no cache for answers of its API",
  ],

  async add({ url, post }) {
    await ask(`${url}/api/posts`, { body: { title: post.title, slug: post.slug, summary: post.summary, body: post.html, date: new Date().toISOString() }, headers });
  },

  async retitle({ url, post, title }) {
    await ask(`${url}/api/posts/${post.id}`, { method: "PATCH", body: { title }, headers });
  },
};
