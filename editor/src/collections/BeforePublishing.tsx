import { useState } from 'preact/hooks';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { AlsoDrafts } from './AlsoDrafts';
import { chosenAtFirst, LISTED, rememberLeft, worstOf, type Checks, type Finding } from './checks';
import { t } from '../words';

function List({ rows, reveal }: { rows: Finding[]; reveal?: (field: string) => void }) {
  return (
    <ul>
      {rows.map((f) => (
        <li key={f.code + f.message}>
          <strong>{f.title}</strong> {f.message}
          {reveal && f.fields?.[0] && <> <Button variant="ghost" onClick={() => reveal(f.fields![0])}>{t('collections.BeforePublishing.go_there')}</Button></>}
          {f.code === 'site_links' && can('manageAppearance') && <> <a href="?tab=Navigation">{t('collections.BeforePublishing.open_navigation')}</a></>}
        </li>
      ))}
    </ul>
  );
}

/** What a visitor would notice on the finished page, and the drafts that can go out with it. */
export function Look({ id, checks, chosen, choose, reveal, blocking = true, brief }: {
  id: string;
  checks: Checks;
  chosen: ReadonlySet<string>;
  /** Without it, the drafts are only named. */
  choose?: (next: Set<string>) => void;
  reveal?: (field: string) => void;
  /** Whether to say what keeps it from being published. */
  blocking?: boolean;
  /** Only what somebody has to decide about. */
  brief?: boolean;
}) {
  const { drafts, findings } = checks;
  const listed = drafts.length > 0 && choose;
  const stops = blocking ? findings.filter((f) => f.level === 'stop') : [];
  const rows = findings.filter((f) => f.level !== 'stop' && !(listed && LISTED.includes(f.code)));
  const serious = rows.filter((f) => f.level === 'warn');
  const minor = brief ? [] : rows.filter((f) => f.level === 'note');
  return (
    <>
      {stops.length > 0 && (
        <section class="item-problems">
          <h3>{t('collections.BeforePublishing.this_keeps_it_from_being')}</h3>
          <List rows={stops} reveal={reveal} />
        </section>
      )}
      {listed && <AlsoDrafts drafts={drafts} chosen={chosen} choose={choose} />}
      {serious.length + minor.length > 0 ? (
        <section class="item-findings">
          <h3>{serious.length ? t('collections.BeforePublishing.worth_a_look') : t('collections.BeforePublishing.good_to_know')}</h3>
          <List rows={[...serious, ...minor]} reveal={reveal} />
        </section>
      ) : !stops.length && !listed && !brief && <section class="item-findings"><h3>{t('collections.BeforePublishing.nothing_to_fix_on_the')}</h3></section>}
      {checks.path && (
        <p class="see-finished"><a href={`/api/editor/items/${encodeURIComponent(id)}/preview`} target="_blank" rel="noopener">{t('collections.BeforePublishing.see_the_finished_page')}</a></p>
      )}
    </>
  );
}

/** Between the Publish button and the site, only when there is something to say. */
export function BeforePublishing({ id, one, checks, live, busy, publish, reveal, close }: {
  id: string;
  one: string;
  checks: Checks;
  live: boolean;
  busy: boolean;
  publish: (also: string[]) => void;
  reveal: (field: string) => void;
  close: () => void;
}) {
  const [chosen, choose] = useState(() => chosenAtFirst(checks.drafts));
  const stopped = checks.findings.some((f) => f.level === 'stop') || worstOf(checks.drafts, chosen) === 'stop';
  const go = live ? t('collections.BeforePublishing.publish_changes') : t('collections.BeforePublishing.publish');
  return (
    <Dialog title={live ? t('collections.BeforePublishing.publish_the_changes_to_this', { one }) : t('collections.BeforePublishing.publish_this', { one })} class="item-review" onDismiss={() => !busy && close()}>
      <Look id={id} checks={checks} chosen={chosen} choose={choose} reveal={(field) => {
        close();
        // The dialog gives the cursor back first.
        requestAnimationFrame(() => reveal(field));
      }} />
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>{t('collections.BeforePublishing.keep_editing')}</Button>
        <Button variant="primary" disabled={busy || stopped} onClick={() => {
          rememberLeft(checks.drafts, chosen);
          publish([...chosen]);
        }}>
          {busy ? t('collections.BeforePublishing.publishing') : chosen.size ? t('collections.BeforePublishing.publish_all', { value: chosen.size + 1 }) : go}
        </Button>
      </div>
    </Dialog>
  );
}
