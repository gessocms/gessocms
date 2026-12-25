import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Problem } from '../ui/loaded';
import { t } from '../words';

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
  ['mentions', t('pages.Preferences.someone_mentions_me')],
  ['comments', t('pages.Preferences.new_comments_and_replies')],
  ['reviews', t('pages.Preferences.review_requests_and_decisions')],
  ['schedules', t('pages.Preferences.scheduled_pages_published_stopped_or')],
  ['forms', t('pages.Preferences.form_responses')],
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
      <h3>{t('pages.Preferences.email_notifications')}</h3>
      {!view && !error && <p>{t('pages.Preferences.loading_your_choices')}</p>}
      {view && (
        <>
          <p>
            {view.demo ? view.demo : !view.mailEnabled
              ? t('pages.Preferences.this_site_does_not_send')
              : view.email
                ? t('pages.Preferences.sent_to', { email: view.email })
                : t('pages.Preferences.your_account_has_no_email')}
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
      {saved && <p role="status">{t('pages.Preferences.saved')}</p>}
      {error && <Problem>{error}</Problem>}
      <button class="secondary" disabled={busy} onClick={back}>
        {t('pages.Preferences.back_to_account')}
      </button>
    </section>
  );
}
