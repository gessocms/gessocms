import { useEffect, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { Button } from '../ui/controls';
import { LevelChoice } from './LevelChoice';
import { askedFor, preselected, wayBack, type Asked, type Level } from './logic';
import { consent as words, NEVER_SEES } from './words';
import './connect.css';

/** Where a person decides whether an app may work on the site for them. */
export function Consent() {
  const query = askedFor(location.search);
  const [asked, setAsked] = useState<Asked>();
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
    request<Asked>('/connect/request', { method: 'POST', body: { query }, signal: controller.signal }).then((reply) => {
      if (controller.signal.aborted) return;
      const back = wayBack(reply);
      if (back) return leave(back);
      setAsked(reply);
      choose(preselected(reply.levels));
    }, (cause) => {
      if (!controller.signal.aborted) fail(messageOf(cause));
    });
    return () => controller.abort();
  }, [query, attempt]);

  async function decide(agreed: boolean) {
    wait(true);
    fail('');
    try {
      const back = wayBack(await request('/connect/decision', { method: 'POST', body: agreed ? { query, level } : { query } }));
      if (!back) throw new Error();
      leave(back);
    } catch (cause) {
      fail(messageOf(cause));
      wait(false);
    }
  }

  return <main class="consent">
    <span class="wordmark">gesso<i /></span>
    {leaving ? <p role="status">{words.leaving}</p>
      : !asked && error ? <>
        <h1>{words.failed}</h1>
        <p role="alert">{error}</p>
        <div class="settings-actions">
          <Button onClick={() => retry(attempt + 1)}>{words.retry}</Button>
          <a class="g-button g-button--ghost" href="/editor/">{words.editor}</a>
        </div>
      </>
      : !asked ? <p role="status">{words.checking}</p>
      : <form onSubmit={(e) => { e.preventDefault(); void decide(true); }}>
        <h1>{words.title(asked.app, asked.site)}</h1>
        <p>{words.as(asked.person)}</p>
        <dl>
          <div><dt>{words.who(asked.app)}</dt><dd>{asked.from}</dd></div>
          <div><dt>{words.back}</dt><dd>{asked.local ? words.thisComputer : asked.returnTo}</dd></div>
        </dl>
        {asked.local && <p class="consent-warning">{words.local(asked.app)}</p>}
        <LevelChoice legend={words.choose} levels={asked.levels} value={level} change={choose} disabled={busy} />
        <p>{NEVER_SEES} {words.end}</p>
        {error && <p role="alert">{error}</p>}
        <div class="settings-actions">
          <Button variant="primary" type="submit" disabled={busy}>{busy ? words.connecting : words.connect}</Button>
          <Button disabled={busy} onClick={() => void decide(false)}>{words.cancel}</Button>
        </div>
      </form>}
  </main>;
}
