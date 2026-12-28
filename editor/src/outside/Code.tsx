import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { forgetAddonBlocks } from '../blocks/addons';
import { withApproval } from '../pages/approvals';
import { exportNote } from '../pages/exportNote';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { differs, useUnsaved } from '../ui/unsaved';
import { words } from './words';
import './code.css';

const DOCS = 'https://docs.gessocms.com/build/outside-code/';

interface Embed { id: string; name: string; height: number; address?: string; html?: string; hosts?: string[] }
interface Code { on: boolean; revision: number; hosts: string[]; embeds: Embed[]; besideEditor: boolean; staticExport?: string }

/** As it stands in the form: hosts as lines, and which of the two an embed is. */
interface Row { id: string; name: string; height: string; pasted: boolean; address: string; html: string; hosts: string }
interface Draft { on: boolean; hosts: string; embeds: Row[] }

const lines = (text: string) => text.split(/[\s,]+/).filter(Boolean);

export const draftOf = ({ on, hosts, embeds }: Code): Draft => ({
  on, hosts: hosts.join('\n'),
  embeds: embeds.map(({ id, name, height, address = '', html = '', hosts: own = [] }) => ({ id, name, height: String(height), pasted: !address, address, html, hosts: own.join('\n') })),
});

export const bodyOf = ({ on, hosts, embeds }: Draft, revision: number) => ({
  revision, on, hosts: lines(hosts),
  embeds: embeds.map(({ id, name, height, pasted, address, html, hosts: own }) => ({
    id, name, height: Math.min(65535, Math.max(0, Math.round(Number(height)) || 0)), ...(pasted ? { html, hosts: lines(own) } : { address }),
  })),
});

