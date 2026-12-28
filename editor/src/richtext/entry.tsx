import look from '../../../crates/gesso-render/src/richtext.css?raw';
import files from '../../../crates/gesso-render/src/files.css?raw';
import parts from '../../../crates/gesso-render/src/parts.css?raw';
import href from './richtext.css?url';
import writing from './text.css?inline';

/** Loaded on demand as `assets/richtext.js`, with its own styles. */
export { RichText } from './RichText';
export { RichTextField } from './RichTextField';

if (!document.querySelector(`link[rel="stylesheet"][href="${href}"]`)) {
  const link = document.createElement('link');
  link.rel = 'stylesheet';
  link.href = href;
  // Without them the text can still be written, so a failure does not stop the editor.
  const ready = new Promise((resolve) => {
    link.onload = link.onerror = resolve;
  });
  document.head.append(link);
  await ready;
  // The published look, with enough weight to win over the styles of the editor around it.
  const published = new CSSStyleSheet();
  published.replaceSync((look + files + parts).replaceAll(':where(', ':is(').replaceAll('.gesso-rich', '.gesso-rich.gesso-rich') + writing);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, published];
}
