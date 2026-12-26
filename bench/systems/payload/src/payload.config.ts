import { readFileSync } from "node:fs";
import path from "node:path";
import { postgresAdapter } from "@payloadcms/db-postgres";
import { buildConfig } from "payload";

type Post = { title: string; slug: string; summary: string; html: string; date: string };

export default buildConfig({
  secret: process.env.PAYLOAD_SECRET ?? "",
  telemetry: false,
  admin: { user: "users" },
  collections: [
    { slug: "users", auth: { tokenExpiration: 86400 }, fields: [] },
    {
      slug: "posts",
      access: { read: () => true },
      fields: [
        { name: "title", type: "text", required: true },
        { name: "slug", type: "text", required: true, unique: true, index: true },
        { name: "summary", type: "textarea" },
        { name: "body", type: "textarea" },
        { name: "date", type: "date", index: true },
      ],
    },
  ],
  db: postgresAdapter({
    pool: { connectionString: process.env.DATABASE_URL },
    migrationDir: path.resolve(process.cwd(), "src/migrations"),
  }),
  typescript: { autoGenerate: false },
  // On the first start: somebody who can sign in, and the posts.
  async onInit(payload) {
    if ((await payload.count({ collection: "users" })).totalDocs) return;
    for (const post of JSON.parse(readFileSync("/content/posts.json", "utf8")) as Post[]) {
      await payload.create({
        collection: "posts",
        data: { title: post.title, slug: post.slug, summary: post.summary, body: post.html, date: post.date },
      });
    }
    await payload.create({ collection: "users", data: { email: "bench@example.com", password: "only-for-this-benchmark" } });
  },
});