/** What an owner lets in from other services: frames for editors to place, and hosts for scripts of the pages. */
export function OutsideCode({ siteId }: { siteId: string }) {
  const path = `/sites/${encodeURIComponent(siteId)}/code`;
  const { value: read, error, reload } = useLoaded((signal) => request<Code>(path, { signal }), [path]);
  const [stored, store] = useState<Code>();
  const [draft, setDraft] = useState<Draft>();
  const [busy, wait] = useState(false);
  const [note, tell] = useState('');
  const errors = useFieldErrors();
  const take = (code: Code) => { store(code); setDraft(draftOf(code)); };
  // Everybody else hears only the names, for the blocks of a page.
  const theirs = !!read && read.revision === undefined;
  useEffect(() => { if (read && !theirs) take(read); }, [read]);
  const dirty = !!stored && !!draft && differs(draft, draftOf(stored));
  useUnsaved(dirty);
  const about = <>{words.intro} <a href={DOCS} target="_blank" rel="noopener noreferrer">{words.docs}</a></>;
  if (theirs) return <Screen form class="settings-screen outside" about={about}><p role="note">{words.owners}</p></Screen>;
  if (!stored || !draft) return <Screen form class="settings-screen outside" about={about}>
    {error ? <LoadError retry={reload}>{words.failed}</LoadError> : <Skeleton label={words.loading} lines={4} />}
  </Screen>;

  const change = (next: Partial<Draft>) => { errors.clear(); tell(''); setDraft({ ...draft, ...next }); };
  const edit = (at: number, next: Partial<Row>) => change({ embeds: draft.embeds.map((one, i) => (i === at ? { ...one, ...next } : one)) });
  async function save(event: Event) {
    event.preventDefault();
    if (busy) return;
    wait(true);
    tell('');
    errors.clear();
    try {
      const saved = await withApproval('manageSettings', null, (headers) => request<Code>(path, { method: 'PUT', headers, body: bodyOf(draft!, stored!.revision) }));
      if (saved) {
        take(saved.value);
        forgetAddonBlocks();
        tell(exportNote(saved.value.staticExport));
      }
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  }

  return <Screen form class="settings-screen outside" about={about}>
    <form onSubmit={save}>
      <div class="settings-card">
        <label class="outside-on"><input type="checkbox" checked={draft.on} disabled={busy} aria-describedby="outside-on" onChange={(e) => change({ on: e.currentTarget.checked })} />{words.on}</label>
        <small id="outside-on">{words.onHint}</small>
      </div>
      <section class="settings-section">
        <h2>{words.embeds}</h2>
        <p>{words.embedsText}</p>
        {!draft.embeds.length && <p class="outside-none">{words.none}</p>}
        {draft.embeds.map((one, i) => {
          const at = `embeds.${i}`;
          const kind = (pasted: boolean, label: string, hint: string) => <label>
            <input type="radio" name={at} checked={one.pasted === pasted} onChange={() => edit(i, { pasted })} /><span>{label}<small>{hint}</small></span>
          </label>;
          return <fieldset key={one.id || i} class="settings-card outside-one" disabled={busy}>
            <legend class="sr-only">{one.name || words.fresh}</legend>
            <label>{words.name}
              <Input class="plain" required maxLength={60} value={one.name} onInput={(e) => edit(i, { name: e.currentTarget.value })} {...errors.at(`${at}.name`)} />
              {errors.note(`${at}.name`)}
            </label>
            <div class="outside-kinds" role="radiogroup" aria-label={words.what}>
              <span aria-hidden="true">{words.what}</span>
              {kind(false, words.address, words.addressHint)}
              {kind(true, words.html, words.htmlHint)}
            </div>
            {one.pasted ? <>
              <label>{words.code}
                <textarea class="g-input outside-code" rows={6} spellcheck={false} required maxLength={16384} value={one.html} onInput={(e) => edit(i, { html: e.currentTarget.value })} {...errors.at(`${at}.html`)} />
                {errors.note(`${at}.html`)}
              </label>
              <label>{words.hosts}
                <textarea class="g-input outside-code" rows={3} spellcheck={false} value={one.hosts} onInput={(e) => edit(i, { hosts: e.currentTarget.value })} {...errors.at(`${at}.hosts`, `${at}-hosts`)} />
                {errors.note(`${at}.hosts`)}
                <small id={`${at}-hosts`}>{words.hostsHint}</small>
              </label>
            </> : <label>{words.address}
              <Input class="plain" type="url" inputMode="url" required maxLength={2048} spellcheck={false} placeholder="https://" value={one.address} onInput={(e) => edit(i, { address: e.currentTarget.value })} {...errors.at(`${at}.address`)} />
              {errors.note(`${at}.address`)}
            </label>}
            <label>{words.height}
              <Input class="plain outside-height" type="number" inputMode="numeric" required min={40} max={4000} value={one.height} onInput={(e) => edit(i, { height: e.currentTarget.value })} {...errors.at(`${at}.height`, `${at}-height`)} />
              {errors.note(`${at}.height`)}
              <small id={`${at}-height`}>{words.heightHint}</small>
            </label>
            <div class="settings-actions"><Button variant="danger" aria-label={words.removeOne(one.name || words.fresh)} onClick={() => change({ embeds: draft.embeds.filter((_, j) => j !== i) })}>{words.remove}</Button></div>
          </fieldset>;
        })}
        <div><Button disabled={busy || draft.embeds.length >= 20} onClick={() => change({ on: draft.on || !draft.embeds.length, embeds: [...draft.embeds, { id: '', name: '', height: '400', pasted: false, address: '', html: '', hosts: '' }] })}>{words.add}</Button></div>
      </section>
      <section class="settings-section">
        <h2>{words.pages}</h2>
        <p>{words.pagesText}</p>
        {stored.besideEditor && draft.hosts.trim() && <p class="outside-beside" role="note">{words.beside}</p>}
        <label class="outside-hosts">{words.pagesHosts}
          <textarea class="g-input outside-code" rows={3} spellcheck={false} disabled={busy} value={draft.hosts} onInput={(e) => change({ hosts: e.currentTarget.value })} {...errors.at('hosts', 'outside-hosts')} />
          {errors.note('hosts')}
          <small id="outside-hosts">{words.pagesHint}</small>
        </label>
      </section>
      <div class="settings-actions">
        <Button variant="primary" type="submit" disabled={busy || !dirty}>{busy ? words.saving : words.save}</Button>
        <span role="status">{note || (dirty ? words.unsaved : '')}</span>
        {errors.rest()}
      </div>
    </form>
  </Screen>;
}
