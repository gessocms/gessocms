// The script of every page: the brush, the button Copy, what scrolls, and closing the languages and the menu. Everything can be read without it.
import type { Live } from '../../editor/src/auth/brush';

const box = document.querySelector<HTMLElement>('.brush');
const calm = matchMedia('(prefers-reduced-motion: reduce)');
let live: Live | undefined;
/** Whether the finished picture was there already. Then nobody sees it painted once more: it only comes to life. */
let seen = false;

/** The brush of the sign-in page, alive as it is there. It draws only while something moves, and nothing while nobody sees it. */
async function wake() {
  const { start } = calm.matches ? {} : await import('../../editor/src/auth/brush');
  seen ||= calm.matches || getComputedStyle(box!.querySelector('svg')!).visibility === 'visible';
  live?.stop();
  live = undefined;
  box!.querySelector('.air')?.remove();
  box!.classList.remove('live');
  if (!start || calm.matches) return;
  const canvas = document.createElement('canvas');
  const air = document.createElement('div');
  air.className = 'air';
  air.append(canvas);
  box!.append(air);
  try {
    live = start(canvas, { intro: !seen, secret: false });
    seen = true;
    // The picture goes with the first frame that moves. A program that only draws the page once never gets there, and keeps it.
    requestAnimationFrame(() => box!.classList.toggle('live', canvas.isConnected));
  } catch {
    air.remove();
  }
}
if (box) {
  void wake();
  calm.addEventListener('change', wake);
  // The brush takes its ink from the page when it starts.
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', wake);
}

for (const button of document.querySelectorAll<HTMLButtonElement>('[data-copied]')) {
  if (!navigator.clipboard) break;
  button.hidden = false;
  const [copy, { copied, select }] = [button.textContent, button.dataset];
  button.addEventListener('click', async () => {
    const code = button.closest('.code')!.querySelector('code')!;
    const said = await navigator.clipboard.writeText(code.textContent!).then(() => copied!, () => select!);
    // The prompt for an agent is out of sight until somebody has to select it.
    if (said === select) code.parentElement!.hidden = false;
    const status = document.querySelector('[role=status]')!;
    button.textContent = status.textContent = said;
    setTimeout(() => {
      button.textContent = copy;
      status.textContent = '';
    }, 2000);
  });
}

// The keyboard stops only at what it can scroll there.
const sizes = new ResizeObserver((boxes) => {
  for (const { target } of boxes) {
    if (target.scrollWidth > target.clientWidth) target.setAttribute('tabindex', '0');
    else target.removeAttribute('tabindex');
  }
});
for (const wide of document.querySelectorAll('pre, .scroll')) sizes.observe(wide);

/** The lists at the top and the menu of a phone, which has such lists in it. The inner ones come last. */
const folds = [...document.querySelectorAll<HTMLDetailsElement>('.top details')];
for (const fold of folds) {
  fold.addEventListener('click', (event) => {
    if ((event.target as Element).closest('a')) fold.open = false;
  });
}
document.addEventListener('keydown', (event) => {
  const fold = event.key === 'Escape' && folds.findLast((one) => one.open);
  if (!fold) return;
  fold.open = false;
  fold.querySelector('summary')!.focus();
});
// Closed as soon as somebody goes on elsewhere, with the pointer or the keyboard. Inside the menu of a phone nothing closes by itself, or the next entry would move away under the finger.
for (const away of ['pointerdown', 'focusin']) {
  document.addEventListener(away, (event) => {
    for (const fold of folds) if (fold.open && !(fold.closest('.narrow') ?? fold).contains(event.target as Node)) fold.open = false;
  });
}
