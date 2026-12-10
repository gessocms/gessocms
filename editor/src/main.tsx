import { render } from 'preact';
import { App } from './App';
import { useMockApi } from './api/client';
import { boot, type Signin } from './boot';
import './state';
import './styles.css';

const root = document.getElementById('app')!;
const app = <App />;

// The dev mock has no server, so it skips sign-in; real servers always gate.
// `import.meta.env.DEV` is a build-time constant, so production drops the mock path.
if (import.meta.env.DEV && useMockApi()) {
  const host = globalThis.__gesso;
  if (host) host.role = 'editor';
  render(app, root);
} else {
  // Sign-in is a separate entry (assets/signin.js) fetched by URL, and only when
  // nobody is signed in, so it stays out of the main bundle. Vite dev has no such
  // file, so it imports the source. A bare relative specifier in a variable
  // resolves against this module's URL at runtime and Rollup leaves it alone.
  const url = './signin.js';
  const load = (): Promise<Signin> => (import.meta.env.DEV ? import('./auth/AuthGate') : import(/* @vite-ignore */ url));
  void boot(app, (v) => render(v, root), load);
}
