const { readFileSync } = require("node:fs");

module.exports = {
  // On the first start: the posts, the right for everybody to read them, and a
  // token to change them, which the benchmark reads from the log.
  async bootstrap({ strapi }) {
    if (await strapi.documents("api::post.post").count({})) return;
    for (const post of JSON.parse(readFileSync("/content/posts.json", "utf8"))) {
      await strapi.documents("api::post.post").create({
        data: { title: post.title, slug: post.slug, summary: post.summary, body: post.html, date: post.date },
        status: "published",
      });
    }
    const everybody = await strapi.db.query("plugin::users-permissions.role").findOne({ where: { type: "public" } });
    for (const action of ["find", "findOne"]) {
      await strapi.db.query("plugin::users-permissions.permission").create({ data: { action: `api::post.post.${action}`, role: everybody.id } });
    }
    const token = await strapi.service("admin::api-token").create({
      name: "bench", description: "", type: "full-access", lifespan: null,
    });
    console.log(`bench-token ${token.accessKey}`);
  },
};
