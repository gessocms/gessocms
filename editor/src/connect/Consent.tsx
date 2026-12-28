import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Button } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { Problem } from '../ui/loaded';
import { LevelChoice } from './LevelChoice';
import { shortDay } from '../ui/time';
import { askedFor, hasRoom, isFaulty, preselected, replaces, wayBack, webAddress, type Asked, type Faulty, type Level } from './logic';
import { consent as words, NEVER_SEES } from './words';
import { Visit, VISIT } from './Visit';
import './connect.css';
import { t } from '../words';

/** Somebody else asks: an app that wants to work on the site, or another installation that wants to know who this is. */
export function Consent() {
  const query = askedFor(location.search);
  return query.startsWith(VISIT) ? <Visit query={query} /> : <Ask query={query} />;
}

/** Where a person decides whether an app may work on the site for them. */
function Ask({ query }: { query: string }) {
  const [asked, setAsked] = useState<Asked>();
  const [faulty, setFaulty] = useState<Faulty>();
  const [replace, setReplace] = useState(false);
  const [level, choose] = useState<Level>('look');
  const [error, fail] = useState('');
  const [busy, wait] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [attempt, retry] = useState(0);

  function leave(to: string) {
    setLeaving(true);
    // The request must not come back with the Back button.
    location.replace(to);
  }

  useEffect(() => {
    document.title = 'gesso.';
    const controller = new AbortController();
    fail('');
    setAsked(undefined);
    request<Asked | Faulty>('/connect/request', { method: 'POST', body: { query }, signal: controller.signal }).then((reply) => {
      if (controller.signal.aborted) return;
      // Never leaves by itself: anybody can name any page as the way back.
      if (isFaulty(reply)) return setFaulty(reply);
      setAsked(reply);
      choose(preselected(reply.levels));
      setReplace(replaces(reply));
    }, (cause) => {
      if (!controller.signal.aborted) fail(messageOf(cause));
    });
    return () => controller.abort();
  }, [query, attempt]);

  async function decide(agreed: boolean) {
    wait(true);
    fail('');
    try {
      const back = wayBack(await request('/connect/decision', { method: 'POST', body: agreed ? { query, level, replace } : { query } }));
      if (!back) throw new Error();
      leave(back);
    } catch (cause) {
      fail(messageOf(cause));
      wait(false);
    }
  }

  const place = ({ local, returnTo }: Asked | Faulty) => local ? words.thisComputer(returnTo) : returnTo;
  const editor = <a class="g-button g-button--ghost" href="/editor/">{words.editor}</a>;
  const again = <Button onClick={() => retry(attempt + 1)}>{words.retry}</Button>;
  const full = !!asked && !hasRoom(asked, replace);

  return <main class="consent">
    <span class="wordmark">{t('connect.Consent.gesso')}<i /></span>
    {leaving ? <p role="status">{words.leaving}</p>
      : faulty ? <>
        <h1>{words.failed}</h1>
        <Problem>{faulty.problem}</Problem>
        <dl>
          <div><dt>{words.who(faulty.app)}</dt><dd>{faulty.from}</dd></div>
          <div><dt>{words.asksBack}</dt><dd>{place(faulty)}</dd></div>
        </dl>
        <div class="settings-actions">
          {webAddress(faulty.back) && <Button onClick={() => leave(webAddress(faulty.back))}>{words.goBack(faulty.returnTo)}</Button>}
          {editor}
        </div>
      </>
      : !asked && error ? <>
        <h1>{words.failed}</h1>
        <Problem>{error}</Problem>
        <div class="settings-actions">
          {again}
          {editor}
        </div>
      </>
      : !asked ? <Skeleton label={words.checking} lines={6} />
      : <form onSubmit={(e) => { e.preventDefault(); void decide(true); }}>
        <h1>{words.title(asked.app, asked.site)}</h1>
        <p>{words.as(asked.person)}</p>
        <dl>
          <div><dt>{words.who(asked.app)}</dt><dd>{asked.from}</dd></div>
          <div><dt>{words.back}</dt><dd>{place(asked)}</dd></div>
        </dl>
        {asked.local && <p class="consent-warning">{words.local(asked.app)}</p>}
        <LevelChoice legend={words.choose} levels={asked.levels} value={level} change={choose} disabled={busy} />
        {asked.same && <label class="consent-replace">
          <input type="checkbox" checked={replace} disabled={busy} onChange={(e) => setReplace(e.currentTarget.checked)} />
          <span>
            <strong>{words.replace(asked.same.count, shortDay(asked.same.createdAt))}</strong>
            <small>{asked.local ? words.replaceLocal : words.replaceWeb}</small>
          </span>
        </label>}
        <p>{NEVER_SEES} {words.end}</p>
        {full && <Problem>{words.full} <a href="/editor/?tab=AI%20apps" target="_blank" rel="noopener">{words.apps}</a></Problem>}
        {error && <Problem>{error}</Problem>}
        <div class="settings-actions">
          {full ? again
            : <Button variant="primary" type="submit" disabled={busy}>{busy ? words.connecting : words.connect}</Button>}
          <Button disabled={busy} onClick={() => void decide(false)}>{words.cancel}</Button>
        </div>
      </form>}
  </main>;
}
