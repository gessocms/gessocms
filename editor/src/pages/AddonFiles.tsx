import { useRef, useState } from 'preact/hooks';
import { RequestError } from '../api/request';
import { forgetAddonBlocks } from '../blocks/addons';
import { SettingField } from '../blocks/SettingField';
import { can } from '../state/role';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { readable } from '../ui/time';
import { differs, useUnsaved } from '../ui/unsaved';
import * as api from './addonFilesApi';
import type { About, Every, Installed, Looked, Newest, Offer, Use } from './addonFilesApi';
import { withApproval } from './approvals';
import './addon-files.css';
import { t } from '../words';

/** What a program asks for, in the words that somebody decides with. */
const USES: Record<Use, { name: string; about: string }> = {
  'pages.change': { name: t('pages.AddonFiles.use_pages'), about: t('pages.AddonFiles.use_pages_about') },
  'entries.check': { name: t('pages.AddonFiles.use_check'), about: t('pages.AddonFiles.use_check_about') },
  'entries.import': { name: t('pages.AddonFiles.use_import'), about: t('pages.AddonFiles.use_import_about') },
  'entries.export': { name: t('pages.AddonFiles.use_export'), about: t('pages.AddonFiles.use_export_about') },
  schedule: { name: t('pages.AddonFiles.use_schedule'), about: t('pages.AddonFiles.use_schedule_about') },
};
const EVERY: Record<Every, string> = { hour: t('pages.AddonFiles.every_hour'), day: t('pages.AddonFiles.every_day'), week: t('pages.AddonFiles.every_week') };

