import type { Level, Offered } from './logic';
import { LEVELS, screen } from './words';

/** The levels as radio buttons, each with what it can do on this server now. */
export function LevelChoice({ levels, value, change, disabled, legend }: {
  levels: Offered[]; value: Level; change: (level: Level) => void; disabled?: boolean; legend: string;
}) {
  return <fieldset class="connect-levels" disabled={disabled}>
    <legend>{legend}</legend>
    {levels.map(({ level, allowed, tools }) => <label key={level}>
      <input type="radio" name="level" checked={value === level} disabled={!allowed} onChange={() => change(level)} />
      <span>
        <strong>{LEVELS[level].name}</strong>
        <small>{LEVELS[level].detail}</small>
        <small>{allowed ? screen.tools(tools) : screen.notYours}</small>
      </span>
    </label>)}
  </fieldset>;
}
