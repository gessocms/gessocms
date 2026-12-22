import { useEffect, useState } from 'preact/hooks';
import { Button, Input, Select } from '../ui/controls';
import { headers } from './api';
import { exportNote } from './exportNote';

export type Tag = { provider: string; id: string };
type Reply = { tags: Tag[]; providers: { id: string; label: string }[]; staticExport?: string };
type Problem = { row: number; message: string };

const MAX_TAGS = 8;
const fields: Record<string, [label: string, example: string]> = {
  plausible: ['Domain or pa-… code', 'example.com'],
  fathom: ['Site ID', 'ABCDEFGH'],
  umami: ['Website ID', '94db1cb1-74f4-4a40-ad6c-962362670409'],
  goatcounter: ['Code', 'mysite'],
  simple_analytics: ['Domain (optional)', 'example.com'],
  google: ['Measurement ID', 'G-XXXXXXXXXX'],
  cloudflare: ['Site token', '32 letters and digits'],
};

/** The server names the row it refused as `tags.N`. `-1` means none of them. */
export function problemOf(body: unknown): Problem {
  const { field, message } = (body ?? {}) as { field?: unknown; message?: unknown };
  const row = typeof field === 'string' ? Number(/^tags\.(\d+)$/.exec(field)?.[1] ?? -1) : -1;
  return { row, message: typeof message === 'string' && message ? message : 'Unable to save. Try again.' };
}

export function Services({ siteId }: { siteId: string }) {
  const url = `/api/editor/sites/${encodeURIComponent(siteId)}/analytics/providers`;
  const owner = globalThis.__gesso?.role === 'owner';
  const [data, set] = useState<Reply>();
  const [tags, change] = useState<Tag[]>([]);
  const [failed, fail] = useState(false);
  const [version, reload] = useState(0);
  const [busy, wait] = useState(false);
  const [note, tell] = useState('');
  const [problem, refuse] = useState<Problem>();
  useEffect(() => {
    const c = new AbortController();
    fail(false);
    fetch(url, { signal: c.signal })
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then((reply: Reply) => {
        if (c.signal.aborted) return;
        set(reply);
        change(reply.tags);
      })
      .catch(() => {
        if (!c.signal.aborted) fail(true);
      });
    return () => c.abort();
  }, [url, version]);

  const edit = (next: Tag[]) => {
    change(next);
    tell('');
    refuse(undefined);
  };
  async function save(event: Event) {
    event.preventDefault();
    wait(true);
    tell('');
    refuse(undefined);
    try {
      const r = await fetch(url, {
        method: 'PUT',
        headers: headers(document.cookie),
        body: JSON.stringify({ tags }),
      });
      const reply = await r.json().catch(() => null);
      if (r.ok) {
        set(reply);
        change(reply.tags);
        tell(exportNote(reply.staticExport));
      } else refuse(problemOf(reply));
    } catch {
      refuse(problemOf(null));
    } finally {
      wait(false);
    }
  }
  if (failed)
    return (
      <p role="alert">
        Unable to load analytics services. <Button onClick={() => reload((v) => v + 1)}>Retry</Button>
      </p>
    );
  if (!data) return <p>Loading analytics services…</p>;
  const dirty = JSON.stringify(tags) !== JSON.stringify(data.tags);
  return (
    <form class="appearance" onSubmit={save}>
      <h1>Analytics services</h1>
      <p>
        Choose a service and paste its ID. Gesso adds the tag to every page and allows that service, and nothing
        else, in the site’s security policy.
      </p>
      {!owner && <p>Only a site owner can change these.</p>}
      <fieldset disabled={!owner || busy}>
        {tags.map((tag, i) => {
          const [label, example] = fields[tag.provider] ?? ['ID', ''];
          const wrong = problem?.row === i;
          return (
            <div key={i}>
              <div class="ap-row">
                <Select
                  aria-label={`Service ${i + 1}`}
                  value={tag.provider}
                  onChange={(e) =>
                    edit(tags.map((t, j) => (j === i ? { provider: e.currentTarget.value, id: '' } : t)))
                  }
                >
                  {data.providers.map((p) => (
                    <option value={p.id}>{p.label}</option>
                  ))}
                </Select>
                <Input
                  aria-label={`${label}, service ${i + 1}`}
                  aria-invalid={wrong}
                  aria-describedby={wrong ? `service-problem-${i}` : undefined}
                  value={tag.id}
                  maxLength={253}
                  placeholder={example}
                  onInput={(e) => edit(tags.map((t, j) => (j === i ? { ...t, id: e.currentTarget.value } : t)))}
                />
                <Button
                  variant="danger"
                  aria-label={`Remove service ${i + 1}`}
                  onClick={() => edit(tags.filter((_, j) => j !== i))}
                >
                  Remove
                </Button>
              </div>
              {wrong && (
                <p role="alert" id={`service-problem-${i}`}>
                  {problem.message}
                </p>
              )}
            </div>
          );
        })}
        {!tags.length && <p>No services yet. Page views and Core Web Vitals are in Traffic &amp; vitals.</p>}
        <Button
          disabled={tags.length >= MAX_TAGS}
          onClick={() => edit([...tags, { provider: data.providers[0].id, id: '' }])}
        >
          Add service
        </Button>
      </fieldset>
      {problem?.row === -1 && <p role="alert">{problem.message}</p>}
      <div class="ap-save">
        <span role="status">{note || (dirty ? 'Unsaved changes' : 'All changes saved')}</span>
        <Button type="submit" variant="primary" disabled={!owner || !dirty || busy}>
          {busy ? 'Saving…' : 'Save services'}
        </Button>
      </div>
    </form>
  );
}
