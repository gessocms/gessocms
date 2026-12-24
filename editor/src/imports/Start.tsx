import { useEffect, useRef, useState } from 'preact/hooks';
import { sizeOf } from '../media/formats';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { startFeed, type Job } from './api';
import { startFile } from './send';
import { t } from '../words';

const TYPES = '.xml,.wxr,.json,.zip,.csv,.tsv,.md,.markdown,.rss,.atom,.gz';

const GUIDES: [string, string][] = [
  ['WordPress', t('imports.Start.in_your_wordpress_dashboard_open')],
  [t('imports.Start.ghost'), t('imports.Start.open_settings_importexport_and_select')],
  [t('imports.Start.webflow'), t('imports.Start.open_a_collection_in_the')],
  [t('imports.Start.hugo_jekyll_astro_eleventy'), t('imports.Start.pack_the_folder_with_the')],
  [t('imports.Start.a_site_made_of_web'), t('imports.Start.pack_the_folder_with_the_2')],
  [t('imports.Start.a_spreadsheet'), t('imports.Start.save_it_as_csv_the')],
];

/** Choose an export, or name a feed where the server may read other sites. */
export function Start({ siteId, feeds, open }: { siteId: string; feeds: boolean; open: (job: Job) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const [file, choose] = useState<File>();
  const [address, setAddress] = useState('');
  const [feed, setFeed] = useState('');
  const [over, hover] = useState(false);
  const [sent, setSent] = useState<number>();
  const [asking, ask] = useState(false);
  const stop = useRef<AbortController | undefined>(undefined);
  const errors = useFieldErrors({ site_url: 'address' });
  const feedErrors = useFieldErrors();
  const { done } = useUnsaved(sent !== undefined, t('imports.Start.leave_now_the_upload_stops'));
  useEffect(() => () => stop.current?.abort(), []);

  const pick = (list?: FileList | null) => {
    if (!list?.length || sent !== undefined) return;
    errors.clear();
    choose(list[0]);
  };
  async function upload(event: Event) {
    event.preventDefault();
    if (!file) return errors.fail(fieldProblem('file', t('imports.Start.choose_the_file_you_exported')));
    const controller = (stop.current = new AbortController());
    errors.clear();
    setSent(0);
    try {
      const job = await startFile(siteId, file, address, { signal: controller.signal, onProgress: setSent });
      done();
      open(job);
    } catch (cause) {
      setSent(undefined);
      if (!controller.signal.aborted) errors.fail(cause);
    }
  }
  async function read(event: Event) {
    event.preventDefault();
    if (!feed.trim()) return feedErrors.fail(fieldProblem('url', t('imports.Start.enter_the_address_of_the')));
    feedErrors.clear();
    ask(true);
    try {
      open(await startFeed(siteId, feed));
    } catch (cause) {
      feedErrors.fail(cause);
      ask(false);
    }
  }

  return <>
    <form class={'settings-card import-drop' + (over ? ' is-over' : '')} onSubmit={upload} noValidate
      onDragOver={(event) => { event.preventDefault(); hover(true); }}
      onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) hover(false); }}
      onDrop={(event) => { event.preventDefault(); hover(false); pick(event.dataTransfer?.files); }}>
      <h2>{t('imports.Start.from_a_file')}</h2>
      <input ref={input} class="sr-only" type="file" accept={TYPES} tabIndex={-1} aria-hidden="true"
        onChange={(event) => { pick(event.currentTarget.files); event.currentTarget.value = ''; }} />
      <div class="import-file">
        <Button disabled={sent !== undefined} onClick={() => input.current?.click()} {...errors.at('file', 'import-file-name')}>
          {file ? t('imports.Start.choose_another_file') : t('imports.Start.choose_file')}
        </Button>
        <span id="import-file-name">{file ? <><b>{file.name}</b> {sizeOf(file.size)}</> : t('imports.Start.or_drop_it_here_wordpress')}</span>
      </div>
      {errors.note('file')}
      {file && <label>{t('imports.Start.address_of_the_old_site')}
        <Input class="plain" type="text" inputMode="url" autoComplete="url" value={address} disabled={sent !== undefined} placeholder="https://example.com"
          onInput={(event) => setAddress(event.currentTarget.value)} {...errors.at('address', 'import-address-help')} />
        {errors.note('address')}
        <small id="import-address-help">{t('imports.Start.optional_most_exports_name_it')}</small>
      </label>}
      {errors.rest()}
      {sent !== undefined ? <div class="import-sending">
        <progress max={1} value={sent} aria-label={t('imports.Start.upload')} />
        <span role="status">{sent < 1 ? t('imports.Start.sent', { floor: Math.floor(sent * 100) }) : t('imports.Start.saving_the_file')}</span>
        <Button onClick={() => stop.current?.abort()}>{t('imports.Start.stop')}</Button>
      </div> : file && <div class="settings-actions"><Button variant="primary" type="submit">{t('imports.Start.upload_and_look_inside')}</Button></div>}
    </form>
    {feeds && <form class="settings-card" onSubmit={read} noValidate>
      <h2>{t('imports.Start.from_a_feed')}</h2>
      <label>{t('imports.Start.address_of_the_site_or')}
        <Input class="plain" type="text" inputMode="url" value={feed} disabled={asking} placeholder="https://example.com/feed/"
          onInput={(event) => setFeed(event.currentTarget.value)} {...feedErrors.at('url', 'import-feed-help')} />
        {feedErrors.note('url')}
        <small id="import-feed-help">{t('imports.Start.feeds_often_hold_only_the')}</small>
      </label>
      {feedErrors.rest()}
      <div class="settings-actions"><Button type="submit" disabled={asking}>{asking ? t('imports.Start.starting') : t('imports.Start.read_the_feed')}</Button></div>
    </form>}
    <section class="settings-section">
      <h2>{t('imports.Start.how_to_get_the_file')}</h2>
      <div class="import-guides">{GUIDES.map(([name, text]) => <details key={name}><summary>{name}</summary><p>{text}</p></details>)}</div>
    </section>
  </>;
}
