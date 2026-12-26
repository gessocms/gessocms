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
    await until(`${url}/api/posts?limit=1`, (text) => JSON.parse(text).totalDocs === posts.length);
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
    for (const item of docs) posts.find((p) => p.slug === item.slug).id = item.id;
  },

  admin: {
    async enter(page, { url }) {
      const answer = await page.request.post(`${url}/api/users/login`, { data: { email: "bench@example.com", password: "only-for-this-benchmark" } });
      if (!answer.ok()) throw new Error(`Payload lets nobody in: ${answer.status()}`);
    },
    open: (post) => `/admin/collections/posts/${post.id}`,
    ready: (page) => [page.locator('input[name="title"]'), page.locator('textarea[name="body"]')],
  },

  async retitle({ url, post, title }) {
    await ask(`${url}/api/posts/${post.id}`, { method: "PATCH", body: { title }, headers });
  },
};
