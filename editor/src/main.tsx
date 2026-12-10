import { render } from 'preact';
import { App } from './App';
import { useMockApi } from './api/client';
import './styles.css';

const root = document.getElementById('app')!;
const app = <App />;

// The dev mock has no server, so it skips sign-in; real servers always gate.
// `import.meta.env.DEV` is a build-time constant, so production drops the mock path.
if (import.meta.env.DEV && useMockApi()) {
  render(app, root);
} else {
  // Sign-in is a separate entry (assets/signin.js) fetched by URL so it stays
  // out of the main bundle. Vite dev has no such file, so it imports the source.
  // A bare relative specifier in a variable resolves against this module's URL
  // at runtime (same as new URL(.., import.meta.url)) and Rollup leaves it alone.
  const signin = './signin.js';
  (import.meta.env.DEV ? import('./auth/AuthGate') : import(/* @vite-ignore */ signin)).then(({ AuthGate }) => render(<AuthGate>{app}</AuthGate>, root));
}
