import { useState } from 'preact/hooks';
import type { FunctionComponent } from 'preact';
import { Button } from '../ui/controls';
import { LoadError, startAgain, useScreen } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import type { Job, PageBeside } from './api';
import { count, linkTo } from './logic';
import { t } from '../words';

type View = { Compare: FunctionComponent<{ job: string; pages: PageBeside[]; at: number; go: (at: number) => void; close: () => void }> };

function Beside(props: Parameters<View['Compare']>[0]) {
  const { screen, failed } = useScreen<View>(() => {
    const url = './importCompare.js';
    return import.meta.env.DEV ? import('./Compare') : import(/* @vite-ignore */ url);
  });
  if (failed) return <LoadError retry={startAgain}>{t('imports.Pages.the_comparison_couldnt_be')}</LoadError>;
  return screen ? <screen.Compare {...props} /> : <Skeleton label={t('imports.Pages.loading')} />;
}

const SHOWN = 20;

/** Old and new, page by page: what is missing, and a look at both. Pages with something missing come first. */
export function Pages({ job, pages }: { job: Job; pages: PageBeside[] }) {
  const [shown, show] = useState(SHOWN);
  const [at, open] = useState<number>();
  const open_ = (page: PageBeside) => page.missing.length * 2 + page.broken + page.changed;
  const list = [...pages].sort((a, b) => open_(b) - open_(a));
  const touched = pages.filter(open_).length;
  const minutes = job.next?.minutes;
  return <section class="settings-section">
    <h2>{t('imports.Pages.old_and_new')}</h2>
    <p>{touched ? t('imports.Pages.pages_to_look_at', { pages: count(touched, t('imports.Pages.page_has'), t('imports.Pages.pages_have')) }) : t('imports.Pages.nothing_is_missing')}
      {!!minutes && ' ' + t('imports.Pages.minutes', { minutes: count(minutes, t('imports.Pages.minute'), t('imports.Pages.minutes_2')) })}</p>
    <ul class="import-list import-pages">{list.slice(0, shown).map((page, i) => <li key={page.id}>
      <span><a href={linkTo(page.kind, page.id)}>{page.title || t('imports.parts.untitled')}</a>
        <small>{[
          page.path,
          page.missing.length > 0 && count(page.missing.length, t('imports.Pages.line_is_missing'), t('imports.Pages.lines_are_missing')),
          page.broken > 0 && count(page.broken, t('imports.parts.link_leads_nowhere'), t('imports.parts.links_lead_nowhere')),
          page.changed > 0 && count(page.changed, t('imports.Pages.part_is_different'), t('imports.Pages.parts_are_different')),
        ].filter(Boolean).join(' · ')}</small></span>
      <Button aria-label={t('imports.Pages.compare_page', { title: page.title || t('imports.parts.untitled') })} onClick={() => open(i)}>{t('imports.Pages.compare')}</Button>
    </li>)}</ul>
    {list.length > shown && <div class="settings-actions"><Button onClick={() => show(shown + 100)}>{t('imports.Outcome.show_more')}</Button></div>}
    {at !== undefined && <Beside job={job.id} pages={list} at={at} go={open} close={() => open(undefined)} />}
  </section>;
}
