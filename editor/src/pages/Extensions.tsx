import { useEffect, useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { headers } from './api';

type Document = { revision: number; plugins: string[] };
const plugins = [
  ['reading-time', 'Reading time', 'Show estimated reading time above each page using 200 words per minute.'],
  [
    'home-link',
    'Back to home',
    'Add a home link below each inner page. Your site needs a published homepage.',
  ],
];

function Plugins({ base, writer }: { base: string; writer: boolean }) {
  const url = base + '/appearance';
  const [doc, setDoc] = useState<Document>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  useEffect(() => {
    fetch(url)
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then(setDoc)
      .catch(() => fail('Couldn’t load plugins.'));
  }, [url]);
  async function toggle(id: string) {
    if (!doc || busy) return;
    wait(true);
    try {
      const active = doc.plugins;
      const plugins = active.includes(id) ? active.filter((p) => p !== id) : [...active, id];
      const res = await fetch(url, {
        method: 'PUT',
        headers: headers(document.cookie),
        body: JSON.stringify({ ...doc, plugins }),
      });
      if (!res.ok) throw Error();
      setDoc(await res.json());
      fail('');
    } catch {
      fail('Couldn’t save. Reload to check for newer settings.');
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <h2>Export plugins</h2>
      <p>Bundled with Gesso. Changes apply to every page on your next static export.</p>
      {error && <p role="alert">{error}</p>}
      {doc &&
        plugins.map(([id, title, description]) => {
          const active = doc.plugins.includes(id);
          return (
            <article key={id}>
              <h3>{title}</h3>
              <p>{description}</p>
              <Button disabled={!writer || busy} aria-pressed={active} onClick={() => toggle(id)}>
                {active ? 'Disable' : 'Enable'} {title}
              </Button>
            </article>
          );
        })}
    </>
  );
}

function Integrations() {
  const [result, show] = useState('');
  const [busy, wait] = useState(false);
  async function test(path: string) {
    wait(true);
    try {
      const res = await fetch(path, { credentials: 'omit' });
      if (!res.ok) throw Error();
      show(JSON.stringify(await res.json(), null, 2).slice(0, 4000));
    } catch {
      show('Endpoint unavailable. Check the public site configuration.');
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <h1>Content API</h1>
      <p>
        Connect apps to published content on this host. These read-only endpoints work without an editor
        session.
      </p>
      {['/api/v1/pages', '/api/v1/collections', '/graphql'].map((path) => (
        <article key={path}>
          <code>{location.origin + path}</code>
          <Button
            disabled={busy}
            onClick={() => test(path === '/graphql' ? path + '?query=%7B__typename%7D' : path)}
          >
            Test endpoint
          </Button>
        </article>
      ))}
      {result && <pre aria-live="polite">{result}</pre>}
    </>
  );
}

export function Extensions({ tab, siteId, writer }: { tab: string; siteId: string; writer: boolean }) {
  const base = '/api/editor/sites/' + encodeURIComponent(siteId);
  return (
    <section class="extension-view">
      {tab === 'Plugins' ? <Plugins base={base} writer={writer} /> : <Integrations />}
    </section>
  );
}
