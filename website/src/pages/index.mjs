// The pages below the start page. Each has its structure here and its words in src/words/pages, and stands at `id`.
import agencies from './agencies.mjs';
import benchmarks from './benchmarks.mjs';
import changelog from './changelog.mjs';
import compareDirectus from './compare-directus.mjs';
import compareEmdash from './compare-emdash.mjs';
import comparePayload from './compare-payload.mjs';
import compareWordpress from './compare-wordpress.mjs';
import enterprise from './enterprise.mjs';
import migrate from './migrate.mjs';
import playground from './playground.mjs';
import pricing from './pricing.mjs';
import roadmap from './roadmap.mjs';
import security from './security.mjs';
import showcase from './showcase.mjs';

export const PAGES = [playground, migrate, pricing, agencies, enterprise, showcase, compareWordpress, comparePayload, compareDirectus, compareEmdash, benchmarks, security, roadmap, changelog];
