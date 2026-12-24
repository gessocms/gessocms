import { ask, until } from "../../lib/http.mjs";

let headers;

export default {
  name: "Strapi",
  version: "5.68.0, Node 24.24.0, PostgreSQL 17.12",
  setup_notes: "Content API only. A new project with one content type, and compression on.",
  port: 4904,
  service: { host: "web", port: 1337 },
  // Answers once the posts are in, as the start puts them there.
  ready: "/favicon.ico",
  api: {
    post: (p) => `/api/posts?filters[slug][$eq]=${p.slug}`,
    list: "/api/posts?sort=date:desc&pagination[pageSize]=10",
  },

  async setup({ url, posts, logs }) {
    await until(`${url}/api/posts?pagination[pageSize]=1`);
    headers = { authorization: `Bearer ${/bench-token ([0-9a-f]+)/.exec(logs("web"))[1]}` };
    for (let page = 1; page <= posts.length / 100; page++) {
      const { data } = (await ask(`${url}/api/posts?sort=slug&fields[0]=slug&pagination[pageSize]=100&pagination[page]=${page}`)).json;
      for (const item of data) posts.find((p) => p.slug === item.slug).id = item.documentId;
    }
  },

  // The API publishes what it changes.
  async retitle({ url, post, title }) {
    await ask(`${url}/api/posts/${post.id}`, { method: "PUT", body: { data: { title } }, headers });
  },
};
