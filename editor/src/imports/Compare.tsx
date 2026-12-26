import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { formatBytes } from '../ui/bytes';
import { Button, Dialog } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { Problem } from '../ui/loaded';
import { comparePage, type Compared, type PageBeside, type Weight } from './api';
import { count, linkTo } from './logic';
import { t } from '../words';

const Size = ({ of: weight }: { of: Weight }) => <span>
  {t('imports.Compare.weight', { size: formatBytes(weight.bytes), files: count(weight.files, t('imports.logic.file_2'), t('imports.logic.files_2')) })}
  {weight.unknown > 0 && ' ' + t('imports.Compare.at_least', { unknown: count(weight.unknown, t('imports.logic.file_2'), t('imports.logic.files_2')) })}
</span>;

/** One page of the old site, line by line, beside the draft it became. */
export function Compare({ job, pages, at, go, close }: { job: string; pages: PageBeside[]; at: number; go: (at: number) => void; close: () => void }) {
  const page = pages[at]!;
  const [found, setFound] = useState<Compared>();
  const [error, fail] = useState('');
  const [round, again] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    setFound(undefined);
    fail('');
    comparePage(job, page.id, controller.signal).then(setFound, (cause) => { if (!controller.signal.aborted) fail(messageOf(cause)); });
    return () => controller.abort();
  }, [job, page.id, round]);
  const title = page.title || t('imports.parts.untitled');
  const old = found?.old;
  // Without the old page there is what the export said.
  const lines = old && !old.problem ? old.lines : page.missing.map((text) => ({ text, is_missing: true }));
  const missing = old && !old.problem ? old.missing : page.missing.length;
  const base = `/api/editor/${page.kind === 'item' ? 'items' : 'pages'}/${encodeURIComponent(page.id)}`;
  return <Dialog title={title} class="import-compare" onDismiss={close}>
    <div class="import-compare__bar">
      <Button disabled={at === 0} onClick={() => go(at - 1)}>{t('imports.Compare.previous_page')}</Button>
      <Button disabled={at === pages.length - 1} onClick={() => go(at + 1)}>{t('imports.Compare.next_page')}</Button>
      <span>{t('imports.Compare.page_of', { at: at + 1, total: pages.length })}</span>
      <a class="g-button" href={linkTo(page.kind, page.id)}>{t('imports.Compare.open_in_the_editor')}</a>
    </div>
    <div class="import-compare__sides">
      <section aria-labelledby="import-old">
        <header><h3 id="import-old">{t('imports.Compare.old_page')}</h3>
          {old?.weight && <Size of={old.weight} />}
          {page.old && <a href={page.old} target="_blank" rel="noopener noreferrer">{t('imports.Compare.open_the_old_page')}</a>}</header>
        <div class="import-compare__text" tabIndex={0} role="group" aria-label={t('imports.Compare.what_the_old_page_says')}>
          {error ? <Problem retry={() => again((n) => n + 1)}>{error}</Problem>
            : !found ? <Skeleton label={t('imports.Compare.asking_the_old_site')} /> : <>
              {old?.problem && <Problem retry={() => again((n) => n + 1)}>{old.problem}</Problem>}
              {!old && <p>{t('imports.Compare.no_address')}</p>}
              {(missing > 0 || (old && !old.problem)) && <p role="status">{missing ? t('imports.Compare.missing', { lines: count(missing, t('imports.Pages.line_is_missing'), t('imports.Pages.lines_are_missing')) }) : t('imports.Compare.every_line_is_here')}</p>}
              <ul>{lines.map((line, i) => <li key={i}>{line.is_missing ? <mark>{line.text}<span class="sr-only"> ({t('imports.Compare.missing_here')})</span></mark> : line.text}</li>)}</ul>
            </>}
        </div>
      </section>
      <section aria-labelledby="import-new">
        <header><h3 id="import-new">{t('imports.Compare.new_page')}</h3>{found && <Size of={found.weight} />}</header>
        <iframe sandbox="" src={base + '/preview'} title={t('imports.Compare.new_page_title', { title })} />
      </section>
    </div>
  </Dialog>;
}
