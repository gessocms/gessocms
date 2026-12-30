/** One's own number, hours, address and mail: one field each, for every place that has them. */
import { useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Input } from '../ui/controls';
import { can } from '../state/role';
import { useFieldErrors } from '../ui/fieldErrors';
import { useLoaded } from '../ui/loaded';
import { follow } from '../ui/route';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import { tabUrl } from './settingsTabs';
import { isOwn, factName, fields, keyOf, type Sample, type StartState } from './startLogic';
import { t } from '../words';

type Known = Pick<StartState, 'own' | 'facts' | 'asks'>;

/** Online pages with a newer draft, as long as they are few enough to look through at once. */
async function changedPages(): Promise<string[] | undefined> {
  const { pages, more } = await request<{ pages: { id: string }[]; more: boolean }>('/dashboard/pages?status=changed');
  return more ? undefined : pages.map(({ id }) => id);
}

async function publishAll(siteId: string, ids: string[], done: () => void): Promise<void> {
  const url = './manyPages.js';
  const { openMany }: typeof import('./ManyPages') = await (import.meta.env.DEV ? import('./ManyPages') : import(/* @vite-ignore */ url));
  openMany({ siteId, action: 'publish', ids, done });
}

export function Details({ siteId }: { siteId: string }) {
  const path = `/sites/${encodeURIComponent(siteId)}/start/facts`;
  const { value, set } = useLoaded((signal) => request<Known>(path, { signal }), [siteId]);
  const [typed, write] = useState<Record<string, string>>({});
  const [busy, wait] = useState(false);
  const [done, finish] = useState<'drafts' | 'kept'>();
  /** Pages that wait for nothing but these details. */
  const [ready, offer] = useState<string[]>([]);
  const errors = useFieldErrors();
  const asks = value?.asks ?? [];
  const isAsked = (fact: Sample) => asks.some((one) => keyOf(one) === keyOf(fact));
  const all = value ? fields({ own: value.own, facts: [...value.facts, ...asks] }) : [];
  const textOf = (fact: (typeof all)[number]) => typed[keyOf(fact)] ?? fact.now;
  // An empty field changes nothing: the example must not come back to a page that visitors read.
  const changed = all.filter((fact) => textOf(fact).trim() !== fact.now && isOwn(fact, textOf(fact).trim()));
  useUnsaved(changed.length > 0);
  if (!all.length) return null;
  async function save() {
    if (busy || !changed.length) return;
    wait(true);
    errors.clear();
    try {
      const facts = changed.map((fact) => ({ what: fact.what, was: fact.text, now: textOf(fact).trim() }));
      const before = await changedPages().catch(() => undefined);
      const next = await withApproval('edit', { siteId, kind: 'site.details', change: { facts }, sent: () => write({}) }, (headers) => request<Known>(path, { method: 'POST', headers, body: { facts } }));
      if (next) {
        set(next.value);
        write({});
        const after = before && await changedPages().catch(() => undefined);
        offer((after ?? []).filter((id) => ready.includes(id) || !before!.includes(id)));
        finish(changed.every(isAsked) ? 'kept' : 'drafts');
      }
    } catch (cause) {
      errors.fail(cause);
    }
    wait(false);
  }
  return (
    <form class="settings-card" onSubmit={(event) => { event.preventDefault(); void save(); }}>
      <h2>{t('pages.start.facts')}</h2>
      <p>{t('pages.Details.they_stand_in_several_places')}</p>
      {all.map((fact) => {
        const at = `facts.${changed.indexOf(fact)}`;
        const twice = all.filter(({ what }) => what === fact.what).length > 1;
        return (
          <label key={keyOf(fact)}>{twice ? t('pages.start.instead_of', { name: factName(fact.what), text: fact.text }) : factName(fact.what)}
            <Input value={textOf(fact)} maxLength={200} disabled={busy} inputMode={fact.what === 'mail' ? 'email' : fact.what === 'phone' ? 'tel' : 'text'}
              onInput={(event) => { finish(undefined); errors.clear(); write({ ...typed, [keyOf(fact)]: event.currentTarget.value }); }} {...errors.at(at)} />
            {errors.note(at)}
            {!fact.now && <small>{isAsked(fact) ? t('pages.Details.asked', { text: fact.text }) : t('pages.start.example', { text: fact.text })}</small>}
          </label>
        );
      })}
      <div class="settings-actions">
        <Button variant="primary" type="submit" disabled={busy || !changed.length}>{busy ? t('pages.Details.changing') : t('pages.Details.change_them_everywhere')}</Button>
        {errors.rest()}
        {done && <span role="status">{done === 'kept' ? t('pages.Details.kept') : <>{t('pages.Details.changed_in_the_drafts_visitors', { a: <a href={tabUrl('Overview')} onClick={follow}>{t('pages.Details.see_your_drafts')}</a> })}</>}</span>}
        {done && ready.length > 0 && can('publish') && <Button onClick={() => void publishAll(siteId, ready, () => { offer([]); finish(undefined); }).catch((cause) => errors.fail(cause))}>{t('pages.Details.publish_them', { count: ready.length })}</Button>}
      </div>
    </form>
  );
}
