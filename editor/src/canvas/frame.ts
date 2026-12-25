import base from '../../../crates/gesso-render/src/base.css?raw';
import embed from '../../../crates/gesso-render/src/embed.css?raw';
import files from '../../../crates/gesso-render/src/files.css?raw';
import pager from '../../../crates/gesso-render/src/pager.css?raw';
import rich from '../../../crates/gesso-render/src/richtext.css?raw';
import richDark from '../../../crates/gesso-render/src/richtext-dark.css?raw';
import sites from 'virtual:icons/sites';
import states from 'virtual:styles/states';
import { blockOf, BLOCK_KINDS } from '../blocks/registry';
import { cssOk } from './css';
import { embedOf } from './embed';
import { kindLabel } from './kinds';
import { sourceName } from './names';
import { BLOCKS, richNodes, RULES } from './rich';
import { bootCanvas } from './runtime';
import { publishedUrl } from './url';
import { t } from '../words';

/**
 * Editor-only marks. The page itself is styled by the published stylesheets above, so a rule
 * here must not move or recolour anything that shows on the published page.
 */
const CHROME = [
  '#page{display:contents}',
  'body{user-select:none}',
  'a,button{cursor:default}',
  '.direct [data-text]{cursor:text}',
  // Room for the label when a selected block is scrolled into view.
  '[data-node-id]{scroll-margin:32px}',
  '.waiting *{cursor:progress}',
  '[contenteditable]{user-select:text;cursor:text;outline:none}',
  // Words that came and went, in the history of a page.
  'ins[data-dye]{color:#0c5c40;background:#d9f4e7;text-decoration:underline;text-decoration-thickness:1px}',
  'del[data-dye]{color:#8f2116;background:#ffe5e1;text-decoration:line-through}',
  '[data-proposed]{outline:2px dashed #7a5af8;outline-offset:3px}',
  '[data-draft]::before{content:attr(data-draft);position:absolute;transform:translateY(-100%);white-space:nowrap;padding:2px 8px;border-radius:4px;font:400 12px/18px system-ui,sans-serif;letter-spacing:0;text-align:left;color:#5d5b54;background:#f4f3ee}',
  // Shown only where the published page has nothing, or a box without height.
  '[data-empty]{display:grid;place-items:center;min-height:48px;background:#f4f3ee;outline:1px dashed #918f86;outline-offset:-1px}',
  '[data-empty]::before,[data-note]::before{content:attr(data-empty) attr(data-note);display:block;box-sizing:border-box;width:100%;padding:15px;font:400 13px/18px system-ui,sans-serif;letter-spacing:0;text-align:center;color:#5d5b54;background:#f4f3ee}',
  // The whole box can be pressed.
  '[data-choose]::before{width:auto;padding:9px 14px;border:1px solid;border-radius:7px;background:#fff}',
  '[data-note]>*{opacity:.5}',
  // Words to come, which visitors do not see. In the type of the page, so nothing moves when they are written.
  '[data-ghost]:empty::before,[data-ghost][contenteditable]:has(>br:only-child)::before{content:attr(data-ghost);opacity:.6}',
  // The other items of a list, which follow the one that is being edited.
  '[data-twin]{outline:1px dashed #d6361499;outline-offset:2px}',
  '.gesso-rich :is(input,video,audio),.gesso-audio audio,.site-form *,.gesso-search *{pointer-events:none}',
  '[data-card]{position:absolute;inset:0;display:grid;place-content:center;justify-items:center;gap:6px;padding:12px;font:400 14px/20px system-ui,sans-serif;text-align:center;color:#4a4a52;background:#ededf0}',
  '[data-card] b{color:#18181b;font-size:16px}',
  '#ui{position:fixed;inset:0;overflow:hidden;pointer-events:none;z-index:2147483647}',
  '#ui>*{position:absolute}',
  '#ui>[hidden],#plug[hidden],#tip:empty{display:none}',
  '#hover{outline:1px solid #918f86;outline-offset:-1px}',
  // With a light edge on both sides, for pages of the same colour.
  '#sel{outline:2px solid #d63614;outline-offset:-2px;box-shadow:0 0 0 1px #fffc,inset 0 0 0 3px #fffc}',
  // Whoever writes sees one soft frame. The name of the block is only read out.
  '.direct :is(#sel,#hover){border-radius:7px}',
  '.direct #sel-bar{clip-path:inset(50%)}',
  '#lock{outline:2px solid #5742cf;outline-offset:-2px}',
  '#sel-bar,#tip,#lock-open{position:absolute;left:0;top:0;transform:translateY(-100%);font:11px/16px system-ui,sans-serif;letter-spacing:0;white-space:nowrap;color:#fff}',
  '#sel-bar,#tip,#lock-open{zoom:var(--z,1)}',
  '#sel-bar{display:flex;align-items:flex-end}',
  '#tip,#sel-label{padding:0 6px}',
  // At the top of the page there is no room above: the label goes inside.
  '#ui .low>*{transform:none}',
  '#sel-label{background:#d63614}',
  '#tip{background:#5742cf}',
  '#plug{pointer-events:auto;cursor:pointer;display:flex;align-items:center;gap:4px;border:0;margin:0 0 0 1px;padding:4px 8px;font:inherit;color:#fff;background:#a32508}',
  '#plug svg{display:block}',
  '#lock-open{pointer-events:auto;cursor:pointer;border:0;padding:5px 10px;font-size:12px;background:#5742cf}',
  ':is(#plug,#lock-open):focus-visible{outline:2px solid #fff;outline-offset:-4px}',
].join('');

/** A stylesheet the way a published page carries it: `stylesheet()` in gesso-render's richtext.rs. */
export const published = (css: string) =>
  css.split('\n').map((line) => line.trim()).filter((line) => !line.startsWith('/*')).join('');

/** Exact bytes of the canvas `<style>` element. The editor build hashes this for CSP. */
export const FRAME_STYLE = base.trim() + embed.trim() + published(rich) + published(richDark) + published(files) + published(pager) + CHROME;

const NAMES = Object.fromEntries(BLOCK_KINDS.flatMap((kind) => [[kind, kindLabel(kind)], ...Object.entries(blockOf(kind)?.called ?? {})]));

/** Exact bytes of the canvas `<script>` element. The editor build hashes this for CSP. */
export const FRAME_SCRIPT = '(' + bootCanvas + ')(' + [publishedUrl, cssOk, embedOf, richNodes, JSON.stringify(RULES), BLOCKS, sourceName, JSON.stringify(NAMES), JSON.stringify(sites), JSON.stringify(states)].join(',') + ')';

/** Static document. User content is never interpolated here; the tree arrives later as JSON. */
export const FRAME_HTML =
  '<!doctype html><html lang="en"><head><meta charset="utf-8">' +
  '<meta name="viewport" content="width=device-width,initial-scale=1"><title>Canvas</title><style>' +
  FRAME_STYLE +
  '</style></head><body><div id="page"></div><div id="ui"><div id="hover" hidden><span id="tip"></span></div>' +
  '<div id="sel" hidden><div id="sel-bar"><span id="sel-label" role="status"></span><button id="plug" type="button" title="' + t('canvas.frame.choose_what_this_block_shows') + '" hidden>' +
  '<svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true"><path d="M6 1v4M10 1v4M3 5h10v2a5 5 0 0 1-10 0zM8 12v3"/></svg>' +
  '<span id="plug-text"></span></button></div></div>' +
  '<div id="lock" hidden><button id="lock-open" type="button"></button></div><div id="tools"></div></div><script>' +
  FRAME_SCRIPT +
  '</script></body></html>';
