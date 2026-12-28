#!/usr/bin/env node
// Takes every picture again that shows Gesso: the example sites, the pictures of the website and of the
// README, and those of the docs. Run it when a screen or a starter has changed. It stops at the first
// step that does not work any more, and contacts nothing but this computer.
//
//   (cd editor && npm ci && npm run build) && cargo build -p gesso
//   (cd e2e && npm ci) && (cd website && npm ci)
//   node assets/pictures.mjs
//
// GESSO=/path/to/gesso   another program than target/debug/gesso
// CHROMIUM=/path/to/one  another browser than the one of e2e/
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

for (const script of [
  'website/scripts/examples.mjs', 'website/scripts/pictures.mjs', 'docs-site/scripts/pictures.mjs',
  // What was photographed is all there, and can be read at every width.
  'website/scripts/build.mjs', 'website/scripts/look.mjs',
]) {
  console.log(`\n${script}`);
  const { status } = spawnSync(process.execPath, [fileURLToPath(new URL(`../${script}`, import.meta.url))], { stdio: 'inherit' });
  if (status) process.exit(status);
}
console.log('\nLook at the pictures before you commit them: git status --short website docs-site');
