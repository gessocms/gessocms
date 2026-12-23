import { useEffect, useRef, useState } from 'preact/hooks';
import { sizeOf } from '../media/formats';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { startFeed, type Job } from './api';
import { startFile } from './send';

const TYPES = '.xml,.wxr,.json,.zip,.csv,.tsv,.md,.markdown,.rss,.atom,.gz';

const GUIDES: [string, string][] = [
  ['WordPress', 'In your WordPress dashboard, open Tools → Export, choose All content and select Download Export File. You get a file that ends in .xml. Leave the old site online until the import is done: the pictures are fetched from there.'],
  ['Ghost', 'Open Settings → Import/Export and select Export content. You get a .json file. Keep the old site online for the pictures.'],
  ['Webflow', 'Open a collection in the CMS and select Export. You get a .csv file for each collection. To bring the pages, export the code of the site as a .zip.'],
  ['Hugo, Jekyll, Astro, Eleventy', 'Pack the folder with the Markdown files, and the pictures beside them, into one .zip.'],
  ['A site made of web pages', 'Pack the folder with the .html files, styles and pictures into one .zip.'],
  ['A spreadsheet', 'Save it as .csv. The first row names the columns.'],
];

/** Choose an export, or name a feed. */
export function Start({ siteId, open }: { siteId: string; open: (job: Job) => void }) {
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
  const { done } = useUnsaved(sent !== undefined, 'Leave now? The upload stops.');
  useEffect(() => () => stop.current?.abort(), []);

  const pick = (list?: FileList | null) => {
    if (!list?.length || sent !== undefined) return;
    errors.clear();
    choose(list[0]);
  };
  async function upload(event: Event) {
    event.preventDefault();
    if (!file) return errors.fail(fieldProblem('file', 'Choose the file you exported.'));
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
    if (!feed.trim()) return feedErrors.fail(fieldProblem('url', 'Enter the address of the site or its feed.'));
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
      <h2>From a file</h2>
      <input ref={input} class="sr-only" type="file" accept={TYPES} tabIndex={-1} aria-hidden="true"
        onChange={(event) => { pick(event.currentTarget.files); event.currentTarget.value = ''; }} />
      <div class="import-file">
        <Button disabled={sent !== undefined} onClick={() => input.current?.click()} {...errors.at('file', 'import-file-name')}>
          {file ? 'Choose another file' : 'Choose file'}
        </Button>
        <span id="import-file-name">{file ? <><b>{file.name}</b> {sizeOf(file.size)}</> : 'or drop it here. WordPress, Ghost, Webflow, Markdown, CSV, JSON and zips of web pages work.'}</span>
      </div>
      {errors.note('file')}
      {file && <label>Address of the old site
        <Input class="plain" type="text" inputMode="url" autoComplete="url" value={address} disabled={sent !== undefined} placeholder="https://example.com"
          onInput={(event) => setAddress(event.currentTarget.value)} {...errors.at('address', 'import-address-help')} />
        {errors.note('address')}
        <small id="import-address-help">Optional. Most exports name it themselves. With it, links between your pages and old addresses keep working.</small>
      </label>}
      {errors.rest()}
      {sent !== undefined ? <div class="import-sending">
        <progress max={1} value={sent} aria-label="Upload" />
        <span role="status">{sent < 1 ? `${Math.floor(sent * 100)}% sent` : 'Saving the file…'}</span>
        <Button onClick={() => stop.current?.abort()}>Stop</Button>
      </div> : file && <div class="settings-actions"><Button variant="primary" type="submit">Upload and look inside</Button></div>}
    </form>
    <form class="settings-card" onSubmit={read} noValidate>
      <h2>From a feed</h2>
      <label>Address of the site or its RSS feed
        <Input class="plain" type="text" inputMode="url" value={feed} disabled={asking} placeholder="https://example.com/feed/"
          onInput={(event) => setFeed(event.currentTarget.value)} {...feedErrors.at('url', 'import-feed-help')} />
        {feedErrors.note('url')}
        <small id="import-feed-help">Feeds often hold only the newest posts, and some hold only their beginnings. An export has everything.</small>
      </label>
      {feedErrors.rest()}
      <div class="settings-actions"><Button type="submit" disabled={asking}>{asking ? 'Starting…' : 'Read the feed'}</Button></div>
    </form>
    <section class="settings-section">
      <h2>How to get the file</h2>
      <div class="import-guides">{GUIDES.map(([name, text]) => <details key={name}><summary>{name}</summary><p>{text}</p></details>)}</div>
    </section>
  </>;
}
