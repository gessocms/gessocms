-- A database written by release ed2ef9e over its own API: pages in every state,
-- collections with live and draft items, a version, a schedule, an approval,
-- comments and a renamed page. Sessions and passwords are left out.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE _sqlx_migrations (
    version BIGINT PRIMARY KEY,
    description TEXT NOT NULL,
    installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    success BOOLEAN NOT NULL,
    checksum BLOB NOT NULL,
    execution_time BIGINT NOT NULL
);
INSERT INTO _sqlx_migrations VALUES(1,'init','2026-12-22 17:14:00',1,X'01a411ff320179ae45b37c1205b9c936c64f779bb9027e8a6f8026a6ad049befc45f0d9e5b8fb08386d0a61de433e06d',1051458);
INSERT INTO _sqlx_migrations VALUES(2,'content','2026-12-22 17:14:00',1,X'4c6dbad8dd3c68ecfe3db07858c91652a5e5fba284354222e6d62c7de374673200a3674ee1e81f7a0634026dd18acb6b',580709);
INSERT INTO _sqlx_migrations VALUES(3,'auth','2026-12-22 17:14:00',1,X'df3abd6cbeaf0fcbe4c5b527e0c17f72e49a9c85a036a912a8d509938a686cefbf100558ea7a781a8710cf0d7bbffaaf',531541);
INSERT INTO _sqlx_migrations VALUES(4,'media','2026-12-22 17:14:00',1,X'e41fbfbbee311019faef4580c096c7daad6e839f857c5c048609d127fccc9b27d3f1d8ce9902804323330efb7ffdb6ba',272708);
INSERT INTO _sqlx_migrations VALUES(5,'changes versions','2026-12-22 17:14:00',1,X'4864200c542747d9eb004fba21e055e795b9c4c9f16eec8fef0d1928c57d3a519b2afa4550d9aa9d4b5f081898112fe2',1137833);
INSERT INTO _sqlx_migrations VALUES(6,'ai','2026-12-22 17:14:00',1,X'3d342b72ec6dcd7e28eb41c232d6d18e52cd652b2b06facd9766de4c0dbde6b2bc9146a2295fd5fc188988384ab97f68',195833);
INSERT INTO _sqlx_migrations VALUES(7,'publish','2026-12-22 17:14:00',1,X'001fe1d2392802fe92550fd21908c6e21c813b2654be708fed028a10cbf31428cdc5a7ff99720265f705742eec1b7faa',2846000);
INSERT INTO _sqlx_migrations VALUES(8,'pages slug idx','2026-12-22 17:14:00',1,X'ed4be888a7e222cc73e2f60773c7a74f85566842147d7a89dfa1927e5f89cef642fdc972437a91ec9f7d7ba07c8bb398',292209);
INSERT INTO _sqlx_migrations VALUES(9,'passwords','2026-12-22 17:14:00',1,X'81e371ccb36c7857ec60d174945f827be9421b382c754c920374d59e602730deb89ea044aa6eb2ecff5a063cc59139db',169875);
INSERT INTO _sqlx_migrations VALUES(10,'account','2026-12-22 17:14:00',1,X'8bce9c18013865bbcc9ff50cb493e0eba96aab55821fdd9e698dd424ab7717223d3afc66e19b9cc7aff001d55f8bfd96',2727584);
INSERT INTO _sqlx_migrations VALUES(11,'dashboard','2026-12-22 17:14:00',1,X'b25275f9c5a5a32d154f4870e7821a91001c2ee97cbce03076bf827bb03bf63223c4b162f4a8b6c3a29c1b1d7a291f70',1050666);
INSERT INTO _sqlx_migrations VALUES(12,'appearance','2026-12-22 17:14:00',1,X'4b07b3a2413149e97085dae8f98e5c0c5c927febb228db0c1da5e639e2753675316112939b19789acd15e287c3b26d61',269875);
INSERT INTO _sqlx_migrations VALUES(13,'forms','2026-12-22 17:14:00',1,X'5094d0255b8231b06ba63a7127f1c39d032ba09271b29d6af8cc085e8fe2bf7565ac9f9e57c62fb1aac6737b946c07c8',3874333);
INSERT INTO _sqlx_migrations VALUES(14,'metrics','2026-12-22 17:14:00',1,X'794b00e2eef7778dd95ce1b7a6711a101ccd3d47a44da2467cd9bb4c8af3025a69223cfce56194a6fec04dd9ce631db5',561958);
INSERT INTO _sqlx_migrations VALUES(15,'page metrics','2026-12-22 17:14:00',1,X'36cbb574a2fa7083d4db43834d21d1bca6163c5ebf858aa6a71a023f5cc533cc3c5b89948b4799c45c28fb18097e10c8',1644000);
INSERT INTO _sqlx_migrations VALUES(16,'page schedules','2026-12-22 17:14:00',1,X'b7c6806d525633607ca139432fbc5c9743a7d815d00929d6db5079229cefb255ca9d2ab0b47b7dca4ce32e2efaf3149c',620542);
INSERT INTO _sqlx_migrations VALUES(17,'page approvals','2026-12-22 17:14:00',1,X'1e5ae508a7bed4ba66c9d32796c057930651e06bfdc019ed73d33f774ddbe2e7b2a0dfce76d640e28bae6fd7c3b7b104',523667);
INSERT INTO _sqlx_migrations VALUES(18,'editorial collaboration','2026-12-22 17:14:00',1,X'86653a2238013d7dd19d3662e4d77a440cc9fc44131de15a5db97a7abe6a641c23183dd76fdc249ae4d738acbd60cc35',673459);
INSERT INTO _sqlx_migrations VALUES(19,'webhooks','2026-12-22 17:14:00',1,X'8df90b5f058123c8d4ca650df092882255546eaea6654a55e7b137e646da0c3ba46c3c1f295247ec7152913d3fcb1611',335000);
INSERT INTO _sqlx_migrations VALUES(20,'extensions','2026-12-22 17:14:00',1,X'e275f4b6b12d04ed1a7c03c00cc2a0a7e54b214fe339112dc2368a4e745239d99f14b982a92fbec3bbf73af5d7a606ec',340791);
INSERT INTO _sqlx_migrations VALUES(21,'page lifecycle','2026-12-22 17:14:00',1,X'a0b31e59f1318db6c0c423bc9e64ff92f56abe34d28c87e75b55d7ba0908ca1003afb1108ba40686381bf2c1d1e023b0',930875);
INSERT INTO _sqlx_migrations VALUES(22,'form settings','2026-12-22 17:14:00',1,X'f210d8862ddcafa42cddc9306e83f0a798434c898c59c82fb397446aecda17cdf87e073fb52f544900cd68f64865e873',756625);
INSERT INTO _sqlx_migrations VALUES(23,'ai provider config','2026-12-22 17:14:00',1,X'cd89fb995e647789a4f07de009a3ce2e1e690f828ce35b21be5fbe59a62066139289f41db294fdc15d9a97d311d7aa47',1757333);
INSERT INTO _sqlx_migrations VALUES(24,'user email','2026-12-22 17:14:00',1,X'39d091aaa1d05df9df323959480364a9e36acace0cbfbbd8816ffc0fc4bddedb13042427ce3e2bf7dbe314d412c2f6ed',774833);
INSERT INTO _sqlx_migrations VALUES(25,'deploy','2026-12-22 17:14:00',1,X'c09b58ea0407b4ca19616ceecf308367d1350a6f61bea4463fa3bdfa68055263775956c8b0547963c117036deff2630c',225833);
CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
INSERT INTO meta VALUES('created_by','gesso 0.0.1');
CREATE TABLE sites (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    domain        TEXT NOT NULL,
    settings_json TEXT NOT NULL DEFAULT '{}'
                  CHECK (json_valid(settings_json) AND json_type(settings_json) = 'object'),
    created_at    INTEGER NOT NULL
);
INSERT INTO sites VALUES('01MAFBXSM8Z8RPHQB0YX3WWY50','Site','localhost','{}',1797959640712);
CREATE TABLE pages (
    id         TEXT PRIMARY KEY,
    site_id    TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    slug       TEXT NOT NULL,
    title      TEXT NOT NULL,
    tree_json  TEXT NOT NULL
               CHECK (json_valid(tree_json) AND json_type(tree_json) = 'object'),
    seo_json   TEXT NOT NULL DEFAULT '{}'
               CHECK (json_valid(seo_json) AND json_type(seo_json) = 'object'),
    updated_at INTEGER NOT NULL, published_slug TEXT, published_title TEXT, published_tree_json TEXT
    CHECK (published_tree_json IS NULL
           OR (json_valid(published_tree_json) AND json_type(published_tree_json) = 'object')), published_seo_json TEXT
    CHECK (published_seo_json IS NULL
           OR (json_valid(published_seo_json) AND json_type(published_seo_json) = 'object')), published_at INTEGER
    CHECK (published_at IS NULL
           OR (published_slug IS NOT NULL AND published_title IS NOT NULL
               AND published_tree_json IS NOT NULL AND published_seo_json IS NOT NULL)), deleted_at INTEGER
    CHECK (deleted_at IS NULL OR deleted_at > 0),
    UNIQUE (site_id, slug)
);
INSERT INTO pages VALUES('01MAFBXSMBHPK0093D2ET2C9RJ','01MAFBXSM8Z8RPHQB0YX3WWY50','','Welcome','{"id":"01MAFBXSMBHPK0093D2ET2C9RJ","kind":"page","children":[{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ1","kind":"collection-list","children":[{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ2","kind":"heading","text":"Title"},{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ3","kind":"text","text":"x"}]},{"id":"01MAFBXSMB7M0PPX0SHQFMF57B","kind":"section","style":{"padding":"48px 24px"},"children":[{"id":"01MAFBXSMBKCSGB5NMQX9PA2ZV","kind":"heading","style":{"font-size":"2rem"},"text":"Welcome"}]}]}','{"import":{"nodes":{"01JZZZZZZZZZZZZZZZZZZZZZZ2":{"level":2}}}}',1797959640802,'','Welcome','{"id":"01MAFBXSMBHPK0093D2ET2C9RJ","kind":"page","children":[{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ1","kind":"collection-list","children":[{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ2","kind":"heading","text":"Title"},{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ3","kind":"text","text":"x"}]},{"id":"01MAFBXSMB7M0PPX0SHQFMF57B","kind":"section","style":{"padding":"48px 24px"},"children":[{"id":"01MAFBXSMBKCSGB5NMQX9PA2ZV","kind":"heading","style":{"font-size":"2rem"},"text":"Welcome"}]}]}','{"import":{"nodes":{"01JZZZZZZZZZZZZZZZZZZZZZZ2":{"level":2}}}}',1797959640854,NULL);
INSERT INTO pages VALUES('01MAFBXSMDEQEKH18JWAQQ30XC','01MAFBXSM8Z8RPHQB0YX3WWY50','team','Team','{"id":"01MAFBXSMD6R0W6PEKNNVWHX75","kind":"section","style":{"padding":"48px 24px"},"children":[{"id":"01MAFBXSMD2ZZCEQM7K2QD68V6","kind":"heading","style":{"font-size":"2rem"},"text":"About"}]}','{}',1797959640884,'team','Team','{"id":"01MAFBXSMD6R0W6PEKNNVWHX75","kind":"section","style":{"padding":"48px 24px"},"children":[{"id":"01MAFBXSMD2ZZCEQM7K2QD68V6","kind":"heading","style":{"font-size":"2rem"},"text":"About"}]}','{}',1797959640886,NULL);
INSERT INTO pages VALUES('01MAFBXSMF3RRWM1PMFEQS51WQ','01MAFBXSM8Z8RPHQB0YX3WWY50','news','News, edited','{"id":"01MAFBXSMFA31F42YSAD6N0WQW","kind":"section","style":{"padding":"48px 24px"},"children":[{"id":"01MAFBXSMFT1MA2NZT50QAGXP7","kind":"heading","style":{"font-size":"2rem"},"text":"News"}]}','{}',1797959640917,'news','News','{"id":"01MAFBXSMFA31F42YSAD6N0WQW","kind":"section","style":{"padding":"48px 24px"},"children":[{"id":"01MAFBXSMFT1MA2NZT50QAGXP7","kind":"heading","style":{"font-size":"2rem"},"text":"News"}]}','{}',1797959640827,NULL);
INSERT INTO pages VALUES('01MAFBXSMGKMJMTN0EVKK9NF96','01MAFBXSM8Z8RPHQB0YX3WWY50','plan','Plan','{"id":"01MAFBXSMGA9GKQ41MEW3XS4VV","kind":"section","style":{"padding":"48px 24px"},"children":[{"id":"01MAFBXSMGQHEAH871GKHDBPMJ","kind":"heading","style":{"font-size":"2rem"},"text":"Plan"}]}','{}',1797959640720,NULL,NULL,NULL,NULL,NULL,NULL);
CREATE TABLE collections (
    id      TEXT PRIMARY KEY,
    site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    name    TEXT NOT NULL,
    slug    TEXT NOT NULL,
    UNIQUE (site_id, slug)
);
INSERT INTO collections VALUES('01MAFBXSN0B6MSGHWHMB98G349','01MAFBXSM8Z8RPHQB0YX3WWY50','Posts','posts');
INSERT INTO collections VALUES('01MAFBXSN1ENTRFG4SM6ZFM3AC','01MAFBXSM8Z8RPHQB0YX3WWY50','Authors','authors');
CREATE TABLE fields (
    id            TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    key           TEXT NOT NULL,
    type          TEXT NOT NULL
                  CHECK (type IN ('text', 'richtext', 'number', 'date', 'image', 'ref', 'bool')),
    required      INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0, 1)),
    position      INTEGER NOT NULL DEFAULT 0,
    UNIQUE (collection_id, key)
);
INSERT INTO fields VALUES('01MAFBXSN0DBVXM8VJ0885CH1A','01MAFBXSN0B6MSGHWHMB98G349','Title','title','text',1,0);
INSERT INTO fields VALUES('01MAFBXSN0RFK0HQ3ANS6E3A22','01MAFBXSN0B6MSGHWHMB98G349','Author','author','text',0,1);
INSERT INTO fields VALUES('01MAFBXSN05GJMQW3N3JYZR1Y7','01MAFBXSN0B6MSGHWHMB98G349','Excerpt','excerpt','text',0,2);
INSERT INTO fields VALUES('01MAFBXSN0V2NW5AD9N39G8C4S','01MAFBXSN0B6MSGHWHMB98G349','Body','body','text',0,3);
INSERT INTO fields VALUES('01MAFBXSN1E8TPENJ8HFEYHPSS','01MAFBXSN1ENTRFG4SM6ZFM3AC','Title','title','text',1,0);
INSERT INTO fields VALUES('01MAFBXSN2M892TWWFN7ZSSS1A','01MAFBXSN0B6MSGHWHMB98G349','Written by','written_by','ref',0,4);
INSERT INTO fields VALUES('01MAFBXSN3PH184R9GYGKDER7G','01MAFBXSN0B6MSGHWHMB98G349','Views','views','number',0,5);
INSERT INTO fields VALUES('01MAFBXSN3SS4RZASQNKHBH9HY','01MAFBXSN0B6MSGHWHMB98G349','Featured','featured','bool',0,6);
CREATE TABLE items (
    id            TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    slug          TEXT NOT NULL,
    data_json     TEXT NOT NULL
                  CHECK (json_valid(data_json) AND json_type(data_json) = 'object'),
    status        TEXT NOT NULL CHECK (status IN ('draft', 'published')),
    updated_at    INTEGER NOT NULL,
    UNIQUE (collection_id, slug)
);
INSERT INTO items VALUES('01MAFBXSN4A5B6NNSB2J259YN2','01MAFBXSN1ENTRFG4SM6ZFM3AC','ann','{"title":"Ann"}','published',1797959640740);
INSERT INTO items VALUES('01MAFBXSNTPBXWFFHSD34WWRXS','01MAFBXSN0B6MSGHWHMB98G349','live-one','{"body":"<p>Hello <strong>you</strong></p>","excerpt":"Out there","featured":true,"title":"Live one","views":12,"written_by":"01MAFBXSN4A5B6NNSB2J259YN2"}','published',1797959640762);
INSERT INTO items VALUES('01MAFBXSPCPYTBCT3XY57JJBAM','01MAFBXSN0B6MSGHWHMB98G349','a-second','{"excerpt":"Also out","title":"A second"}','published',1797959640780);
INSERT INTO items VALUES('01MAFBXSPYXCCT71XS3QWD7SXP','01MAFBXSN0B6MSGHWHMB98G349','draft-one','{"title":"Draft one"}','draft',1797959640798);
CREATE TABLE versions (
    id            TEXT PRIMARY KEY,
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    target_kind   TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id     TEXT NOT NULL,
    snapshot_json TEXT NOT NULL CHECK (json_valid(snapshot_json)),
    author_id     TEXT,
    created_at    INTEGER NOT NULL
, name TEXT NOT NULL DEFAULT '');
INSERT INTO versions VALUES('01MAFBXSQ32MX3A5N4NC9HDNTP','01MAFBXSM8Z8RPHQB0YX3WWY50','page','01MAFBXSMBHPK0093D2ET2C9RJ','{"seo":{"import":{"nodes":{"01JZZZZZZZZZZZZZZZZZZZZZZ2":{"level":2}}}},"tree":{"children":[{"children":[{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ2","kind":"heading","text":"Title"},{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ3","kind":"text","text":"x"}],"id":"01JZZZZZZZZZZZZZZZZZZZZZZ1","kind":"collection-list"},{"children":[{"id":"01MAFBXSMBKCSGB5NMQX9PA2ZV","kind":"heading","style":{"font-size":"2rem"},"text":"Welcome"}],"id":"01MAFBXSMB7M0PPX0SHQFMF57B","kind":"section","style":{"padding":"48px 24px"}}],"id":"01MAFBXSMBHPK0093D2ET2C9RJ","kind":"page"}}','01MAFBXSM6E6JD76H8ZRXQ4QDG',1797959640803,'Before launch');
CREATE TABLE users (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL COLLATE NOCASE UNIQUE,
    role       TEXT NOT NULL CHECK (role IN ('owner', 'editor', 'viewer')),
    created_at INTEGER NOT NULL
, display_name TEXT, email TEXT COLLATE NOCASE);
INSERT INTO users VALUES('01MAFBXSKG19WV42BJZEMSJ43Q','Owner','owner',1797959640688,NULL,'owner@example.com');
INSERT INTO users VALUES('01MAFBXSM6E6JD76H8ZRXQ4QDG','Eddie','editor',1797959640710,NULL,'eddie@example.com');
CREATE TABLE passkeys (
    credential_id TEXT PRIMARY KEY,           -- base64url, as the browser reports it
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    public_key    BLOB NOT NULL,              -- SEC1 uncompressed P-256 point (65 bytes)
    sign_count    INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL,
    last_used_at  INTEGER
, label TEXT NOT NULL DEFAULT 'Original passkey');
CREATE TABLE sessions (
    token_hash BLOB PRIMARY KEY CHECK (length(token_hash) = 32),
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
, device TEXT NOT NULL DEFAULT 'Browser', session_id TEXT);
CREATE TABLE invites (
    token_hash BLOB PRIMARY KEY CHECK (length(token_hash) = 32),
    role       TEXT NOT NULL CHECK (role IN ('owner', 'editor', 'viewer')),
    created_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    used_at    INTEGER
, public_id TEXT);
CREATE TABLE challenges (
    challenge_hash BLOB PRIMARY KEY CHECK (length(challenge_hash) = 32),
    kind           TEXT NOT NULL CHECK (kind IN ('setup', 'invite', 'login')),
    payload        TEXT NOT NULL DEFAULT '{}'
                   CHECK (json_valid(payload) AND json_type(payload) = 'object'),
    ip             TEXT NOT NULL,             -- client address, for per-IP caps
    expires_at     INTEGER NOT NULL
);
CREATE TABLE audit_log (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    at      INTEGER NOT NULL,
    event   TEXT NOT NULL,
    actor   TEXT,
    subject TEXT,
    ip      TEXT,
    detail  TEXT
);
INSERT INTO audit_log VALUES(1,1797959640688,'setup','01MAFBXSKG19WV42BJZEMSJ43Q','01MAFBXSKG19WV42BJZEMSJ43Q','127.0.0.1',NULL);
INSERT INTO audit_log VALUES(2,1797959640691,'invite_created','01MAFBXSKG19WV42BJZEMSJ43Q',NULL,'127.0.0.1','editor');
INSERT INTO audit_log VALUES(3,1797959640710,'invite_redeemed','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSM6E6JD76H8ZRXQ4QDG','127.0.0.1','editor');
INSERT INTO audit_log VALUES(4,1797959640716,'page.create','01MAFBXSKG19WV42BJZEMSJ43Q','01MAFBXSMBHPK0093D2ET2C9RJ','127.0.0.1',NULL);
INSERT INTO audit_log VALUES(5,1797959640717,'page.create','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMDEQEKH18JWAQQ30XC','127.0.0.1',NULL);
INSERT INTO audit_log VALUES(6,1797959640719,'page.create','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMF3RRWM1PMFEQS51WQ','127.0.0.1',NULL);
INSERT INTO audit_log VALUES(7,1797959640720,'page.create','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMGKMJMTN0EVKK9NF96','127.0.0.1',NULL);
INSERT INTO audit_log VALUES(8,1797959640734,'media.upload','01MAFBXSM6E6JD76H8ZRXQ4QDG','e085454bdbbb3e57a0cdd4eaec1006d3c2ed6175a31d44b8b2cfba97c90d5748','127.0.0.1','image/png 128B 0 variants');
INSERT INTO audit_log VALUES(9,1797959640801,'change_record','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMBHPK0093D2ET2C9RJ','127.0.0.1','01MAFBXSQ1E5JWMQ5HZ3EDCSYP');
INSERT INTO audit_log VALUES(10,1797959640802,'change_keep','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMBHPK0093D2ET2C9RJ','127.0.0.1','01MAFBXSQ1E5JWMQ5HZ3EDCSYP');
INSERT INTO audit_log VALUES(11,1797959640803,'version_save','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMBHPK0093D2ET2C9RJ','127.0.0.1','01MAFBXSQ32MX3A5N4NC9HDNTP');
INSERT INTO audit_log VALUES(12,1797959640805,'page.publish','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMDEQEKH18JWAQQ30XC',NULL,NULL);
INSERT INTO audit_log VALUES(13,1797959640828,'page.publish','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMF3RRWM1PMFEQS51WQ',NULL,NULL);
INSERT INTO audit_log VALUES(14,1797959640855,'page.publish','01MAFBXSKG19WV42BJZEMSJ43Q','01MAFBXSMBHPK0093D2ET2C9RJ',NULL,NULL);
INSERT INTO audit_log VALUES(15,1797959640885,'page.update','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMDEQEKH18JWAQQ30XC',NULL,NULL);
INSERT INTO audit_log VALUES(16,1797959640886,'page.publish','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMDEQEKH18JWAQQ30XC',NULL,NULL);
INSERT INTO audit_log VALUES(17,1797959640917,'page.update','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMF3RRWM1PMFEQS51WQ',NULL,NULL);
INSERT INTO audit_log VALUES(18,1797959640920,'page.schedule','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMGKMJMTN0EVKK9NF96',NULL,NULL);
INSERT INTO audit_log VALUES(19,1797959640922,'page.approval.submit','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSMF3RRWM1PMFEQS51WQ',NULL,NULL);
INSERT INTO audit_log VALUES(20,1797959640923,'page.approval.approve','01MAFBXSKG19WV42BJZEMSJ43Q','01MAFBXSMF3RRWM1PMFEQS51WQ',NULL,NULL);
CREATE TABLE media (
    id            TEXT PRIMARY KEY CHECK (length(id) = 64),
    mime          TEXT NOT NULL
                  CHECK (mime IN ('image/jpeg', 'image/png', 'image/webp', 'image/gif', 'image/svg+xml')),
    ext           TEXT NOT NULL CHECK (ext IN ('jpg', 'png', 'webp', 'gif', 'svg')),
    bytes         INTEGER NOT NULL CHECK (bytes >= 0),  -- size of the stored (sanitized) original
    width         INTEGER NOT NULL CHECK (width >= 0),  -- 0 = unknown (SVG without a size)
    height        INTEGER NOT NULL CHECK (height >= 0),
    original_name TEXT NOT NULL,                        -- display only, never used as a path
    alt           TEXT NOT NULL DEFAULT '',
    uploaded_by   TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL
);
INSERT INTO media VALUES('e085454bdbbb3e57a0cdd4eaec1006d3c2ed6175a31d44b8b2cfba97c90d5748','image/png','png',128,40,30,'a.png','','01MAFBXSM6E6JD76H8ZRXQ4QDG',1797959640734);
CREATE TABLE media_variants (
    media_id TEXT NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    width    INTEGER NOT NULL CHECK (width > 0),
    height   INTEGER NOT NULL CHECK (height > 0),
    bytes    INTEGER NOT NULL CHECK (bytes >= 0),
    PRIMARY KEY (media_id, width)
);
CREATE TABLE changes (
    id            TEXT PRIMARY KEY,
    page_id       TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    source        TEXT NOT NULL CHECK (source IN ('user', 'ai')),
    status        TEXT NOT NULL CHECK (status IN ('proposed', 'kept', 'undone')),
    patch_json    TEXT NOT NULL
                  CHECK (json_valid(patch_json) AND json_type(patch_json) = 'array'),
    inverse_json  TEXT NOT NULL
                  CHECK (json_valid(inverse_json) AND json_type(inverse_json) = 'array'),
    created_by    TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    kept_seq      INTEGER
);
INSERT INTO changes VALUES('01MAFBXSQ1E5JWMQ5HZ3EDCSYP','01MAFBXSMBHPK0093D2ET2C9RJ','01MAFBXSM8Z8RPHQB0YX3WWY50','user','kept','[{"op":"insert","parent":"01MAFBXSMBHPK0093D2ET2C9RJ","index":0,"node":{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ1","kind":"collection-list","props":{},"children":[{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ2","kind":"heading","props":{"level":2,"text":"Title"},"children":[]},{"id":"01JZZZZZZZZZZZZZZZZZZZZZZ3","kind":"text","props":{"text":"x"},"children":[]}]}}]','[{"op":"remove","id":"01JZZZZZZZZZZZZZZZZZZZZZZ1"}]','01MAFBXSM6E6JD76H8ZRXQ4QDG',1797959640801,1797959640802,1);
CREATE TABLE ai_prompts (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    site_id     TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    page_id     TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    body        TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 4000),
    created_at  INTEGER NOT NULL
);
CREATE TABLE passwords (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    password_hash TEXT NOT NULL,
    recovery_hash BLOB NOT NULL UNIQUE CHECK(length(recovery_hash) = 32)
);
CREATE TABLE site_appearance (
    site_id TEXT PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    document TEXT NOT NULL CHECK(json_valid(document))
);
CREATE TABLE forms (
    id TEXT PRIMARY KEY NOT NULL,
    site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    fields TEXT NOT NULL CHECK (json_valid(fields) AND json_type(fields) = 'array'),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at INTEGER NOT NULL
, settings TEXT NOT NULL DEFAULT '{}'
    CHECK (json_valid(settings) AND json_type(settings) = 'object'));
