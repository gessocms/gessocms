import { useEffect, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';

type Topic = 'mentions' | 'comments' | 'reviews' | 'schedules' | 'forms';
interface View {
  preferences: Record<Topic, boolean>;
  email: string | null;
  mailEnabled: boolean;
  canReceiveForms: boolean;
  /** Set in the demo, which sends nothing. */
  demo?: string;
}

const TOPICS: [Topic, string][] = [
  ['mentions', 'Someone mentions me'],
  ['comments', 'New comments and replies'],
  ['reviews', 'Review requests and decisions'],
  ['schedules', 'Scheduled pages: published, stopped or failed'],
  ['forms', 'Form responses'],
];

const PATH = '/notifications/preferences';

/** What this person gets by email. Everything also shows in the editor. */
export function Preferences({ back }: { back: () => void }) {
  const [view, setView] = useState<View>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [saved, setSaved] = useState(false);

  useEffect(() => {
    request<View>(PATH).then(setView, (cause) => setError(messageOf(cause)));
  }, []);

  async function choose(topic: Topic, on: boolean) {
    if (!view) return;
    const preferences = { ...view.preferences, [topic]: on };
    setView({ ...view, preferences });
    setBusy(true);
    setSaved(false);
    setError('');
    try {
      setView(await request<View>(PATH, { method: 'PUT', body: preferences }));
      setSaved(true);
    } catch (cause) {
      setView(view);
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section class="access-panel">
      <h3>Email notifications</h3>
      {!view && !error && <p>Loading your choices…</p>}
      {view && (
        <>
          <p>
            {view.demo ? view.demo : !view.mailEnabled
              ? 'This site does not send email yet. An owner can turn it on in Settings, under Mail. Your choices are kept until then.'
              : view.email
                ? 'Sent to ' + view.email + '.'
                : 'Your account has no email address, so nothing can be sent to you.'}
          </p>
          {TOPICS.filter(([topic]) => topic !== 'forms' || view.canReceiveForms).map(([topic, label]) => (
            <label class="account-choice" key={topic}>
              <input
                type="checkbox"
                checked={view.preferences[topic]}
                disabled={busy || !!view.demo}
                onChange={(event) => void choose(topic, event.currentTarget.checked)}
              />
              {label}
            </label>
          ))}
        </>
      )}
      {saved && <p role="status">Saved.</p>}
      {error && <p role="alert">{error}</p>}
      <button class="secondary" disabled={busy} onClick={back}>
        Back to account
      </button>
    </section>
  );
}
