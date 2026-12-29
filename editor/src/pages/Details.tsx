/** One's own number, hours, address and mail: one field each, for every place that has them. */
import { useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useLoaded } from '../ui/loaded';
import { follow } from '../ui/route';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import { tabUrl } from './settingsTabs';
import { isOwn, factName, fields, keyOf, type StartState } from './startLogic';
import { t } from '../words';

type Known = Pick<StartState, 'own' | 'facts'>;

export function Details({ siteId }: { siteId: string }) {
  const path = `/sites/${encodeURIComponent(siteId)}/start/facts`;
  const { value, set } = useLoaded((signal) => request<Known>(path, { signal }), [siteId]);
  const [typed, write] = useState<Record<string, string>>({});
  const [busy, wait] = useState(false);
  const [done, finish] = useState(false);
  const errors = useFieldErrors();
  const all = value ? fields(value) : [];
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
      const next = await withApproval('edit', { siteId, kind: 'site.details', change: { facts }, sent: () => write({}) }, (headers) => request<Known>(path, { method: 'POST', headers, body: { facts } }));
      if (next) {
        set(next.value);
        write({});
        finish(true);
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
              onInput={(event) => { finish(false); errors.clear(); write({ ...typed, [keyOf(fact)]: event.currentTarget.value }); }} {...errors.at(at)} />
            {errors.note(at)}
            {!fact.now && <small>{t('pages.start.example', { text: fact.text })}</small>}
          </label>
        );
      })}
      <div class="settings-actions">
        <Button variant="primary" type="submit" disabled={busy || !changed.length}>{busy ? t('pages.Details.changing') : t('pages.Details.change_them_everywhere')}</Button>
        {errors.rest()}
        {done && <span role="status">{t('pages.Details.changed_in_the_drafts_visitors', { a: <a href={tabUrl('Overview')} onClick={follow}>{t('pages.Details.see_your_drafts')}</a> })}</span>}
      </div>
    </form>
  );
}