CREATE TABLE form_submissions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    form_id TEXT NOT NULL REFERENCES forms(id) ON DELETE CASCADE,
    answers TEXT NOT NULL CHECK (json_valid(answers) AND json_type(answers) = 'array'),
    created_at INTEGER NOT NULL
);
CREATE TABLE metric_sites (
    site_id TEXT PRIMARY KEY NOT NULL REFERENCES sites(id) ON DELETE CASCADE
);
CREATE TABLE page_measurements (
    site_id TEXT NOT NULL REFERENCES metric_sites(site_id) ON DELETE CASCADE,
    view_id TEXT NOT NULL,
    day INTEGER NOT NULL,
    viewed INTEGER NOT NULL DEFAULT 0,
    lcp REAL,
    inp REAL,
    cls REAL, page_id TEXT REFERENCES pages(id) ON DELETE SET NULL,
    PRIMARY KEY(site_id, view_id)
) WITHOUT ROWID;
CREATE TABLE page_schedules (
    page_id TEXT PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    actor TEXT REFERENCES users(id) ON DELETE SET NULL,
    publish_at TEXT NOT NULL,
    due_at INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'published', 'stale', 'failed'))
);
INSERT INTO page_schedules VALUES('01MAFBXSMGKMJMTN0EVKK9NF96','01MAFBXSM6E6JD76H8ZRXQ4QDG','2028-01-26T17:14:00.000Z',1832519640000,'pending');
CREATE TABLE page_approvals (
    page_id TEXT PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK (status IN ('draft', 'in_review', 'changes_requested', 'approved')),
    revision TEXT NOT NULL,
    submitted_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    reviewed_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    note TEXT NOT NULL
);
INSERT INTO page_approvals VALUES('01MAFBXSMF3RRWM1PMFEQS51WQ','approved','zjB3IU7MRHrnx_Gz4e4LuMxdxPRqKo9wvIzpmsPUL7w','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSKG19WV42BJZEMSJ43Q','Fine');
CREATE TABLE page_comment_threads (
    id TEXT PRIMARY KEY,
    page_id TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    node_id TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    resolved_at TEXT
);
INSERT INTO page_comment_threads VALUES('01MAFBXSTWCTH0BMRFCYK2JZ1X','01MAFBXSMBHPK0093D2ET2C9RJ','01MAFBXSMBHPK0093D2ET2C9RJ','2026-12-22T17:14:00.924Z',NULL);
CREATE TABLE page_comment_messages (
    sequence INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE,
    thread_id TEXT NOT NULL REFERENCES page_comment_threads(id) ON DELETE CASCADE,
    author_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    body TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO page_comment_messages VALUES(1,'01MAFBXSTW2MX0BTBF8C4RHYGN','01MAFBXSTWCTH0BMRFCYK2JZ1X','01MAFBXSM6E6JD76H8ZRXQ4QDG','Is this right?','2026-12-22T17:14:00.924Z');
CREATE TABLE editorial_notifications (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    recipient_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    actor_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK (kind IN ('comment', 'reply', 'resolved', 'reopened',
        'review_submitted', 'review_approved', 'changes_requested', 'review_withdrawn')),
    page_id TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    thread_id TEXT REFERENCES page_comment_threads(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    read_at TEXT
);
INSERT INTO editorial_notifications VALUES('73336732e90c098cecdc82b8ce35f805','01MAFBXSKG19WV42BJZEMSJ43Q','01MAFBXSM6E6JD76H8ZRXQ4QDG','review_submitted','01MAFBXSMF3RRWM1PMFEQS51WQ',NULL,'2026-12-22T17:14:00.922Z',NULL);
INSERT INTO editorial_notifications VALUES('9754b8c3982abb9f68ecd2bd9332d8a0','01MAFBXSM6E6JD76H8ZRXQ4QDG','01MAFBXSKG19WV42BJZEMSJ43Q','review_approved','01MAFBXSMF3RRWM1PMFEQS51WQ',NULL,'2026-12-22T17:14:00.923Z',NULL);
INSERT INTO editorial_notifications VALUES('bc583b05d8fe9196e344b8c51852147f','01MAFBXSKG19WV42BJZEMSJ43Q','01MAFBXSM6E6JD76H8ZRXQ4QDG','comment','01MAFBXSMBHPK0093D2ET2C9RJ','01MAFBXSTWCTH0BMRFCYK2JZ1X','2026-12-22T17:14:00.924Z',NULL);
CREATE TABLE webhooks (
    id          TEXT PRIMARY KEY,
    url         TEXT NOT NULL CHECK (length(url) BETWEEN 8 AND 2048),
    events      TEXT NOT NULL CHECK (
                    json_valid(events)
                    AND json_type(events) = 'array'
                    AND json_array_length(events) BETWEEN 1 AND 4
                ),
    nonce       BLOB NOT NULL CHECK (length(nonce) = 12),
    ciphertext  BLOB NOT NULL CHECK (length(ciphertext) > 16 AND length(ciphertext) <= 512),
    enabled     INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE TABLE webhook_deliveries (
    id             TEXT PRIMARY KEY,
    webhook_id     TEXT NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE,
    event          TEXT NOT NULL CHECK (length(event) BETWEEN 1 AND 64),
    status         TEXT NOT NULL CHECK (status IN ('pending', 'success', 'failed')),
    response_code  INTEGER,
    error          TEXT CHECK (error IS NULL OR length(error) <= 200),
    attempts       INTEGER NOT NULL CHECK (attempts >= 0),
    created_at     INTEGER NOT NULL,
    completed_at   INTEGER
);
CREATE TABLE site_extensions (
    site_id      TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    extension_id TEXT NOT NULL,
    enabled      INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    config_json  TEXT NOT NULL DEFAULT '{}'
                 CHECK (json_valid(config_json) AND json_type(config_json) = 'object'),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (site_id, extension_id)
);
CREATE TABLE page_redirects (
    id         TEXT PRIMARY KEY,
    site_id    TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    from_slug  TEXT NOT NULL,
    to_slug    TEXT NOT NULL,
    page_id    TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    UNIQUE (site_id, from_slug)
);
INSERT INTO page_redirects VALUES('01MAFBXSSPDHYZFWEVS9BY9QY6','01MAFBXSM8Z8RPHQB0YX3WWY50','about','team','01MAFBXSMDEQEKH18JWAQQ30XC',1797959640886);
CREATE TABLE IF NOT EXISTS "ai_credentials" (
    user_id     TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    provider    TEXT NOT NULL CHECK (provider IN (
                    'openai', 'anthropic', 'google', 'mistral', 'groq', 'xai', 'custom'
                )),
    model       TEXT NOT NULL CHECK (length(model) BETWEEN 1 AND 128),
    base_url    TEXT CHECK (base_url IS NULL OR (length(base_url) BETWEEN 8 AND 512)),
    nonce       BLOB CHECK (nonce IS NULL OR length(nonce) = 12),
    ciphertext  BLOB CHECK (
                    ciphertext IS NULL
                    OR (length(ciphertext) > 16 AND length(ciphertext) <= 512)
                ),
    hint        TEXT NOT NULL CHECK (length(hint) BETWEEN 1 AND 8),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    CHECK (
        (provider = 'custom' AND base_url IS NOT NULL)
        OR (provider <> 'custom' AND base_url IS NULL)
    ),
    CHECK (
        (nonce IS NULL AND ciphertext IS NULL)
        OR (nonce IS NOT NULL AND ciphertext IS NOT NULL)
    ),
    CHECK (
        provider = 'custom' OR (nonce IS NOT NULL AND ciphertext IS NOT NULL)
    )
);
CREATE TABLE deploy_targets (
    kind              TEXT PRIMARY KEY CHECK (kind IN (
                          'cloudflare', 'netlify', 's3', 'webhook'
                      )),
    config            TEXT NOT NULL CHECK (
                          json_valid(config) AND json_type(config) = 'object'
                      ),
    nonce             BLOB CHECK (nonce IS NULL OR length(nonce) = 12),
    ciphertext        BLOB CHECK (
                          ciphertext IS NULL
                          OR (length(ciphertext) > 16 AND length(ciphertext) <= 2048)
                      ),
    hint              TEXT CHECK (hint IS NULL OR length(hint) BETWEEN 1 AND 8),
    auto_deploy       INTEGER NOT NULL CHECK (auto_deploy IN (0, 1)),
    last_status       TEXT CHECK (
                          last_status IS NULL
                          OR last_status IN ('success', 'failed', 'running')
                      ),
    last_error        TEXT CHECK (last_error IS NULL OR length(last_error) <= 400),
    last_deployed_at  INTEGER,
    updated_at        INTEGER NOT NULL,
    CHECK ((nonce IS NULL) = (ciphertext IS NULL))
);
INSERT INTO sqlite_sequence VALUES('audit_log',20);
CREATE TRIGGER pages_delete_versions
AFTER DELETE ON pages
BEGIN
    DELETE FROM versions WHERE target_kind = 'page' AND target_id = OLD.id;
END;
CREATE TRIGGER items_delete_versions
AFTER DELETE ON items
BEGIN
    DELETE FROM versions WHERE target_kind = 'item' AND target_id = OLD.id;
END;
CREATE TRIGGER sessions_assign_id AFTER INSERT ON sessions
WHEN NEW.session_id IS NULL
BEGIN
    UPDATE sessions SET session_id = lower(hex(randomblob(16))) WHERE token_hash = NEW.token_hash;
END;
CREATE TRIGGER invites_assign_id AFTER INSERT ON invites
WHEN NEW.public_id IS NULL
BEGIN
    UPDATE invites SET public_id = lower(hex(randomblob(16))) WHERE token_hash = NEW.token_hash;
END;
CREATE TRIGGER page_schedules_stale
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json
BEGIN
    UPDATE page_schedules SET status = 'stale'
    WHERE page_id = NEW.id AND status = 'pending';
END;
CREATE TRIGGER page_approvals_invalidate
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json, updated_at ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json OR OLD.updated_at IS NOT NEW.updated_at
BEGIN
    UPDATE page_approvals SET status = 'draft'
    WHERE page_id = NEW.id AND status IN ('approved', 'in_review');
    UPDATE page_schedules SET status = 'stale'
    WHERE page_id = NEW.id AND status = 'pending'
        AND EXISTS (SELECT 1 FROM page_approvals WHERE page_id = NEW.id);
END;
CREATE TRIGGER page_approvals_submitter_removed
AFTER UPDATE OF submitted_by ON page_approvals
WHEN OLD.submitted_by IS NOT NULL AND NEW.submitted_by IS NULL AND NEW.status = 'in_review'
BEGIN
    UPDATE page_approvals SET status = 'draft' WHERE page_id = NEW.page_id;
END;
CREATE INDEX items_collection_status_idx ON items (collection_id, status);
CREATE INDEX versions_target_idx
    ON versions (target_kind, target_id, created_at DESC);
CREATE INDEX versions_site_idx ON versions (site_id);
CREATE INDEX passkeys_user ON passkeys(user_id);
CREATE INDEX sessions_user ON sessions(user_id);
CREATE INDEX sessions_expiry ON sessions(expires_at);
CREATE INDEX challenges_expiry ON challenges(expires_at);
CREATE INDEX challenges_ip ON challenges(ip);
CREATE INDEX media_created ON media(created_at DESC, id DESC);
CREATE INDEX changes_page_created_idx
    ON changes (page_id, created_at DESC, id DESC);
CREATE INDEX changes_site_idx ON changes (site_id);
CREATE INDEX changes_page_status_idx ON changes (page_id, status);
CREATE INDEX changes_page_kept_seq_idx
    ON changes (page_id, kept_seq);
CREATE INDEX ai_prompts_user_page_idx
    ON ai_prompts (user_id, page_id, created_at DESC, id DESC);
CREATE UNIQUE INDEX pages_published_slug_idx
    ON pages (site_id, published_slug) WHERE published_at IS NOT NULL;
CREATE INDEX items_collection_status_slug_idx
    ON items (collection_id, status, slug);
CREATE INDEX items_collection_status_updated_idx
    ON items (collection_id, status, updated_at, slug);
CREATE INDEX pages_slug_id_idx ON pages (slug, id);
CREATE UNIQUE INDEX sessions_public_id ON sessions(session_id);
CREATE UNIQUE INDEX invites_public_id ON invites(public_id);
CREATE INDEX invites_recent ON invites(created_at DESC, public_id DESC);
CREATE INDEX pages_recent ON pages(updated_at DESC, id DESC);
CREATE INDEX audit_page_history ON audit_log(subject, id DESC);
CREATE INDEX forms_site ON forms(site_id, created_at DESC, id DESC);
CREATE INDEX form_submissions_recent ON form_submissions(form_id, id DESC);
CREATE INDEX measurement_days ON page_measurements(site_id, day);
CREATE INDEX measurement_pages ON page_measurements(page_id, site_id, day);
CREATE INDEX page_schedules_due ON page_schedules(due_at, page_id) WHERE status = 'pending';
CREATE INDEX page_comment_threads_page ON page_comment_threads (page_id, created_at, id);
CREATE INDEX page_comment_messages_thread ON page_comment_messages (thread_id, sequence);
CREATE INDEX editorial_notifications_recipient
    ON editorial_notifications (recipient_id, created_at DESC, id DESC);
CREATE INDEX editorial_notifications_unread
    ON editorial_notifications (recipient_id) WHERE read_at IS NULL;
CREATE INDEX editorial_notifications_page ON editorial_notifications (page_id);
CREATE INDEX editorial_notifications_thread ON editorial_notifications (thread_id);
CREATE INDEX webhook_deliveries_webhook_created_idx
    ON webhook_deliveries (webhook_id, created_at DESC, id DESC);
CREATE INDEX site_extensions_site_idx ON site_extensions (site_id);
CREATE INDEX pages_site_deleted_idx
    ON pages (site_id, deleted_at);
CREATE INDEX page_redirects_page_idx
    ON page_redirects (page_id);
CREATE UNIQUE INDEX users_email ON users(email);
COMMIT;
