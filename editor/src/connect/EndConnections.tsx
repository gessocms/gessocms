import { ending } from './notice';

/** Beside everything that signs out other sessions: apps and keys would go on working. */
export function EndConnections({ count, end, change, disabled, removing }: {
  count: number; end: boolean; change: (end: boolean) => void; disabled?: boolean;
  /** For a list of passkeys, where it is not said yet what it goes with. */
  removing?: boolean;
}) {
  if (!count) return null;
  return <>
    <label class="account-choice">
      <input type="checkbox" checked={end} disabled={disabled} aria-describedby="end-connections"
        onChange={(e) => change(e.currentTarget.checked)} />
      {removing ? ending.withPasskey(count) : ending.label(count)}
    </label>
    <small id="end-connections">{ending.hint}</small>
  </>;
}
