import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { RequestError } from '../api/request';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { Badge, Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { t } from '../words';
import type { Brand, Rules, Shared, Sharing } from './api';
import { kindOf, titleOf } from './names';

export interface SharedAnswer { shared: Shared[]; others: { id: string; kind: string; title: string }[] }

/** The parts of the look that can be free, as the server calls them. */
const LOOK: [string[], string][] = [
  [['theme', 'design', 'look', 'webfont_url', 'webfont_family'], t('brand.Shared.colors_and_fonts')], [['favicon'], t('brand.Shared.site_icon')],
  [['links', 'languages'], t('brand.Shared.menu')], [['header', 'footer', 'around'], t('brand.Shared.header_and_footer')],
];
const BLOCKS: [string, string][] = [['text', t('brand.Shared.text')], ['heading', t('brand.Shared.heading')], ['image', t('brand.Shared.picture')], ['button', t('brand.Shared.button')], ['link', t('brand.Shared.link')], ['list', t('brand.Shared.list')], ['quote', t('brand.Shared.quote')], ['form', t('brand.Shared.form')], ['video', t('brand.Shared.video')], ['gallery', t('brand.Shared.gallery')], ['accordion', t('brand.Shared.questions')], ['table', t('brand.Shared.table')], ['collection-list', t('brand.Shared.list_of_entries')]];

/** What locations have from head office, and what of it they may change. */
export function SharedList({ api, send }: { api: Brand; send: () => void }) {
  const { value, error, reload } = useLoaded((signal) => api.get<SharedAnswer>('/shared', signal), [api.base]);
  const [adding, setAdding] = useState(false);
  const [rules, setRules] = useState<Shared>();
  const [ending, setEnding] = useState<Shared>();
  /** Locations wrote something of their own there, and it is asked what becomes of it. */
  const [owned, setOwned] = useState<{ id: string; kind: string; sharing: Sharing | null; rules: Rules; names: string[]; message: string }>();
  const [problem, setProblem] = useState('');
  if (error && !value) return <LoadError retry={reload}>{error}</LoadError>;
  if (!value) return <Skeleton rows label={t('brand.Shared.loading_what_is_shared')} />;
  const save = async (id: string, kind: string, sharing: Sharing | null, more: Rules = {}, own?: 'keep' | 'replace') => {
    setProblem('');
    try {
      await api.put(`/shared/${id}`, { kind, sharing, rules: more, ...(own && { own }) });
      reload();
    } catch (cause) {
      if (cause instanceof RequestError && cause.code === 'own_words') setOwned({ id, kind, sharing, rules: more, names: cause.body.names as string[], message: cause.message });
      else setProblem(messageOf(cause));
    }
  };
  const all = value.shared.filter((one) => one.kind !== 'entry' && !one.original);
  const entries = (of: string) => value.shared.filter((one) => one.kind === 'entry' && one.of === of && !one.original);
  const waits = value.shared.filter((one) => one.state !== 'same').length;
  const add = <Button onClick={() => setAdding(true)}>{t('brand.Shared.share_something')}</Button>;
  return <div class="brand-part">
    {problem && <Problem>{problem}</Problem>}
    {adding && <Choose others={value.others} close={() => setAdding(false)} share={async (chosen) => {
      setAdding(false);
      for (const { id, kind } of chosen) await save(id, kind, 'fixed');
    }} />}
    {rules && <RulesDialog one={rules} close={() => setRules(undefined)} save={(next) => { setRules(undefined); void save(rules.id, rules.kind, rules.sharing, next); }} />}
    {owned && <OwnWords message={owned.message} names={owned.names} close={() => { setOwned(undefined); reload(); }} choose={(own) => { setOwned(undefined); void save(owned.id, owned.kind, owned.sharing, owned.rules, own); }} />}
    {ending && <Dialog title={t('brand.Shared.stop_sharing', { ending: titleOf(ending) })} onDismiss={() => setEnding(undefined)}>
      <p>{t('brand.Shared.it_goes_from_the_websites')}</p>
      {!!ending.own?.length && <p>{t('brand.Shared.theirs_stay', { count: ending.own.length, names: ending.own.slice(0, 10).join(', ') + (ending.own.length > 10 ? ' …' : '') })}</p>}
      <div class="confirm-actions">
        <Button onClick={() => setEnding(undefined)}>{t('brand.Shared.cancel')}</Button>
        <Button variant="danger" onClick={() => { setEnding(undefined); void save(ending.id, ending.kind, null); }}>{t('brand.Shared.stop_sharing_2')}</Button>
      </div>
    </Dialog>}
    {!all.length ? <Empty title={t('brand.Shared.nothing_is_shared_yet')} action={add}>{t('brand.Shared.choose_pages_shared_parts_content')}</Empty> : <>
      <div class="brand-tools">
        {add}
        {!!waits && <p role="status">{t('brand.Shared.waits', { count: waits })} <Button variant="ghost" onClick={send}>{t('brand.Shared.send_a_change')}</Button></p>}
      </div>
      <ul class="settings-list brand-shared">{all.map((one) => {
        const of = one.kind === 'type' ? entries(one.id) : [];
        const group = [one, ...of];
        const news = value.shared.some((it) => it.state !== 'same' && group.some(({ id }) => id === it.id || id === it.original));
        return <li class="settings-card" key={one.id}>
          <div class="settings-row">
            <div>
              <h2>{titleOf(one)}</h2>
              <p>{kindOf(one.kind)}{!!one.own?.length && ' · ' + t('locations.HeadOffice.versions', { count: one.own.length })}{!!of.length && ' · ' + t('brand.Shared.entries', { count: of.length })} {news && <Badge tone="plan">{one.state === 'new' ? t('brand.Shared.not_sent_yet') : t('brand.Shared.changed_since_it_was_sent')}</Badge>}</p>
            </div>
            <div class="settings-actions">
              <Select aria-label={t('brand.Shared.what_locations_may_do_with', { one: titleOf(one) })} value={one.sharing} onChange={(e) => void save(one.id, one.kind, e.currentTarget.value as Sharing, one.rules)}>
                <option value="fixed">{t('brand.Shared.fixed')}</option>
                {one.kind !== 'type' && <option value="free">{t('brand.Shared.free_to_change')}</option>}
                {one.kind === 'part' && <option value="own">{t('brand.Shared.filled_in_by_each_location')}</option>}
              </Select>
              {(one.kind === 'type' || one.kind === 'look' || one.sharing !== 'fixed') && <Button onClick={() => setRules(one)}>{t('brand.Shared.what_is_free')}</Button>}
              <Button onClick={() => setEnding(one)}>{t('brand.Shared.stop_sharing_2')}</Button>
            </div>
          </div>
        </li>;
      })}</ul>
    </>}
  </div>;
}

/** What becomes of what locations wrote, before a rule takes it off their websites. */
function OwnWords({ message, names, close, choose }: { message: string; names: string[]; close: () => void; choose: (own: 'keep' | 'replace') => void }) {
  return <Dialog title={t('brand.Shared.own_words')} onDismiss={close}>
    <p>{message}</p>
    {names.length > 5 && <p>{names.slice(0, 20).join(', ')}{names.length > 20 && ' …'}</p>}
    <div class="confirm-actions">
      <Button onClick={close}>{t('brand.Shared.cancel')}</Button>
      <Button variant="danger" onClick={() => choose('replace')}>{t('brand.Shared.replace_own')}</Button>
      <Button variant="primary" onClick={() => choose('keep')}>{t('brand.Shared.keep_own')}</Button>
    </div>
  </Dialog>;
}

function Choose({ others, close, share }: { others: SharedAnswer['others']; close: () => void; share: (chosen: SharedAnswer['others']) => void }) {
  const [chosen, setChosen] = useState<string[]>([]);
  const [text, setText] = useState('');
  const words = text.trim().toLowerCase();
  const kinds = [...new Set(others.map(({ kind }) => kind))];
  return <Dialog title={t('brand.Shared.share_something')} class="brand-form" onDismiss={close}>
    <Input type="search" aria-label={t('brand.Shared.search')} placeholder={t('brand.Shared.search')} value={text} onInput={(e) => setText(e.currentTarget.value)} />
    <div class="brand-choices">{kinds.map((kind) => {
      const of = others.filter((one) => one.kind === kind && titleOf(one).toLowerCase().includes(words));
      return !!of.length && <fieldset key={kind}><legend class={kind === 'look' ? 'sr-only' : undefined}>{kindOf(kind)}</legend>
        {of.length > 2 && <label class="check"><input type="checkbox" checked={of.every(({ id }) => chosen.includes(id))} onChange={(e) => {
          const rest = chosen.filter((id) => !of.some((one) => one.id === id));
          setChosen(e.currentTarget.checked ? [...rest, ...of.map(({ id }) => id)] : rest);
        }} /> <strong>{t('brand.Shared.all_of', { count: of.length })}</strong></label>}
        {of.map((one) => <label class="check" key={one.id}>
          <input type="checkbox" checked={chosen.includes(one.id)} onChange={(e) => setChosen(e.currentTarget.checked ? [...chosen, one.id] : chosen.filter((id) => id !== one.id))} /> {titleOf(one)}
        </label>)}
      </fieldset>;
    })}</div>
    {!others.length && <p>{t('brand.Shared.everything_here_is_shared_already')}</p>}
    <div class="confirm-actions">
      <Button onClick={close}>{t('brand.Shared.cancel')}</Button>
      <Button variant="primary" disabled={!chosen.length} onClick={() => share(others.filter(({ id }) => chosen.includes(id)))}>{t('brand.Shared.share')}</Button>
    </div>
  </Dialog>;
}

function RulesDialog({ one, close, save }: { one: Shared; close: () => void; save: (rules: Rules) => void }) {
  const [rules, setRules] = useState<Rules>(one.rules);
  const list = (what: 'fields' | 'blocks', all: [string[], string][]) => all.map(([ids, name]) => <label class="check" key={ids[0]}>
    <input type="checkbox" checked={!!rules[what]?.includes(ids[0])} onChange={(e) => {
      const now = (rules[what] ?? []).filter((other) => !ids.includes(other));
      setRules({ ...rules, [what]: e.currentTarget.checked ? [...now, ...ids] : now });
    }} /> {name}
  </label>);
  return <Dialog title={t('brand.Shared.what_is_free_2', { one: titleOf(one) })} class="brand-form" onDismiss={close}>
    {one.kind === 'type' && <>
      <fieldset><legend>{t('brand.Shared.fields_that_each_location_can')}</legend>{list('fields', one.fields.map(({ key, name }) => [[key], name]))}</fieldset>
      <label class="check"><input type="checkbox" checked={!!rules.adds} onChange={(e) => setRules({ ...rules, adds: e.currentTarget.checked })} /> {t('brand.Shared.locations_can_add_entries_of')}</label>
    </>}
    {one.kind === 'look' && <fieldset><legend>{t('brand.Shared.parts_that_each_location_can')}</legend>{list('fields', LOOK)}</fieldset>}
    {one.sharing === 'own' && <>
      <label class="check"><input type="checkbox" checked={!!rules.blocks} onChange={(e) => setRules({ ...rules, blocks: e.currentTarget.checked ? ['text', 'heading', 'image'] : undefined })} /> {t('brand.Shared.only_some_kinds_of_blocks')}</label>
      {rules.blocks && <fieldset><legend>{t('brand.Shared.blocks_that_can_stand_there')}</legend>{list('blocks', [...BLOCKS.map(([id, name]): [string[], string] => [[id], name]), ...rules.blocks.filter((id) => !BLOCKS.some(([known]) => known === id)).map((id): [string[], string] => [[id], id])])}</fieldset>}
    </>}
    {one.kind !== 'type' && one.kind !== 'look' && one.sharing !== 'fixed' && <label class="check">
      <input type="checkbox" checked={!!rules.approve} onChange={(e) => setRules({ ...rules, approve: e.currentTarget.checked })} /> {t('brand.Shared.head_office_reads_it_before')}
    </label>}
    <div class="confirm-actions">
      <Button onClick={close}>{t('brand.Shared.cancel')}</Button>
      <Button variant="primary" onClick={() => save(rules)}>{t('brand.Shared.save')}</Button>
    </div>
  </Dialog>;
}
