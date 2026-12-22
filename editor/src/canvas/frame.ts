import base from '../../../crates/gesso-render/src/base.css?raw';
import embed from '../../../crates/gesso-render/src/embed.css?raw';
import rich from '../../../crates/gesso-render/src/richtext.css?raw';
import { cssOk } from './css';
import { embedOf } from './embed';
import { BLOCKS, richNodes, RULES } from './rich';
import { bootCanvas } from './runtime';
import { publishedUrl } from './url';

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
  '[contenteditable]{user-select:text;cursor:text;outline:none}',
  '.direct [contenteditable]{outline:2px solid #e44a25;outline-offset:4px}',
  '[data-proposed]{outline:1px dashed #c4b8ff;outline-offset:3px}',
  // Shown only where the published page has nothing, or a box without height.
  '[data-empty]{display:block;min-height:48px;outline:1px dashed #918f86;outline-offset:-1px}',
  '[data-empty]::before,[data-note]::before{content:attr(data-empty) attr(data-note);display:block;box-sizing:border-box;width:100%;padding:15px;font:400 13px/18px system-ui,sans-serif;letter-spacing:0;text-align:center;color:#5d5b54;background:#f4f3ee}',
  '[data-note]>*{opacity:.5}',
  '.gesso-rich input{pointer-events:none}',
  '[data-card]{position:absolute;inset:0;display:grid;place-content:center;justify-items:center;gap:6px;padding:12px;font:400 14px/20px system-ui,sans-serif;text-align:center;color:#c9c7bf}',
  '[data-card] b{color:#fff;font-size:16px}',
  '#ui{position:fixed;inset:0;overflow:hidden;pointer-events:none;z-index:2147483647}',
  '#ui>*{position:absolute}',
  '#ui>[hidden]{display:none}',
  '#hover{outline:1px solid #918f86;outline-offset:-1px}',
  '#sel{outline:2px solid #d63614;outline-offset:-2px}',
  '#lock{outline:2px solid #5742cf;outline-offset:-2px}',
  '#sel-label,#tip,#lock-open{position:absolute;left:0;top:0;transform:translateY(-100%);font:11px/16px system-ui,sans-serif;letter-spacing:0;padding:0 6px;white-space:nowrap;color:#fff}',
  '.low>*{transform:none}',
  '#sel-label{background:#d63614}',
  '#tip{background:#5742cf}',
  '#tip:empty{display:none}',
  '#lock-open{pointer-events:auto;cursor:pointer;border:0;padding:5px 10px;font-size:12px;background:#5742cf}',
  '#lock-open:focus-visible{outline:2px solid #fff;outline-offset:-4px}',
].join('');

/** A stylesheet the way a published page carries it: `stylesheet()` in gesso-render's richtext.rs. */
export const published = (css: string) =>
  css.split('\n').map((line) => line.trim()).filter((line) => !line.startsWith('/*')).join('');

/** Exact bytes of the canvas `<style>` element. The editor build hashes this for CSP. */
export const FRAME_STYLE = base.trim() + embed.trim() + published(rich) + CHROME;

/** Exact bytes of the canvas `<script>` element. The editor build hashes this for CSP. */
export const FRAME_SCRIPT = '(' + bootCanvas + ')(' + [publishedUrl, cssOk, embedOf, richNodes, JSON.stringify(RULES), BLOCKS].join(',') + ')';

/** Static document. User content is never interpolated here; the tree arrives later as JSON. */
export const FRAME_HTML =
  '<!doctype html><html lang="en"><head><meta charset="utf-8">' +
  '<meta name="viewport" content="width=device-width,initial-scale=1"><title>Canvas</title><style>' +
  FRAME_STYLE +
  '</style></head><body><div id="page"></div><div id="ui"><div id="hover" hidden><span id="tip"></span></div>' +
  '<div id="sel" hidden><span id="sel-label" role="status"></span></div>' +
  '<div id="lock" hidden><button id="lock-open" type="button"></button></div></div><script>' +
  FRAME_SCRIPT +
  '</script></body></html>';
