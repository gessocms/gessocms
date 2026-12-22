import type { ComponentChildren, JSX } from 'preact';
import { Button, Input } from '../ui/controls';
import type { FieldErrors } from '../ui/fieldErrors';
import type { Data } from './Appearance';

function Check({ checked, onChange, children }: { checked: boolean; onChange: (on: boolean) => void; children: ComponentChildren }) {
  return (
    <label class="ap-check">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.currentTarget.checked)} />
      <span>{children}</span>
    </label>
  );
}

/** What Gesso draws around every page besides the links: the bar on top and the footer. */
export function SiteHeader({ draft, current, change, errors, goal }: {
  draft: Data;
  /** False on a site from before, which shows its menu as a plain list of links. */
  current: boolean;
  change: (draft: Data) => void;
  errors: FieldErrors;
  /** What the field for the address of the button carries, and what is said below it. */
  goal: { props: JSX.IntrinsicElements['input']; note: ComponentChildren };
}) {
  if (!current)
    return (
      <div class="ap-note">
        <strong>Your menu is a plain list of links above each page</strong>
        <p>
          Gesso can put it in a header with the name of your site instead. The header takes its font and colors from the
          theme and folds into a menu button on phones. If your pages already have a header of their own, remove it from
          them.
        </p>
        <Button onClick={() => change({ ...draft, look: 1, header: { show: true, center: false, line: true } })}>
          Use the site header
        </Button>
      </div>
    );
  const header = draft.header ?? { show: draft.links.length > 0, center: false, line: false };
  const footer = draft.footer ?? { show: false, text: '', menu: false };
  const setHeader = (part: Partial<typeof header>) => change({ ...draft, header: { ...header, ...part } });
  const setFooter = (part: Partial<typeof footer>) => change({ ...draft, footer: { ...footer, ...part } });
  const button = header.button ?? { label: '', href: '' };
  const setButton = (part: Partial<typeof button>) => {
    const next = { ...button, ...part };
    setHeader({ button: next.label || next.href ? next : undefined });
  };
  return (
    <>
      <h2>Header</h2>
      <Check checked={header.show} onChange={(show) => setHeader({ show })}>
        Show the site name and menu on top of every page
      </Check>
      {header.show && (
        <>
          <Check checked={header.center} onChange={(center) => setHeader({ center })}>Center the name above the menu</Check>
          <Check checked={header.line} onChange={(line) => setHeader({ line })}>Line under the header</Check>
          <div class="ap-row">
            <Input
              aria-label="Header button label"
              placeholder="Button label, like Book a table"
              maxLength={60}
              value={button.label}
              onInput={(e) => setButton({ label: e.currentTarget.value })}
              {...errors.at('header.label')}
            />
            <Input
              aria-label="Header button destination"
              placeholder="/contact"
              value={button.href}
              onInput={(e) => setButton({ href: e.currentTarget.value.trim() })}
              {...goal.props}
            />
            {errors.note('header.label')}
            {goal.note}
          </div>
        </>
      )}
      <h2>Footer</h2>
      <Check checked={footer.show} onChange={(show) => setFooter({ show })}>Show a footer with the site name</Check>
      {footer.show && (
        <>
          <div class="ap-row">
            <Input
              aria-label="Footer text"
              placeholder="A line about you, or your address"
              maxLength={300}
              value={footer.text}
              onInput={(e) => setFooter({ text: e.currentTarget.value })}
            />
          </div>
          <Check checked={footer.menu} onChange={(menu) => setFooter({ menu })}>Repeat the menu in the footer</Check>
        </>
      )}
    </>
  );
}
