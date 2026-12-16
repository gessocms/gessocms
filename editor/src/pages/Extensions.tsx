import { useEffect, useState } from 'preact/hooks';
import { Button, Select, Table } from '../ui/controls';
import { headers } from './api';

type Day = [number, number, number, number];
type Document = { revision: number; plugins: string[] };
const plugins = [
  ['reading-time', 'Reading time', 'Show estimated reading time above each page using 200 words per minute.'],
  ['home-link', 'Back to home', 'Add a home link below each inner page. Your site needs a published homepage.'],
];

function Analytics({ base }: { base: string }) {
  const [days, change] = useState('7');
  const [rows, setRows] = useState<Day[]>();
  const [error, fail] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    setRows(undefined);
    fail(false);
    fetch(base + '/analytics?days=' + days, { signal: c.signal })
      .then(r => { if (!r.ok) throw Error(); return r.json(); })
      .then(body => { if (!c.signal.aborted) setRows(body.rows); })
      .catch(() => { if (!c.signal.aborted) fail(true); });
    return () => c.abort();
  }, [base, days]);
  return <>
    <h1>Publishing analytics</h1>
    <p>Activity on existing pages, grouped by day in UTC. Only days with activity are shown.</p>
    <Select aria-label="Reporting period" value={days} onChange={e => change(e.currentTarget.value)}>
      {['7','30','90'].map(n => <option value={n}>Last {n} days</option>)}
    </Select>
    {error ? <p role="alert">Couldn’t load activity.</p> : !rows ? <p>Loading…</p> : <>
      <div class="report-stats">
        {['Pages created','Edits','Publishes'].map((label,i) =>
          <div key={label}>{label}<strong>{rows.reduce((sum,row) => sum + row[i+1],0)}</strong></div>)}
      </div>
      {rows.length ? <Table caption="Daily publishing activity">
        <thead><tr>{['Day','Created','Edits','Publishes'].map(label => <th scope="col">{label}</th>)}</tr></thead>
        <tbody>{rows.map(([day,creates,edits,publishes]) => <tr key={day}>
          <td>{new Date(day * 86400000).toISOString().slice(0,10)}</td><td>{creates}</td><td>{edits}</td><td>{publishes}</td>
        </tr>)}</tbody>
      </Table> : <p>No publishing activity in this period.</p>}
    </>}
  </>;
}

function Plugins({ base, writer }: { base: string; writer: boolean }) {
  const url = base + '/appearance';
  const [doc, setDoc] = useState<Document>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  useEffect(() => {
    fetch(url).then(r => { if (!r.ok) throw Error(); return r.json(); })
      .then(setDoc).catch(() => fail('Couldn’t load plugins.'));
  }, [url]);
  async function toggle(id: string) {
    if (!doc || busy) return;
    wait(true);
    try {
      const active = doc.plugins;
      const plugins = active.includes(id) ? active.filter(p => p !== id) : [...active,id];
      const res = await fetch(url, {method:'PUT',headers:headers(document.cookie),body:JSON.stringify({...doc,plugins})});
      if (!res.ok) throw Error();
      setDoc(await res.json());
      fail('');
    } catch { fail('Couldn’t save. Reload to check for newer settings.'); }
    finally { wait(false); }
  }
  return <>
    <h2>Export plugins</h2>
    <p>Bundled with Gesso. Changes apply to every page on your next static export.</p>
    {error && <p role="alert">{error}</p>}
    {doc && plugins.map(([id,title,description]) => {
      const active = doc.plugins.includes(id);
      return <article key={id}><h3>{title}</h3><p>{description}</p>
        <Button disabled={!writer || busy} aria-pressed={active} onClick={() => toggle(id)}>
          {active ? 'Disable' : 'Enable'} {title}
        </Button>
      </article>;
    })}
  </>;
}

function Integrations() {
  const [result, show] = useState('');
  const [busy, wait] = useState(false);
  async function test(path:string) {
    wait(true);
    try {
      const res = await fetch(path, {credentials:'omit'});
      if (!res.ok) throw Error();
      show(JSON.stringify(await res.json(), null, 2).slice(0,4000));
    } catch { show('Endpoint unavailable. Check the public site configuration.'); }
    finally { wait(false); }
  }
  return <>
    <h1>Content API</h1>
    <p>Connect apps to published content on this host. These read-only endpoints work without an editor session.</p>
    {['/api/v1/pages','/api/v1/collections','/graphql'].map(path => <article key={path}>
      <code>{location.origin + path}</code>
      <Button disabled={busy} onClick={() => test(path === '/graphql' ? path+'?query=%7B__typename%7D' : path)}>Test endpoint</Button>
    </article>)}
    {result && <pre aria-live="polite">{result}</pre>}
  </>;
}

export function Extensions({ tab, siteId, writer }: { tab:string;siteId:string;writer:boolean }) {
  const base = '/api/editor/sites/' + encodeURIComponent(siteId);
  return <section class="extension-view">
    {tab === 'Analytics' ? <Analytics base={base} /> : tab === 'Plugins' ?
      <Plugins base={base} writer={writer} /> : <Integrations />}
  </section>;
}
