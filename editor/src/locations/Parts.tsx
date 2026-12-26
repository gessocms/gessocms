import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { RequestError } from '../api/request';
import { isAddressHeld } from './slug';
import { TextArea } from '../collections/FieldControl';
import { newItemId } from '../collections/ids';
import { itemUrl, type Value } from '../collections/model';
import { DOWN, Icon, UP } from '../collections/Icon';
import { Button, Dialog, Input } from '../ui/controls';
import { Badge, Field, Skeleton } from '../ui/kit';
import { Problem, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { follow, go } from '../ui/route';
import { plainDay } from '../ui/time';
import { t } from '../words';
import { live, read, send, today, type Free, type One, type Parts as Own, type Section } from './model';
import { KINDS, Picture, SectionForm } from './SectionForm';
import './locations.css';

/**
 * What one location writes itself and offers, inside its entry. Texts, sections and pages belong to
 * the draft; what it offers and its news are saved on their own.
 */
export function Parts({ siteId, item, value, onChange, disabled }: {
  siteId: string;
  item: string;
  value: Value | undefined;
  onChange: (value: Value | undefined) => void;
  disabled: boolean;
}) {
  const one = useLoaded((signal) => read<One>(siteId, '/one/' + encodeURIComponent(item), signal).catch((cause) => {
    // Nobody has saved it yet.
    if (cause instanceof RequestError && cause.status === 404) return null;
    throw cause;
  }), [siteId, item]);
  const isNew = one.value === null;
  useEffect(() => {
    if (!isNew) return;
    const again = setInterval(() => document.hidden || one.reload(), 3000);
    return () => clearInterval(again);
  }, [isNew]);
  const parts: Own = value && typeof value === 'object' && !Array.isArray(value) ? (value as unknown as Own) : {};
  const put = (next: Own) => {
    const own = Object.fromEntries(Object.entries(next.own ?? {}).filter(([, says]) => Object.keys(says).length));
    const kept: Own = {
      ...(Object.keys(own).length && { own }),
      ...(next.added?.length && { added: next.added }),
      ...(next.pages?.length && { pages: next.pages }),
    };
    onChange(Object.keys(kept).length ? (kept as unknown as Value) : undefined);
  };
  if (isNew) return <small class="loc-help">{t('locations.Parts.first')}</small>;
  if (!one.value) {
    return one.error ? <Problem retry={one.reload}>{one.error}</Problem> : <Skeleton label={t('locations.Parts.loading')} lines={4} />;
  }
  const { free, places, rules } = one.value;
  const changes = one.value.changes.filter(({ counts }) => counts);
  // What stood in a place that is gone stays here, so that nobody loses it.
  const known = new Set(places.map(({ id }) => id));
  const lost = (parts.added ?? []).filter(({ at }) => !known.has(at ?? ''));
  return (
    <div class="loc-parts">
      {changes.length > 0 && (
        <p class="loc-note">{t('locations.Parts.changes', { count: changes.length, titles: changes.slice(0, 3).map(({ title }) => title).join(', ') })}</p>
      )}
      {free.length > 0 && (
        <section>
          <h3>{t('locations.Parts.free')}</h3>
          <p class="loc-help">{t('locations.Parts.free_help')}</p>
          {free.map((part) => <Text key={part.id} part={part} says={parts.own?.[part.id]} disabled={disabled}
            change={(says) => put({ ...parts, own: { ...parts.own, [part.id]: says } })} />)}
        </section>
      )}
      {places.map((place) => (
        <Sections key={place.id} title={place.name || t('locations.Parts.place')} disabled={disabled}
          sections={(parts.added ?? []).filter(({ at }) => at === place.id)}
          change={(next) => put({
            ...parts, added: [...(parts.added ?? []).filter(({ at }) => at !== place.id), ...next.map((section) => ({ ...section, at: place.id }))],
          })} />
      ))}
      {lost.length > 0 && (
        <section>
          <h3>{t('locations.Parts.lost')}</h3>
          <p class="loc-help">{t('locations.Parts.lost_help')}</p>
          <ul class="loc-list">
            {lost.map((section) => (
              <li key={section.id}>
                <span>{nameOf(section)}</span>
                {places[0] && <Button disabled={disabled} onClick={() => put({
                  ...parts, added: parts.added!.map((other) => (other === section ? { ...other, at: places[0].id } : other)),
                })}>{t('locations.Parts.put_in', { place: places[0].name || t('locations.Parts.place') })}</Button>}
                <Button variant="ghost" disabled={disabled} onClick={() => put({ ...parts, added: parts.added!.filter((other) => other !== section) })}>{t('locations.Parts.remove')}</Button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <Offered siteId={siteId} one={one.value} reload={one.reload} />
      <News siteId={siteId} one={one.value} />
      {rules.own_pages && <Pages parts={parts} put={put} disabled={disabled} />}
    </div>
  );
}

const nameOf = (section: Section) => section.title || section.label || section.text?.slice(0, 60) || KINDS[section.kind];

/** One part of the shared page that is free: what everybody has, until somebody writes something else. */
function Text({ part, says, disabled, change }: { part: Free; says?: Record<string, string>; disabled: boolean; change: (says: Record<string, string>) => void }) {
  const own = says && Object.keys(says).length > 0;
  const now = { ...part.says, ...says };
  const label = part.kind === 'image' ? t('locations.Parts.picture') : part.kind === 'heading' ? t('locations.Parts.heading') : 'label' in part.says ? t('locations.Parts.button') : part.under || t('locations.Parts.text');
  const key = 'label' in part.says ? 'label' : 'text';
  return (
    <div class="loc-free">
      {part.kind === 'image'
        ? <><span class="loc-label">{label}</span><Picture src={now.src} alt={now.alt} disabled={disabled} change={({ src, alt }) => change(src ? { src, alt } : {})} /></>
        : <Field label={label}>
            {({ id }) => <TextArea id={id} rows={1} disabled={disabled} value={now[key] ?? ''} change={(text) => {
              const { [key]: _, ...rest } = says ?? {};
              change(typeof text === 'string' && text !== part.says[key] ? { ...rest, [key]: text } : rest);
            }} />}
          </Field>}
      {own && (
        <p class="loc-row">
          <Badge>{t('locations.Parts.own')}</Badge>
          <Button variant="ghost" disabled={disabled} onClick={() => change({})}>{t('locations.Parts.shared')}</Button>
        </p>
      )}
    </div>
  );
}

function Sections({ title, sections, change, disabled }: { title: string; sections: Section[]; change: (next: Section[]) => void; disabled: boolean }) {
  const [open, setOpen] = useState('');
  const move = (at: number, by: number) => {
    const next = [...sections];
    next.splice(at + by, 0, ...next.splice(at, 1));
    change(next);
  };
  return (
    <section>
      <h3>{title}</h3>
      <ul class="loc-list">
        {sections.map((section, at) => (
          <li key={section.id} class={open === section.id ? 'is-open' : ''}>
            <button type="button" class="loc-name" aria-expanded={open === section.id} onClick={() => setOpen(open === section.id ? '' : section.id)}>
              {nameOf(section)} {nameOf(section) !== KINDS[section.kind] && <small>{KINDS[section.kind]}</small>}
            </button>
            {open === section.id && (
              <>
                <SectionForm section={section} disabled={disabled} change={(next) => change(sections.map((other) => (other === section ? next : other)))} />
                <div class="loc-row">
                  <Button aria-label={t('locations.Parts.up')} disabled={disabled || at === 0} onClick={() => move(at, -1)}><Icon path={UP} /></Button>
                  <Button aria-label={t('locations.Parts.down')} disabled={disabled || at === sections.length - 1} onClick={() => move(at, 1)}><Icon path={DOWN} /></Button>
                  <Button variant="ghost" disabled={disabled} onClick={() => change(sections.filter((other) => other !== section))}>{t('locations.Parts.remove')}</Button>
                </div>
              </>
            )}
          </li>
        ))}
      </ul>
      {!disabled && <Button onClick={() => {
        const section: Section = { id: newItemId(), kind: 'text' };
        change([...sections, section]);
        setOpen(section.id);
      }}>{t('locations.Parts.add_section')}</Button>}
    </section>
  );
}

function Pages({ parts, put, disabled }: { parts: Own; put: (next: Own) => void; disabled: boolean }) {
  const pages = parts.pages ?? [];
  const set = (at: number, next: Partial<(typeof pages)[number]>) => put({ ...parts, pages: pages.map((page, n) => (n === at ? { ...page, ...next } : page)) });
  return (
    <section>
      <h3>{t('locations.Parts.pages')}</h3>
      <p class="loc-help">{t('locations.Parts.pages_help')}</p>
      {pages.map((page, at) => (
        <details class="loc-page" key={at} open={!page.sections.length}>
          <summary>{page.title || t('locations.Parts.new_page')}</summary>
          <Field label={t('locations.Parts.page_title')}>
            {(props) => <Input {...props} maxLength={300} disabled={disabled} value={page.title} onInput={(event) => set(at, { title: event.currentTarget.value })} />}
          </Field>
          <Field label={t('locations.Parts.page_address')} help={t('locations.Parts.page_address_help')} error={isAddressHeld(pages, at) ? t('locations.Parts.page_address_taken') : undefined}>
            {(props) => <Input {...props} maxLength={64} pattern="[a-z0-9]+(-[a-z0-9]+)*" disabled={disabled} value={page.slug} onChange={(event) => set(at, { slug: event.currentTarget.value.trim().toLowerCase() })} />}
          </Field>
          <Sections title={t('locations.Parts.page_sections')} sections={page.sections} disabled={disabled} change={(sections) => set(at, { sections })} />
          <Button variant="ghost" disabled={disabled} onClick={() => put({ ...parts, pages: pages.filter((_, n) => n !== at) })}>{t('locations.Parts.remove_page')}</Button>
        </details>
      ))}
      {!disabled && pages.length < 20 && <Button onClick={() => {
        let n = pages.length + 1;
        while (pages.some(({ slug }) => slug === `page-${n}`)) n++;
        put({ ...parts, pages: [...pages, { slug: `page-${n}`, title: t('locations.Parts.new_page'), sections: [] }] });
      }}>{t('locations.Parts.add_page')}</Button>}
    </section>
  );
}

/** Which services this location has. Head office may want to be asked first. */
function Offered({ siteId, one, reload }: { siteId: string; one: One; reload: () => void }) {
  const [asking, ask] = useState<{ id: string; title: string; offered: boolean }>();
  const [pricing, price] = useState<One['offered'][number]>();
  const [busy, wait] = useState(false);
  const { ask: must, own_prices } = one.rules;
  const list = one.offered.filter(({ kind }) => kind !== 'offers');
  const set = async (entry: string, body: object) => {
    wait(true);
    try {
      const done = await live<{ asked: boolean }>(siteId, 'PUT', '/services', { locations: [one.id], entries: [entry], ...body });
      if (done) announce(done.asked ? t('locations.Parts.asked') : t('locations.Services.saved'));
      reload();
      return !!done;
    } catch (cause) {
      announce(messageOf(cause));
      return false;
    } finally {
      wait(false);
    }
  };
  if (!list.length) return null;
  return (
    <section>
      <h3>{t('locations.Parts.offered')}</h3>
      <p class="loc-help">{must ? t('locations.Parts.offered_ask') : t('locations.Parts.offered_now')}</p>
      <ul class="loc-list">
        {list.map((entry) => (
          <li key={entry.id}>
            <label class="check loc-name">
              <input type="checkbox" role="switch" checked={entry.on} disabled={busy || !one.may.edit || entry.asked?.status === 'open'} onChange={(event) => {
                const offered = event.currentTarget.checked;
                if (must) {
                  event.currentTarget.checked = entry.on;
                  ask({ id: entry.id, title: entry.title, offered });
                } else void set(entry.id, { offered });
              }} />
              <span>{entry.title} <small>{entry.own?.price ?? entry.price}</small></span>
            </label>
            {entry.asked?.status === 'open' && <Badge tone="plan">{t('locations.Parts.waits')}</Badge>}
            {entry.asked?.status === 'declined' && entry.asked.answer && <small>{t('locations.Parts.declined', { answer: entry.asked.answer })}</small>}
            {entry.own?.from_day && <small>{t('locations.Parts.from', { day: plainDay(entry.own.from_day) })}</small>}
            {own_prices && entry.on && one.may.edit && <Button variant="ghost" onClick={() => price(entry)}>{t('locations.Parts.price')}</Button>}
          </li>
        ))}
      </ul>
      {asking && <Question title={asking.offered ? t('locations.Parts.ask_on', { title: asking.title }) : t('locations.Parts.ask_off', { title: asking.title })}
        close={() => ask(undefined)} busy={busy} send={(reason, from_day) => void set(asking.id, { offered: asking.offered, reason, from_day: from_day || null }).then((done) => done && ask(undefined))} />}
      {pricing && <Price entry={pricing} busy={busy} close={() => price(undefined)} save={(body) => void set(pricing.id, body).then((done) => done && price(undefined))} />}
    </section>
  );
}

function Question({ title, close, send, busy }: { title: string; close: () => void; send: (reason: string, day: string) => void; busy: boolean }) {
  const [reason, say] = useState('');
  const [day, from] = useState('');
  return (
    <Dialog title={title} onDismiss={close}>
      <form class="stack" onSubmit={(event) => { event.preventDefault(); send(reason, day); }}>
        <p>{t('locations.Parts.ask_about')}</p>
        <Field label={t('locations.Parts.reason')}>{({ id }) => <TextArea id={id} rows={2} maxLength={1000} disabled={busy} value={reason} change={(text) => say(typeof text === 'string' ? text : '')} />}</Field>
        <Field label={t('locations.Parts.day')} help={t('locations.Parts.day_help')}>{(props) => <Input {...props} type="date" min={today()} disabled={busy} value={day} onInput={(event) => from(event.currentTarget.value)} />}</Field>
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>{t('locations.Parts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy}>{t('locations.Parts.ask')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

function Price({ entry, close, save, busy }: { entry: One['offered'][number]; close: () => void; save: (body: object) => void; busy: boolean }) {
  const [price, set] = useState(entry.own?.price ?? '');
  const [note, say] = useState(entry.own?.note ?? '');
  return (
    <Dialog title={entry.title} onDismiss={close}>
      <form class="stack" onSubmit={(event) => { event.preventDefault(); save({ price: price || null, note: note || null }); }}>
        <Field label={t('locations.Parts.own_price')} help={entry.price ? t('locations.Parts.own_price_help', { price: entry.price }) : undefined}>
          {(props) => <Input {...props} maxLength={60} placeholder={entry.price} disabled={busy} value={price} onInput={(event) => set(event.currentTarget.value)} />}
        </Field>
        <Field label={t('locations.Parts.own_note')}>{(props) => <Input {...props} maxLength={300} disabled={busy} value={note} onInput={(event) => say(event.currentTarget.value)} />}</Field>
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>{t('locations.Parts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy}>{t('locations.Parts.save_live')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

const STATES = { live: t('locations.state.live'), waiting: t('locations.state.waiting'), draft: t('locations.state.draft') };

/** News, offers and services that belong to this location alone. */
function News({ siteId, one }: { siteId: string; one: One }) {
  const [naming, name] = useState<One['lists'][number]>();
  const [title, set] = useState('');
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  useEffect(() => fail(''), [title]);
  if (!one.lists.length && !one.own.length) return null;
  return (
    <section>
      <h3>{t('locations.Parts.news')}</h3>
      <p class="loc-help">{t('locations.Parts.news_help')}</p>
      <ul class="loc-list">
        {one.own.map((entry) => (
          <li key={entry.id}>
            <a class="loc-name" href={itemUrl(entry.id)} onClick={follow}>{entry.title}</a>
            <Badge tone={entry.state === 'live' ? 'good' : 'plain'}>{STATES[entry.state]}</Badge>
          </li>
        ))}
      </ul>
      {one.may.edit && <div class="loc-row">
        {one.lists.map((list) => <Button key={list.collection} onClick={() => { set(''); name(list); }}>{t('locations.Parts.new', { one: list.one })}</Button>)}
      </div>}
      {naming && (
        <Dialog title={t('locations.Parts.new', { one: naming.one })} onDismiss={() => name(undefined)}>
          <form class="stack" onSubmit={(event) => {
            event.preventDefault();
            wait(true);
            send<{ id: string }>(siteId, 'POST', `/one/${encodeURIComponent(one.id)}/entries`, { collection: naming.collection, title })
              .then(({ id }) => { name(undefined); go(itemUrl(id)); }, (cause) => fail(messageOf(cause))).finally(() => wait(false));
          }}>
            <Field label={t('locations.Parts.name')} error={error}>{(props) => <Input {...props} required autofocus maxLength={120} disabled={busy} value={title} onInput={(event) => set(event.currentTarget.value)} />}</Field>
            <div class="confirm-actions">
              <Button disabled={busy} onClick={() => name(undefined)}>{t('locations.Parts.cancel')}</Button>
              <Button variant="primary" type="submit" disabled={busy || !title.trim()}>{t('locations.Parts.write')}</Button>
            </div>
          </form>
        </Dialog>
      )}
    </section>
  );
}
