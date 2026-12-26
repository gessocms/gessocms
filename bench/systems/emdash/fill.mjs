// After the seed: an owner, and a token to change posts with. In a browser the
// owner would sign in with a passkey first, which a script cannot do.
import { createHash } from "node:crypto";
import { DatabaseSync } from "node:sqlite";

const [file, token] = process.argv.slice(2);
const db = new DatabaseSync(file);
db.prepare("insert into users (id, email, name, role, email_verified) values ('bench', 'bench@example.com', 'Bench', 50, 1)").run();
db.prepare("insert into _emdash_api_tokens (id, name, token_hash, prefix, user_id, scopes) values ('bench', 'bench', ?, 'ec_pat_bench', 'bench', ?)")
  .run(createHash("sha256").update(token).digest("base64url"), JSON.stringify(["content:read", "content:write"]));
db.prepare("insert or replace into options (name, value) values ('emdash:setup_complete', 'true')").run();
db.close();
