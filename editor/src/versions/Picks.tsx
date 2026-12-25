import { t } from '../words';

/** One block of a page or field of an item that can be put back by itself. */
export interface Pick {
  id: string;
  title: string;
  /** What became of it since. */
  said: string;
  /** The section it is in. */
  inside?: string;
}

/** Everything that differs from what is there now, to choose from. */
export function Picks({ all, chosen, choose, disabled }: { all: Pick[]; chosen: ReadonlySet<string>; choose: (ids: Set<string>) => void; disabled: boolean }) {
  const toggle = (id: string, on: boolean) => {
    const next = new Set(chosen);
    if (on) next.add(id);
    else next.delete(id);
    choose(next);
  };
  return (
    <details class="history-picks">
      <summary>{t('versions.history.picks.title')}</summary>
      <fieldset disabled={disabled} aria-label={t('versions.history.picks.title')}>
        <p class="muted">{t('versions.history.picks.hint')}</p>
        <ul>
          {all.map(({ id, title, said, inside }) => (
            <li key={id}>
              <label>
                <input type="checkbox" checked={chosen.has(id)} onChange={(event) => toggle(id, event.currentTarget.checked)} />
                <span><strong>{title}</strong>{inside && <small>{t('versions.history.picks.inside', { section: inside })}</small>}{said && <span>{said}</span>}</span>
              </label>
            </li>
          ))}
        </ul>
      </fieldset>
    </details>
  );
}
