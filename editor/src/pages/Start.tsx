/** "Put your site online": one's own facts for the made-up ones of a starter, then the pages that go out together. */
import { useState } from 'preact/hooks';
import { request, RequestError } from '../api/request';
import { can } from '../state/role';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import { factName, home, leftName, placeUrl, stillMadeUp, toFill, type Left, type Sample, type StartPage, type StartState } from './startLogic';
import { Thumbnail } from './Thumbnail';
import './start.css';
import { t } from '../words';

export function Start({ siteId, url, changed }: {
  siteId: string;
  /** Where visitors find the site, once it is online. */
  url: string | null;
  changed: () => void;
}) {
  const base = `/sites/${encodeURIComponent(siteId)}/start`;
  const { value, set, error, reload } = useLoaded((signal) => request<StartState>(base, { signal }), [siteId]);
  if (url) {
    return (
      <section class="start start--done" aria-labelledby="start-done">
        <h2 id="start-done">{t('pages.start.done')}</h2>
        <p>{t('pages.start.done_hint')} <a href={url} target="_blank" rel="noopener noreferrer">{t('pages.frame.view_site')}</a></p>
      </section>
    );
  }
  if (error) return <LoadError retry={reload}>{t('pages.start.failed')}</LoadError>;
  if (!value) return <Skeleton label={t('pages.start.loading')} lines={5} />;
  if (value.online || !value.pages.length) return null;
  return <Steps base={base} start={value} set={set} changed={changed} />;
}

