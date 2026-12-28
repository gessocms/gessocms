import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { can } from '../state/role';
import { Button, Input, Select } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError } from '../ui/loaded';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import { exportNote } from './exportNote';
import { t } from '../words';

export type Tag = { provider: string; id: string };
type Reply = { tags: Tag[]; providers: { id: string; label: string }[]; staticExport?: string };

const MAX_TAGS = 8;
const fields: Record<string, [label: string, example: string]> = {
  plausible: [t('pages.Services.domain_or_pa_code'), 'example.com'],
  fathom: [t('pages.Services.site_id'), 'ABCDEFGH'],
  umami: [t('pages.Services.website_id'), '94db1cb1-74f4-4a40-ad6c-962362670409'],
  goatcounter: [t('pages.Services.code'), 'mysite'],
  simple_analytics: [t('pages.Services.domain_optional'), 'example.com'],
  google: [t('pages.Services.measurement_id'), 'G-XXXXXXXXXX'],
  cloudflare: [t('pages.Services.site_token'), t('pages.Services.32_letters_and_digits')],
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
      <LoadError retry={() => reload((v) => v + 1)}>{t('pages.Services.unable_to_load_analytics_services')}</LoadError>
    );
  if (!data) return <Skeleton label={t('pages.Services.loading_analytics_services')} />;
  return (
    <form class="appearance" onSubmit={save}>
      <p>
        {t('pages.Services.choose_a_service_and_paste')}
      </p>
      {!owner && <p>{t('pages.Services.only_a_site_owner_can')}</p>}
      <fieldset disabled={!owner || busy}>
        {tags.map((tag, i) => {
          const [label, example] = fields[tag.provider] ?? ['ID', ''];
          return (
            <div key={i}>
              <div class="ap-row">
                <Select
                  aria-label={t('pages.Services.service', { value: i + 1 })}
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
                  aria-label={t('pages.Services.service_2', { label, value: i + 1 })}
                  value={tag.id}
                  maxLength={253}
                  placeholder={example}
                  onInput={(e) => edit(tags.map((t, j) => (j === i ? { ...t, id: e.currentTarget.value } : t)))}
                  {...errors.at(`tags.${i}`)}
                />
                <Button
                  variant="danger"
                  aria-label={t('pages.Services.remove_service', { value: i + 1 })}
                  onClick={() => edit(tags.filter((_, j) => j !== i))}
                >
                  {t('pages.Services.remove')}
                </Button>
              </div>
              {errors.note(`tags.${i}`)}
            </div>
          );
        })}
        {!tags.length && <p>{t('pages.Services.no_services_yet_page_views')}</p>}
        <Button
          disabled={tags.length >= MAX_TAGS}
          onClick={() => edit([...tags, { provider: data.providers[0].id, id: '' }])}
        >
          {t('pages.Services.add_service')}
        </Button>
      </fieldset>
      <div class="ap-save" data-still={!dirty && !note || undefined}>
        {errors.rest()}
        <span role="status">{note || (dirty ? t('pages.Services.unsaved_changes') : t('pages.Services.all_changes_saved'))}</span>
        <Button type="submit" variant="primary" disabled={!owner || !dirty || busy}>
          {busy ? t('pages.Services.saving') : t('pages.Services.save_services')}
        </Button>
      </div>
    </form>
  );
}
