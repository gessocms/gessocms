import { ask } from "../../lib/http.mjs";

let auth;

const system = {
  name: "WordPress",
  version: "7.2.0, PHP 8.4, MySQL 8.4.13, nginx 1.30.9",
  setup_notes: "Theme that comes with it, no plugins, opcode cache on, 12 PHP processes.",
  port: 4901,
  service: { host: "web", port: 80 },
  ready: "/wp-admin/install.php",
  website: { post: (p) => `/${p.slug}/`, list: "/" },
  api: { post: (p) => `/wp-json/wp/v2/posts?slug=${p.slug}`, list: "/wp-json/wp/v2/posts?per_page=10" },

  async setup({ url, posts, run }) {
    const wp = (...words) => run("cli", "wp", ...words).trim();
    wp("core", "install", `--url=${url}`, "--title=Bench", "--admin_user=bench", "--admin_password=only-for-this-benchmark", "--admin_email=bench@example.com", "--skip-email");
    wp("rewrite", "structure", "/%postname%/");
    const ids = JSON.parse(wp("eval-file", "/bench/fill.php").split("\n").at(-1));
    for (const post of posts) post.id = ids[post.slug];
    const password = wp("user", "application-password", "create", "bench", "bench", "--porcelain").split("\n").at(-1);
    auth = `Basic ${Buffer.from(`bench:${password}`).toString("base64")}`;
  },

  async retitle({ url, post, title }) {
    await ask(`${url}/wp-json/wp/v2/posts/${post.id}`, { body: { title }, headers: { authorization: auth } });
  },
};

export default system;
