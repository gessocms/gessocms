import type { EditorState } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { around, isPart, removeAt, setAttrs, takeOut } from './commands';
import { Float } from './Float';
import { schema } from './schema';
import { Bar, Menu, Tool } from './Toolbar';
import { t } from '../words';

const { nodes: n } = schema;

const TONES = [
  { value: 'note', label: t('richtext.PartBar.note') },
  { value: 'tip', label: t('richtext.PartBar.tip') },
  { value: 'warning', label: t('richtext.PartBar.warning') },
];
const LOOKS = [
  { value: 'filled', label: t('richtext.PartBar.filled') },
  { value: 'outline', label: t('richtext.PartBar.outline') },
];

/** The callout, fold or button at the cursor. A table in it has tools of its own. */
export function partAt(state: EditorState) {
  const found = around(state, (node) => isPart(node) || node.type === n.table);
  return found && isPart(found.node) ? found : null;
}

export function PartBar({ view, state, editLink }: { view: EditorView; state: EditorState; editLink: (pos: number) => void }) {
  const part = partAt(state);
  if (!part) return null;
  const { node, pos } = part;
  const run = (command: ReturnType<typeof takeOut>) => {
    command(view.state, view.dispatch, view);
    view.focus();
  };
  const choice = (label: string, name: string, options: typeof TONES) => (
    <Menu label={label} text={options.find((o) => o.value === node.attrs[name])?.label} one onClose={() => view.focus()}
      items={options.map((o) => ({ id: o.value, label: o.label, checked: o.value === node.attrs[name], run: () => run(setAttrs(pos, { [name]: o.value })) }))} />
  );
  const at = () => {
    const dom = view.isDestroyed ? null : view.nodeDOM(pos);
    // A button is not as wide as its line.
    return dom instanceof HTMLElement ? (dom.querySelector(':scope > a') ?? dom).getBoundingClientRect() : null;
  };
  const bar = (label: string, tools: preact.ComponentChildren) => (
    <Float at={at} side="bottom" align="start" class="rt-tools"><Bar label={label} onEscape={() => view.focus()}>{tools}</Bar></Float>
  );
  if (node.type === n.button) {
    const { href } = node.attrs;
    return bar(t('richtext.PartBar.button'), (
      <>
        <a class="rt-address" href={href} target="_blank" rel="noopener noreferrer" title={t('richtext.Panels.open', { href })}>{href.replace(/^(https?:\/\/(www\.)?|mailto:|tel:)/, '')}</a>
        <Tool label={t('richtext.PartBar.change_where_it_leads')} onClick={() => editLink(pos)}>{t('richtext.Panels.edit')}</Tool>
        {choice(t('richtext.PartBar.look_of_the_button'), 'look', LOOKS)}
        <Tool label={t('richtext.PartBar.remove_button')} icon="trash" onClick={() => run(removeAt(pos))} />
      </>
    ));
  }
  return node.type === n.callout
    ? bar(t('richtext.PartBar.callout'), <>
      {choice(t('richtext.PartBar.what_the_callout_is_for'), 'tone', TONES)}
      <Tool label={t('richtext.PartBar.take_the_text_out')} onClick={() => run(takeOut(pos))}>{t('richtext.PartBar.take_out')}</Tool>
    </>)
    : bar(t('richtext.PartBar.fold'), <Tool label={t('richtext.PartBar.take_the_text_out')} onClick={() => run(takeOut(pos))}>{t('richtext.PartBar.take_out')}</Tool>);
}
