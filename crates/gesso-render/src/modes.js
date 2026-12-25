// Lets visitors choose light or dark colours. The page reads the choice before
// it is drawn. Without this script the device decides.
(() => {
  const root = document.documentElement;
  const KEY = 'gesso-mode';
  const show = (mode) => {
    if (mode === 'light' || mode === 'dark') root.dataset.mode = mode;
    else delete root.dataset.mode;
    for (const button of document.querySelectorAll('.gesso-modes button')) {
      button.setAttribute('aria-pressed', String(button.value === (root.dataset.mode ?? '')));
    }
    for (const bar of document.querySelectorAll('meta[name=theme-color]')) {
      bar.dataset.content ??= bar.content;
      const other = [...document.querySelectorAll('meta[name=theme-color]')].find((one) => one.media.includes(root.dataset.mode));
      bar.content = (other?.dataset.content ?? other?.content) || bar.dataset.content;
    }
  };
  const stored = () => {
    try {
      return localStorage.getItem(KEY);
    } catch {
      return null;
    }
  };
  show(stored());
  addEventListener('storage', (event) => event.key === KEY && show(event.newValue));
  addEventListener('click', (event) => {
    const button = event.target.closest?.('.gesso-modes button');
    if (!button) return;
    try {
      if (button.value) localStorage.setItem(KEY, button.value);
      else localStorage.removeItem(KEY);
    } catch {
      // The choice holds for this page.
    }
    show(button.value);
  });
  addEventListener('DOMContentLoaded', () => {
    for (const set of document.querySelectorAll('.gesso-modes')) set.hidden = false;
    show(root.dataset.mode);
  });
})();
