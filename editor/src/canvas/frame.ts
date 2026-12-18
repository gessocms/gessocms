import { cssOk } from './css';
import { bootCanvas } from './runtime';
import { safeUrl } from './sanitize';

const FRAME_CSS = [
  '*,*::before,*::after{box-sizing:border-box}',
  'html,body{margin:0;background:#fff;color:#0a0a0b;font:16px/1.5 system-ui,-apple-system,sans-serif;overflow-x:hidden}',
  'body{position:relative}',
  '#page{min-height:100vh;user-select:none;cursor:default}',
  '.direct :is(h1,h2,h3,p,a,button){cursor:text}',
  '.direct [contenteditable]{outline:2px solid #e44a25;outline-offset:4px}',
  '[contenteditable]{user-select:text;cursor:text;outline:none}',
  'section,div[data-node-id]{display:flex;flex-direction:column;gap:10px}',
  'h1,h2,h3,h4,h5,h6,p,a,button,img{margin:0;width:fit-content;max-width:100%}',
  'h1,h2,h3,h4,h5,h6{letter-spacing:-.03em}',
  'h1{font-size:2.25rem}',
  'p{color:#6b6b73}',
  'a,button{font:inherit;color:inherit;cursor:default;text-decoration:none}',
  'a[data-kind=button],button{border:1px solid #e8e8ec;border-radius:6px;padding:8px 14px;background:#fff}',
  'img{height:auto;display:block}',
  '#hover,#sel{position:absolute;pointer-events:none;box-sizing:border-box;z-index:1}',
  '#hover{outline:1px solid #918f86}',
  '#sel{outline:2px solid #d63614}',
  '[data-proposed]{outline:1px dashed #c4b8ff;outline-offset:3px}',
  '#sel-label{position:absolute;left:-2px;top:0;transform:translateY(-100%);background:#d63614;color:#fff;font:11px/16px system-ui,sans-serif;padding:0 6px;white-space:nowrap}',
].join('');

/** Exact bytes of the canvas `<style>` element. The editor build hashes this for CSP. */
export const FRAME_STYLE = FRAME_CSS;

/** Exact bytes of the canvas `<script>` element. The editor build hashes this for CSP. */
export const FRAME_SCRIPT =
  '(' + bootCanvas.toString() + ')(' + safeUrl.toString() + ',' + cssOk.toString() + ')';

/** Static srcdoc. User content is never interpolated here; the tree arrives later as JSON. */
export const FRAME_SRCDOC =
  '<!doctype html><html lang="en"><head><meta charset="utf-8">' +
  '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; img-src http: https: data:; style-src \'unsafe-inline\'; script-src \'unsafe-inline\'">' +
  '<title>Canvas</title><style>' +
  FRAME_STYLE +
  '</style></head><body><div id="page"></div><div id="hover" hidden></div><div id="sel" hidden><span id="sel-label" role="status"></span></div><script>' +
  FRAME_SCRIPT +
  '</script></body></html>';
