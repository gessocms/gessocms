const { readFileSync } = require("node:fs");

module.exports = {
  // On the first start: the posts, and a token to change them, which the
  // benchmark reads from the log.
  async bootstrap({ strapi }) {
    if (await strapi.documents("api::post.post").count({})) return;
    for (const post of JSON.parse(readFileSync("/content/posts.json", "utf8"))) {
      await strapi.documents("api::post.post").create({
        data: { title: post.title, slug: post.slug, summary: post.summary, body: post.html, date: post.date },
        status: "published",
      });
    }
    const token = await strapi.service("admin::api-token").create({
      name: "bench", description: "", type: "full-access", lifespan: null,
    });
    console.log(`bench-token ${token.accessKey}`);
  },
};
