// The only script of the website: the brush, the button Copy, and the menu on a phone. Everything can be read without it.
import type { Live } from '../../editor/src/auth/brush';

const box = document.querySelector<HTMLElement>('.brush');
const calm = matchMedia('(prefers-reduced-motion: reduce)');
let live: Live | undefined;

/** The brush of the sign-in page, alive as it is there. It draws only while something moves, and nothing while nobody sees it. */
async function wake() {
  live?.stop();
  live = undefined;
  box!.querySelector('.air')?.remove();
  box!.classList.remove('live');
  if (calm.matches) return;
  const { start } = await import('../../editor/src/auth/brush');
  const canvas = document.createElement('canvas');
  const air = document.createElement('div');
  air.className = 'air';
  air.append(canvas);
  box!.append(air);
  try {
    live = start(canvas, { intro: true, secret: false });
    box!.classList.add('live');
  } catch {
    air.remove();
  }
}
if (box) {
  void wake();
  calm.addEventListener('change', wake);
}

for (const button of document.querySelectorAll<HTMLButtonElement>('[data-copy]')) {
  if (!navigator.clipboard) break;
  button.hidden = false;
  button.addEventListener('click', async () => {
    const text = button.closest('.code')!.querySelector('code')!.textContent!;
    const said = await navigator.clipboard.writeText(text).then(() => 'Copied', () => 'Select it instead');
    button.textContent = said;
    setTimeout(() => { button.textContent = 'Copy'; }, 2000);
  });
}

const menu = document.querySelector<HTMLDetailsElement>('details.narrow');
menu?.addEventListener('click', (event) => {
  if ((event.target as Element).closest('a')) menu.open = false;
});
document.addEventListener('keydown', (event) => {
  if (event.key !== 'Escape' || !menu?.open) return;
  menu.open = false;
  menu.querySelector('summary')!.focus();
});
document.addEventListener('pointerdown', (event) => {
  if (menu?.open && !menu.contains(event.target as Node)) menu.open = false;
});
