import { GROUPS, type Named, type Names } from '../look/names';
import { t } from '../words';
import './style-value.css';

const VALUE = /var\(--site-[\w-]+\)/g;

/** A value of a style as people know it: by the name that the site has for it, and a color with a look at it. */
export function StyleValue({ value, names }: { value: string; names?: Names }) {
  if (!value) return <em>{t('versions.describe.as_in_the_design')}</em>;
  const all = names ? GROUPS.flatMap((group): Named[] => names[group]) : [];
  const known = (css: string) => all.find((one) => one.css === css);
  const drawn = value.replace(VALUE, (css) => known(css)?.value ?? css);
  const color = !/^(inherit|initial|unset|revert|currentcolor)$/i.test(drawn) && !drawn.includes('var(') && !!globalThis.CSS?.supports?.('color', drawn);
  return <>{color && <><span class="style-color" style={{ background: drawn }} aria-hidden="true" /> </>}{value.replace(VALUE, (css) => known(css)?.name ?? css)}</>;
}
