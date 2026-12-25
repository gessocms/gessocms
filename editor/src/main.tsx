import { render } from 'preact';
import { App } from './App';
import { signed, tellUse } from './api/signed';
import { boot, type Signin } from './boot';
import './state';
import './styles.css';
import { applyTheme } from './ui/theme';
import { t } from './words';
import { answered } from './api/said';

applyTheme();

const root = document.getElementById('app')!;
const app = <App />;

const user = () => globalThis.__gesso?.user;
globalThis.fetch = signed(fetch.bind(globalThis), user);
if (import.meta.env.LANGUAGE !== 'en') globalThis.fetch = answered(globalThis.fetch);
tellUse(window, user);

async function start() {
  // The dev mock has no server, so it skips sign-in; real servers always gate.
  // `import.meta.env.DEV` is a build-time constant, so production drops this path
  // and does not load the API client in the initial bundle.
  if (import.meta.env.DEV) {
    const { useMockApi } = await import('./api/client');
    if (useMockApi()) {
      const host = globalThis.__gesso;
      if (host) host.permissions = ['edit', 'comment', 'publish', 'approve', 'manageSchema', 'manageAppearance', 'delete', 'design'];
      if (host) host.ai = true;
      render(app, root);
      return;
    }
  }
  // Sign-in is a separate entry (assets/signin.js) fetched by URL, and only when
  // nobody is signed in, so it stays out of the main bundle. Vite dev has no such
  // file, so it imports the source. A bare relative specifier in a variable
  // resolves against this module's URL at runtime and Rollup leaves it alone.
  const url = './signin.js';
  const load = (): Promise<Signin> => (import.meta.env.DEV ? import('./auth/AuthGate') : import(/* @vite-ignore */ url));
  await boot(app, (v) => render(v, root), load);
}

void start().catch(() => {
  root.textContent = '';
  document.querySelector('.startup')!.firstChild!.textContent = t('app.main.gesso_failed_to_load');
});
