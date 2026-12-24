import { ending, total, type Has } from './ending';

/** Beside everything that signs out sessions: apps and keys would go on working. */
export function EndConnections({ has, end, change, disabled, label = ending.label, turningOn }: {
  has: Has; end: boolean; change: (end: boolean) => void; disabled?: boolean;
  label?: (has: Has) => string;
  /** Two-step sign-in, with this step. */
  turningOn?: boolean;
}) {
  if (!total(has)) return null;
  return <>
    <label class="account-choice">
      <input type="checkbox" checked={end} disabled={disabled} aria-describedby="end-connections"
        onChange={(e) => change(e.currentTarget.checked)} />
      {label(has)}
    </label>
    <small id="end-connections">{ending.hint(has, turningOn)}</small>
  </>;
}
