import { ask, until } from "../../lib/http.mjs";

let headers;

export default {
  name: "Strapi",
  version: "5.68.0, Node 24.24.0, PostgreSQL 17.12",
  setup_notes: "Content API only, with the address of the post indexed. A new project with one content type, and compression on.",
  port: 4904,
  service: { host: "web", port: 1337 },
  // Answers once the posts are in, as the start puts them there.
  ready: "/_health",
  api: {
    post: (p) => `/api/posts?filters[slug][$eq]=${p.slug}&pagination[withCount]=false`,
    list: "/api/posts?sort=date:desc&pagination[pageSize]=10",
  },

  async setup({ url, posts, logs, exec }) {
    await until(`${url}/api/posts?pagination[pageSize]=1`);
    headers = { authorization: `Bearer ${/bench-token ([0-9a-f]+)/.exec(logs("web"))[1]}` };
    const own = new Map(posts.map((p) => [p.slug, p]));
    for (let page = 1; page <= Math.ceil(posts.length / 100); page++) {
      const { data } = (await ask(`${url}/api/posts?sort=slug&fields[0]=slug&pagination[pageSize]=100&pagination[page]=${page}`)).json;
      for (const item of data) own.get(item.slug).id = item.documentId;
    }
    // Strapi makes no index for a field, and everybody who finds posts by it needs one.
    exec("db", "psql", "-U", "bench", "-d", "bench", "-c", "CREATE INDEX IF NOT EXISTS posts_slug ON posts (slug)");
  },

  admin: {
    async enter(page, { url }) {
      const person = { email: "bench@example.com", password: "Only-for-this-benchmark-1" };
      // The first one to come becomes the owner. Later there is one already.
      await page.request.post(`${url}/admin/register-admin`, { data: { firstname: "Bench", ...person } });
      await page.goto(`${url}/admin/auth/login`);
      await page.fill('input[name="email"]', person.email);
      await page.fill('input[name="password"]', person.password);
      await page.click('button[type="submit"]');
      await page.waitForURL((to) => !to.pathname.includes("/auth/"));
    },
    open: (post) => `/admin/content-manager/collection-types/api::post.post/${post.id}`,
    ready: (page) => [page.locator('input[name="title"]'), page.locator(".CodeMirror-line", { hasText: "<p>" })],
  },

  cannot: { website: "it has no website of its own" },
  settings: [
    "production build, one process as it comes, PostgreSQL with the settings it comes with",
    "strapi::compression is on, which a new project leaves to the server in front",
    "slug has an index, and a post is asked for with withCount=false, which counts nothing",
    "it has no cache for answers of its API without a plugin",
  ],

  async add({ url, post }) {
    await ask(`${url}/api/posts`, { body: { data: { title: post.title, slug: post.slug, summary: post.summary, body: post.html, date: new Date().toISOString() } }, headers });
  },

  // The API publishes what it changes.
  async retitle({ url, post, title }) {
    await ask(`${url}/api/posts/${post.id}`, { method: "PUT", body: { data: { title } }, headers });
  },
};