/** Only the web: an address in somebody else's file could be anything. */
const website = (address?: string | null) => (address && /^https?:\/\//.test(address) ? address : undefined);

function Facts({ of }: { of: About }) {
  const page = website(of.website);
  return (
    <p class="addon-facts">
      <span>{t('pages.AddonFiles.version', { version: of.version })}</span>
      <span>{t('pages.AddonFiles.by', { author: of.author })}</span>
      <span>{t('pages.AddonFiles.license', { license: of.license })}</span>
      {page && <a href={page} target="_blank" rel="noopener noreferrer">{t('pages.AddonFiles.website')}</a>}
    </p>
  );
}

/** A page with one of its blocks, drawn as visitors get it. Nothing runs in it. */
function Examples({ of, url }: { of: About; url: (block: string) => string }) {
  const [at, show] = useState(0);
  const block = of.blocks[at];
  if (!block) return null;
  return (
    <div class="addon-look">
      {of.blocks.length > 1 && (
        <select class="g-select" aria-label={t('pages.AddonFiles.block_to_look_at')} value={at} onChange={(event) => show(Number(event.currentTarget.value))}>
          {of.blocks.map(({ id, name }, i) => <option key={id} value={i}>{name}</option>)}
        </select>
      )}
      <iframe key={block.id} title={t('pages.AddonFiles.example_of', { name: block.name })} src={url(block.id)} sandbox="" />
      {block.about && <p>{block.about}</p>}
    </div>
  );
}

/** Choose a file, look at what is in it, and only then install it. */
function AddFile({ siteId, canLoad, found, close, done }: { siteId: string; canLoad: boolean; found?: Newest; close: () => void; done: (what: Installed, before?: string) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const [file, setFile] = useState<Looked>();
  const [from, setFrom] = useState({ address: found?.address ?? '', sha256: found?.sha256 ?? '' });
  const [source, setSource] = useState<string>();
  const [busy, wait] = useState<'reading' | 'installing'>();
  const errors = useFieldErrors();
  const run = async (what: 'reading' | 'installing', act: () => Promise<void>) => {
    wait(what);
    errors.clear();
    try {
      await act();
    } catch (cause) {
      errors.fail(cause);
    }
    wait(undefined);
  };
  const read = (get: () => Promise<Looked>, address?: string) => run('reading', async () => {
    setFile(undefined);
    setFile(await get());
    setSource(address);
  });
  const install = () => run('installing', async () => {
    const made = await withApproval('manageSettings', null, (headers) => api.install(siteId, file!.file, source, headers));
    if (made) done(made.value, file!.replaces?.version);
  });
  const old = file?.replaces;
  const byAddress = (
    <form onSubmit={(event) => { event.preventDefault(); void read(() => api.load(siteId, from.address, from.sha256), from.address); }}>
      <label class="addon-field">{t('pages.AddonFiles.address')}
        <Input type="url" inputMode="url" required maxLength={2000} placeholder="https://" value={from.address} disabled={!!busy} onInput={(event) => { errors.clear(); setFrom({ ...from, address: event.currentTarget.value }); }} {...errors.at('address')} />
        {errors.note('address')}
      </label>
      <label class="addon-field">{t('pages.AddonFiles.sha')}
        <Input required spellcheck={false} autocomplete="off" maxLength={100} value={from.sha256} disabled={!!busy} onInput={(event) => { errors.clear(); setFrom({ ...from, sha256: event.currentTarget.value }); }} {...errors.at('sha256', 'addon-sha')} />
        {errors.note('sha256')}
        <small id="addon-sha">{t('pages.AddonFiles.sha_help')}</small>
      </label>
      <Button type="submit" variant={found ? 'primary' : 'secondary'} disabled={!!busy}>{busy === 'reading' ? t('pages.AddonFiles.reading') : t('pages.AddonFiles.load_and_check')}</Button>
    </form>
  );
  return (
    <Dialog title={found ? t('pages.AddonFiles.version_there', { version: found.version }) : t('pages.AddonFiles.add_from_a_file')} class="addon-file" onDismiss={() => busy !== 'installing' && close()}>
      <input ref={input} type="file" accept=".json,application/json" hidden aria-label={t('pages.AddonFiles.the_file')}
        onChange={(event) => { const chosen = event.currentTarget.files?.[0]; event.currentTarget.value = ''; if (chosen) void read(() => api.look(siteId, chosen)); }} />
      {!file && <p>{t('pages.AddonFiles.what_adding_does')}</p>}
      {file && <>
        <div>
          <h3>{file.name}</h3>
          <Facts of={file} />
          {file.about && <p>{file.about}</p>}
        </div>
        {old && (old.author !== file.author
          ? <Problem>{t('pages.AddonFiles.other_author', { before: old.author, author: file.author })}</Problem>
          : <p>{old.isNewer ? t('pages.AddonFiles.takes_the_place', { version: old.version }) : t('pages.AddonFiles.not_newer', { version: old.version })}</p>)}
        <Examples key={file.file} of={file} url={(block) => api.waitingUrl(siteId, file.file, block)} />
        {file.program && (
          <div>
            <h3>{t('pages.AddonFiles.asks_for')}</h3>
            <ul>{file.program.uses.map((use) => <li key={use}>{USES[use].name}</li>)}</ul>
            <p>{old ? t('pages.AddonFiles.only_what_you_allowed') : t('pages.AddonFiles.nothing_yet')}</p>
          </div>
        )}
        <details><summary>{t('pages.AddonFiles.sha')}</summary><code>{file.file}</code></details>
      </>}
      {!file && canLoad && (found ? byAddress : <details open={!!from.address}><summary>{t('pages.AddonFiles.from_an_address')}</summary>{byAddress}</details>)}
      {errors.rest()}
      <div class="confirm-actions">
        {!found && <Button variant={file ? 'secondary' : 'primary'} disabled={!!busy} onClick={() => input.current?.click()}>
          {busy === 'reading' ? t('pages.AddonFiles.reading') : file ? t('pages.AddonFiles.choose_another') : t('pages.AddonFiles.choose_a_file')}
        </Button>}
        {file && <Button variant="primary" disabled={!!busy} onClick={() => void install()}>{busy === 'installing' ? t('pages.AddonFiles.installing') : old ? t('pages.AddonFiles.use_this_version') : t('pages.AddonFiles.install')}</Button>}
      </div>
    </Dialog>
  );
}

/** What its program may do. Nothing before somebody with the right to it has said so. */
function Program({ siteId, of, mayChange, canRun, changed }: { siteId: string; of: Installed; mayChange: boolean; canRun: boolean; changed: (now: Installed) => void }) {
  const { uses, settings, every } = of.program!;
  const state = of.state ?? { isOn: false, allowed: [], settings: {} };
  const saved = { allowed: uses.filter((use) => state.isOn && state.allowed.includes(use)), settings: state.settings };
  const [draft, set] = useState(saved);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  useUnsaved(differs(draft, saved));
  const save = async (next: typeof draft) => {
    wait(true);
    errors.clear();
    try {
      const done = await withApproval('manageSettings', null, (headers) => api.decide(siteId, of.id, { isOn: next.allowed.length > 0, ...next }, headers));
      if (done) {
        set(next);
        changed(done.value);
      }
    } catch (cause) {
      errors.fail(cause);
    }
    wait(false);
  };
  return (
    <form class="addon-program" onSubmit={(event) => { event.preventDefault(); void save(draft); }}>
      <h4>{t('pages.AddonFiles.program')}</h4>
      {!canRun && <p>{t('pages.AddonFiles.no_programs_here')}</p>}
      <p>{saved.allowed.length ? t('pages.AddonFiles.does_only_this') : t('pages.AddonFiles.does_nothing')}</p>
      {state.isOn && state.problem && <Problem>{t('pages.AddonFiles.last_problem', { problem: state.problem })}</Problem>}
      <fieldset disabled={!mayChange || !canRun || busy}>
        <legend>{t('pages.AddonFiles.it_may')}</legend>
        {uses.map((use) => (
          <label class="addon-check" key={use}>
            <input type="checkbox" checked={draft.allowed.includes(use)} onChange={(event) => set({ ...draft, allowed: uses.filter((one) => (one === use ? event.currentTarget.checked : draft.allowed.includes(one))) })} />
            <span>{USES[use].name}{use === 'schedule' && every && `, ${EVERY[every]}`}<small>{USES[use].about}</small></span>
          </label>
        ))}
      </fieldset>
      {settings.length > 0 && <fieldset disabled={!mayChange || !canRun || busy}>
        <legend>{t('pages.AddonFiles.its_settings')}</legend>
        {settings.map((one) => <SettingField key={one.id} class="addon-field" setting={one} value={draft.settings[one.id]} onChange={(value) => set({ ...draft, settings: { ...draft.settings, [one.id]: value } })} />)}
      </fieldset>}
      {state.isOn && !!state.lastRun && <p>{t('pages.AddonFiles.last_run', { when: readable(state.lastRun) })}</p>}
      {errors.rest()}
      {mayChange && <div class="addon-actions">
        <Button type="submit" variant="primary" disabled={busy || !canRun || !differs(draft, saved)}>{t('pages.AddonFiles.save')}</Button>
        {saved.allowed.length > 0 && <Button disabled={busy} onClick={() => void save({ ...draft, allowed: [] })}>{t('pages.AddonFiles.stop_it')}</Button>}
      </div>}
    </form>
  );
}

/** Entries in and out of the files that the program of an add-on knows. */
function EntryFiles({ siteId, offers }: { siteId: string; offers: Offer[] }) {
  const all = useLoaded((signal) => api.collections(siteId, signal), [siteId]);
  const input = useRef<HTMLInputElement>(null);
  const [chosen, choose] = useState('');
  const [reading, read] = useState<Offer>();
  const [busy, wait] = useState(false);
  const [made, done] = useState<{ change: string; entries: number }>();
  const [problem, say] = useState('');
  if (all.error) return <LoadError retry={all.reload}>{t('pages.AddonFiles.couldnt_load_types')}</LoadError>;
  if (!all.value?.length) return null;
  const collection = chosen || all.value[0].id;
  return (
    <div class="addon-entries">
      <h4>{t('pages.AddonFiles.entries_and_files')}</h4>
      <label class="addon-field">{t('pages.AddonFiles.content_type')}
        <select class="g-select" value={collection} onChange={(event) => { done(undefined); choose(event.currentTarget.value); }}>{all.value.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}</select>
      </label>
      <input ref={input} type="file" hidden accept={reading && `.${reading.ending}`} aria-label={t('pages.AddonFiles.file_with_entries')} onChange={async (event) => {
        const file = event.currentTarget.files?.[0];
        event.currentTarget.value = '';
        if (!file || !reading) return;
        wait(true);
        say('');
        done(undefined);
        try {
          done(await api.readEntries(collection, reading, file));
        } catch (cause) {
          say(cause instanceof RequestError ? cause.message : t('pages.AddonFiles.couldnt_read'));
        }
        wait(false);
      }} />
      <div class="addon-actions">
        {offers.map((offer) => <>
          {offer.writes && <a class="g-button g-button--secondary" href={api.entriesUrl(collection, offer)} download>{t('pages.AddonFiles.save_as', { name: offer.name })}</a>}
          {offer.reads && <Button disabled={busy} onClick={() => { read(offer); setTimeout(() => input.current?.click()); }}>{t('pages.AddonFiles.read_a', { name: offer.name })}</Button>}
        </>)}
      </div>
      {problem && <Problem>{problem}</Problem>}
      {made && <p role="status">{t('pages.AddonFiles.entries_wait', { count: made.entries })} <a href={`?change=${encodeURIComponent(made.change)}`}>{t('pages.AddonFiles.look_through_them')}</a></p>}
    </div>
  );
}

function One({ siteId, of, mayChange, all, set, update, gone }: {
  siteId: string; of: Installed; mayChange: boolean; all: api.All; set: (now: Installed) => void; update: (found: Newest) => void; gone: () => void;
}) {
  const [open, show] = useState(false);
  const [busy, wait] = useState(false);
  const [said, say] = useState('');
  const errors = useFieldErrors();
  const run = async (act: () => Promise<void>) => {
    wait(true);
    say('');
    errors.clear();
    try {
      await act();
    } catch (cause) {
      errors.fail(cause);
    }
    wait(false);
  };
  const files = of.program && of.state?.isOn && all.canRun && of.state.allowed.some((use) => use === 'entries.import' || use === 'entries.export');
  const offers = useLoaded(async (signal) => (files ? (await api.offers(siteId, signal)).filter(({ addon }) => addon === of.id) : []), [siteId, files, of.sha256, of.state?.allowed.join()]);
  return (
    <article aria-label={of.name}>
      <h3>{of.name}</h3>
      <Facts of={of} />
      {of.about && <p>{of.about}</p>}
      {of.blocks.length > 0 && <p>{t('pages.AddonFiles.brings', { names: of.blocks.map(({ name }) => name).join(', ') })}</p>}
      <div class="addon-actions">
        {of.blocks.length > 0 && <Button aria-expanded={open} onClick={() => show(!open)}>{open ? t('pages.AddonFiles.hide_the_example') : t('pages.AddonFiles.see_an_example')}</Button>}
        {mayChange && of.canUpdate && all.canLoad && <Button disabled={busy} onClick={() => void run(async () => {
          const found = await api.newest(siteId, of.id);
          if (found.isNewer) update(found);
          else say(t('pages.AddonFiles.is_the_newest', { version: of.version }));
        })}>{t('pages.AddonFiles.look_for_an_update')}</Button>}
        {can('manageSettings') && <a class="g-button g-button--secondary" href={api.fileUrl(siteId, of.id)} download>{t('pages.AddonFiles.save_its_file')}</a>}
        {mayChange && <Button disabled={busy} onClick={() => confirm(t('pages.AddonFiles.really_remove', { name: of.name })) && void run(async () => {
          const done = await withApproval('manageSettings', null, (headers) => api.remove(siteId, of.id, headers));
          if (done) gone();
        })}>{t('pages.AddonFiles.remove')}</Button>}
      </div>
      {said && <p role="status">{said}</p>}
      {errors.rest()}
      {open && <Examples of={of} url={(block) => api.previewUrl(siteId, of.id, block)} />}
      {of.program && <Program key={of.sha256} siteId={siteId} of={of} mayChange={mayChange} canRun={all.canRun} changed={set} />}
      {!!offers.value?.length && can('edit') && <EntryFiles siteId={siteId} offers={offers.value} />}
      {(of.earlier.length > 0 || of.source) && (
        <details>
          <summary>{t('pages.AddonFiles.versions_and_source')}</summary>
          {of.source && <p>{t('pages.AddonFiles.came_from')} <code>{of.source}</code></p>}
          <p>{t('pages.AddonFiles.sha')} <code>{of.sha256}</code></p>
          <ul>{of.earlier.map((one) => (
            <li key={one.sha256}>
              {t('pages.AddonFiles.version_of', { version: one.version, when: readable(one.installedAt) })}{' '}
              {mayChange && <button type="button" class="d-link" disabled={busy} onClick={() => void run(async () => {
                const done = await withApproval('manageSettings', null, (headers) => api.goBack(siteId, of.id, one.sha256, headers));
                if (done) set(done.value);
              })}>{t('pages.AddonFiles.use_version', { version: one.version })}</button>}
            </li>
          ))}</ul>
        </details>
      )}
    </article>
  );
}

/** The add-ons that other people made. Loaded on demand as `assets/addonFiles.js`. */
export function AddonFiles({ siteId, writer }: { siteId: string; writer: boolean }) {
  const all = useLoaded((signal) => api.list(siteId, signal), [siteId]);
  const [adding, add] = useState<{ found?: Newest }>();
  const [said, say] = useState('');
  if (all.error) return <LoadError retry={all.reload}>{t('pages.Extensions.couldnt_load_extensions')}</LoadError>;
  if (!all.value) return <Skeleton label={t('pages.Extensions.loading')} />;
  const { value } = all;
  const mayChange = writer && value.canChange;
  const put = (now: Installed) => {
    forgetAddonBlocks();
    const others = value.addons.filter(({ id }) => id !== now.id);
    all.set({ ...value, addons: [...others, now].sort((a, b) => a.name.localeCompare(b.name)) });
  };
  const button = mayChange && <Button variant="primary" onClick={() => add({})}>{t('pages.AddonFiles.add_from_a_file')}</Button>;
  return (
    <div class="addon-files">
      <div class="addon-intro">
        <p>{t('pages.AddonFiles.about')}</p>
        {value.addons.length > 0 && button}
      </div>
      <p role="status">{said}</p>
      {!value.addons.length && <Empty title={t('pages.AddonFiles.none_yet')} action={button || undefined}>{t('pages.AddonFiles.none_yet_about')}</Empty>}
      {value.addons.map((one) => (
        <One key={one.id} siteId={siteId} of={one} mayChange={mayChange} all={value} set={put} update={(found) => add({ found })} gone={() => {
          forgetAddonBlocks();
          say(t('pages.AddonFiles.is_gone', { name: one.name }));
          all.set({ ...value, addons: value.addons.filter(({ id }) => id !== one.id) });
        }} />
      ))}
      {adding && <AddFile siteId={siteId} canLoad={value.canLoad} found={adding.found} close={() => add(undefined)} done={(now, before) => {
        put(now);
        say(before ? t('pages.AddonFiles.now_has', { name: now.name, version: now.version }) : now.blocks.length ? t('pages.AddonFiles.is_there_with_blocks', { name: now.name }) : t('pages.AddonFiles.is_there', { name: now.name }));
        add(undefined);
      }} />}
    </div>
  );
}
