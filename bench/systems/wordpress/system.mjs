import { ask } from "../../lib/http.mjs";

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
    this.auth = `Basic ${Buffer.from(`bench:${password}`).toString("base64")}`;
  },

  admin: {
    async enter(page, { url }) {
      await page.goto(`${url}/wp-login.php`);
      await page.fill("#user_login", "bench");
      await page.fill("#user_pass", "only-for-this-benchmark");
      await page.click("#wp-submit");
      await page.waitForURL("**/wp-admin/**");
    },
    open: (post) => `/wp-admin/post.php?post=${post.id}&action=edit`,
    ready: (page, post) => [post.title, `End of post ${post.number}.`].map((text) => page.frameLocator('iframe[name="editor-canvas"]').getByText(text)),
  },

  settings: [
    "opcache with the settings that the image of WordPress recommends (opcache-recommended.ini)",
    "PHP-FPM with 12 processes instead of 5, behind nginx with one process for each core and gzip",
    "the database with the settings it comes with",
    "no page cache and no object cache: WordPress has neither without a plugin. See the setups with a cache",
  ],

  async add({ url, post }) {
    const content = post.blocks.map((b) => (b.kind === "h2"
      ? `<!-- wp:heading -->\n<h2 class="wp-block-heading">${b.text}</h2>\n<!-- /wp:heading -->`
      : `<!-- wp:paragraph -->\n<p>${b.text}</p>\n<!-- /wp:paragraph -->`)).join("\n\n");
    await ask(`${url}/wp-json/wp/v2/posts`, { body: { title: post.title, slug: post.slug, excerpt: post.summary, content, status: "publish" }, headers: { authorization: this.auth } });
  },

  async retitle({ url, post, title }) {
    await ask(`${url}/wp-json/wp/v2/posts/${post.id}`, { body: { title }, headers: { authorization: this.auth } });
  },
};

export default system;
