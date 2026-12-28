// What a page of the docs does by itself: the boxes with all pages, the buttons that copy, and old links.

/* On a wide screen the list of all pages is always open. Without this script it opens like any other. */
const all = document.getElementById('all-pages');
const wide = matchMedia('(min-width: 860px)');
const open = () => { if (all) all.open = wide.matches; };
open();
wide.addEventListener('change', open);

const KINDS = { shellscript: 'Terminal', json: 'JSON', javascript: 'JavaScript', typescript: 'TypeScript', html: 'HTML', yaml: 'YAML', graphql: 'GraphQL', nginx: 'nginx', caddy: 'Caddy', astro: 'Astro', rust: 'Rust' };
for (const code of document.querySelectorAll('pre > code')) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'copy';
  button.textContent = 'Copy';
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(code.textContent.trimEnd());
      button.textContent = 'Copied';
    } catch {
      getSelection().selectAllChildren(code);
      button.textContent = 'Selected';
    }
    setTimeout(() => { button.textContent = 'Copy'; }, 2000);
  });
  const box = document.createElement('div');
  box.className = 'code';
  box.dataset.name = code.dataset.name ?? KINDS[code.dataset.lang] ?? 'Text';
  code.parentElement.replaceWith(box);
  box.append(code.parentElement, button);
}

/* The keyboard stops at what is wider than its place, and scrolls it with the arrows. */
const wideOnes = new ResizeObserver((boxes) => {
  for (const { target } of boxes) {
    if (target.scrollWidth > target.clientWidth) {
      target.tabIndex = 0;
      target.setAttribute('role', 'group');
      target.setAttribute('aria-label', target.matches('pre') ? target.closest('.code').dataset.name : 'Table');
    } else for (const name of ['tabindex', 'role', 'aria-label']) target.removeAttribute(name);
  }
});
for (const one of document.querySelectorAll('.code pre, .table-scroll')) wideOnes.observe(one);

/* A picture opens in the look that the page has. */
const dark = matchMedia('(prefers-color-scheme: dark)');
for (const link of document.querySelectorAll('figure a[data-dark]')) {
  const light = link.href;
  const choose = () => { link.href = dark.matches ? link.dataset.dark : light; };
  choose();
  dark.addEventListener('change', choose);
}

/* A server never sees what stands behind #. When an old address was sent here, its section may have moved on. */
const lost = location.hash.slice(1);
if (lost && !document.getElementById(lost)) {
  const moved = await fetch('/moved.json').then((answer) => (answer.ok ? answer.json() : {}), () => ({}));
  const ends = Object.values(moved).filter((page) => page[lost] && page[''] === location.pathname).map((page) => page[lost]);
  if (ends[0]) location.replace(ends[0]);
}
