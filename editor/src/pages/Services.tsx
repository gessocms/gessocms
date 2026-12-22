import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { can } from '../state/role';
import { Button, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import { exportNote } from './exportNote';

export type Tag = { provider: string; id: string };
type Reply = { tags: Tag[]; providers: { id: string; label: string }[]; staticExport?: string };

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

export function Services({ siteId }: { siteId: string }) {
  const path = `/sites/${encodeURIComponent(siteId)}/analytics/providers`;
  const owner = can('manageSettings');
  const [data, set] = useState<Reply>();
  const [tags, change] = useState<Tag[]>([]);
  const [failed, fail] = useState(false);
  const [version, reload] = useState(0);
  const [busy, wait] = useState(false);
  const [note, tell] = useState('');
  const errors = useFieldErrors();
  const dirty = !!data && differs(tags, data.tags);
  useUnsaved(dirty);
  useEffect(() => {
    const c = new AbortController();
    fail(false);
    request<Reply>(path, { signal: c.signal })
      .then((reply) => {
        if (c.signal.aborted) return;
        set(reply);
        change(reply.tags);
      })
      .catch(() => {
        if (!c.signal.aborted) fail(true);
      });
    return () => c.abort();
  }, [path, version]);

  const edit = (next: Tag[]) => {
    change(next);
    tell('');
    errors.clear();
  };
  async function save(event: Event) {
    event.preventDefault();
    wait(true);
    tell('');
    errors.clear();
    try {
      const saved = await withApproval('manageSettings', null, (extra) =>
        request<Reply>(path, { method: 'PUT', headers: extra, body: { tags } }),
      );
      if (saved) {
        set(saved.value);
        change(saved.value.tags);
        tell(exportNote(saved.value.staticExport));
      }
    } catch (e) {
      errors.fail(e);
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
                  value={tag.id}
                  maxLength={253}
                  placeholder={example}
                  onInput={(e) => edit(tags.map((t, j) => (j === i ? { ...t, id: e.currentTarget.value } : t)))}
                  {...errors.at(`tags.${i}`)}
                />
                <Button
                  variant="danger"
                  aria-label={`Remove service ${i + 1}`}
                  onClick={() => edit(tags.filter((_, j) => j !== i))}
                >
                  Remove
                </Button>
              </div>
              {errors.note(`tags.${i}`)}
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
      <div class="ap-save">
        {errors.rest()}
        <span role="status">{note || (dirty ? 'Unsaved changes' : 'All changes saved')}</span>
        <Button type="submit" variant="primary" disabled={!owner || !dirty || busy}>
          {busy ? 'Saving…' : 'Save services'}
        </Button>
      </div>
    </form>
  );
}