function Steps({ base, start, set, changed }: { base: string; start: StartState; set: (next: StartState) => void; changed: () => void }) {
  const [own, write] = useState<Record<string, string>>({});
  const [picked, pick] = useState<Record<string, boolean>>({});
  const [busy, wait] = useState(false);
  const [blocked, block] = useState<{ id: string; message: string }>();
  const errors = useFieldErrors();
  const typed = toFill(start.facts, own);
  const [map, showMap] = useState(false);
  const { done } = useUnsaved(typed.length > 0);
  /** What stays made up when the facts that are typed now are put in. */
  const left = (rows: Left[]) => rows.filter((row) => !typed.some((fact) => fact.was === row.text && fact.what === row.what));
  const chosen = start.pages.filter((page) => picked[page.id] ?? !left(page.left).length);
  const missing = start.pages.filter((page) => !chosen.includes(page));
  const front = home(start.pages);
  const nameOf = (page: StartPage) => (page === front ? t('pages.start.home') : page.title || page.slug);
  const dead = missing.filter(({ id }) => chosen.some(({ leads }) => leads.includes(id))).map(nameOf);

  async function fill() {
    const next = await request<StartState>(base + '/facts', { method: 'POST', body: { facts: typed.map(({ at: _, ...fact }) => fact), map } });
    write({});
    set(next);
    return next;
  }
  async function run(act: () => Promise<void>) {
    if (busy) return;
    wait(true);
    errors.clear();
    block(undefined);
    try {
      await act();
    } catch (cause) {
      // The one of several pages that cannot go online yet.
      if (cause instanceof RequestError && typeof cause.body.id === 'string') block({ id: cause.body.id, message: cause.message });
      else errors.fail(cause);
    }
    wait(false);
  }
  const undo = () => run(async () => {
    const { kept, ...next } = await request<StartState & { kept: number }>(base + '/undo', { method: 'POST', body: { id: start.filled!.id } });
    set(next);
    announce(kept ? t('pages.start.undone_but', { count: kept }) : t('pages.start.undone'));
  });
  const publish = () => run(async () => {
    const ids = chosen.map((page) => page.id);
    if (typed.length) await fill();
    done();
    const main = front && ids.includes(front.id) ? front.id : ids[0];
    const went = await withApproval('publish', null, (headers) =>
      request(`/pages/${encodeURIComponent(main)}/publish`, { method: 'POST', headers, body: { with: ids.filter((id) => id !== main) } }));
    if (went) changed();
  });

  const several = (fact: Sample) => start.facts.filter(({ what }) => what === fact.what).length > 1;
  /** The server counts the facts that were sent, the form the ones it asks for. */
  const problemAt = (at: number) => `facts.${typed.findIndex((fact) => fact.at === at)}`;
  const steps = start.facts.length > 0 || start.filled !== null;
  return (
    <section class="start" aria-labelledby="start-title">
      <div>
        <h2 id="start-title">{t('pages.start.title')}</h2>
        {steps && (
          <form class="start-step" onSubmit={(e) => { e.preventDefault(); if (typed.length) void run(async () => { await fill(); }); }}>
            <h3><span aria-hidden="true">1</span> {t('pages.start.facts')}</h3>
            {start.facts.length > 0 && <>
              <p>{t('pages.start.facts_hint')}</p>
              <div class="start-facts">
                {start.facts.map((fact, at) => (
                  <label key={fact.what + fact.text}>
                    {several(fact) ? t('pages.start.instead_of', { name: factName(fact.what), text: fact.text }) : factName(fact.what)}
                    <Input value={own[at] ?? ''} maxLength={200} disabled={busy} inputMode={fact.what === 'mail' ? 'email' : fact.what === 'phone' ? 'tel' : 'text'}
                      placeholder={t('pages.start.example', { text: fact.text })}
                      onInput={(e) => write({ ...own, [at]: e.currentTarget.value })} {...errors.at(problemAt(at))} />
                    {typed.some((one) => one.at === at) && errors.note(problemAt(at))}
                  </label>
                ))}
              </div>
              {start.map && typed.some((fact) => fact.what === 'address') && (
                <label class="start-map"><input type="checkbox" checked={map} disabled={busy} onChange={(e) => showMap(e.currentTarget.checked)} /> {t('pages.start.map')}</label>
              )}
              <Button type="submit" disabled={busy || !typed.length}>{t('pages.start.fill')}</Button>
            </>}
            {start.filled && (
              <p class="start-filled" role="status">
                {t('pages.start.filled', { count: start.filled.places })} <Button variant="ghost" disabled={busy} onClick={() => void undo()}>{t('pages.start.undo')}</Button>
              </p>
            )}
          </form>
        )}
        <div class="start-step">
          <h3>{steps && <span aria-hidden="true">2</span>} {t('pages.start.pages')}</h3>
          {start.pages.some((page) => left(page.left).length > 0) && <p>{t('pages.start.pages_hint')}</p>}
          <ul class="start-pages">
            {start.pages.map((page) => {
              const rest = left(page.left);
              return (
                <li key={page.id}>
                  <label>
                    <input type="checkbox" aria-label={nameOf(page)} aria-describedby={`start-${page.id}`} checked={chosen.includes(page)} disabled={busy}
                      onChange={(e) => pick({ ...picked, [page.id]: e.currentTarget.checked })} />
                    <span>
                      <strong>{nameOf(page)}</strong>
                      <small id={`start-${page.id}`}>{rest.length ? t('pages.start.still', { list: stillMadeUp(rest) }) : t('pages.start.ready')}</small>
                    </span>
                  </label>
                  {rest.length > 0 && can('edit') && (
                    <details>
                      <summary aria-label={`${t('pages.start.places')}: ${nameOf(page)}`}>{t('pages.start.places')}</summary>
                      <ul>{rest.map((one) => <li key={`${one.nodeId} ${one.what} ${one.text}`}><a href={placeUrl(one)}>{leftName(one)}</a></li>)}</ul>
                    </details>
                  )}
                </li>
              );
            })}
          </ul>
          {start.more && <p>{t('pages.start.more')}</p>}
          {start.exampleItems > 0 && <p>{t('pages.start.examples', { count: start.exampleItems })}</p>}
          {blocked && <p role="alert" class="field-error">{blocked.message} <a href={`?page=${encodeURIComponent(blocked.id)}`}>{t('pages.start.open_page')}</a></p>}
          {errors.rest()}
          <div class="start-go">
            <Button variant="primary" disabled={busy || !chosen.length} onClick={() => void publish()}>
              {busy ? t('pages.start.busy') : chosen.length ? t('pages.start.publish', { count: chosen.length }) : t('pages.start.choose')}
            </Button>
            <p>
              {!chosen.length ? ''
                : front && missing.includes(front) ? t('pages.start.no_home')
                : dead.length ? t('pages.start.dead', { list: new Intl.ListFormat('en').format(dead) })
                : missing.length === 1 ? t('pages.start.later_one', { title: nameOf(missing[0]) })
                : missing.length ? t('pages.start.later') : ''}
            </p>
          </div>
        </div>
      </div>
      {front && <a class="start-look" href={`?page=${encodeURIComponent(front.id)}`} aria-label={t('pages.start.open_home')}><Thumbnail key={start.filled?.id ?? ''} page={front} /></a>}
    </section>
  );
}
