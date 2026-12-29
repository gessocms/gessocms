import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import { AllSelection, TextSelection } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { messageOf } from '../api/message';
import { Button } from '../ui/controls';
import { isDark } from '../ui/themeChoice';
import type { MediaKind } from '../media/formats';
import { blocksFor } from './blocks';
import { addFiles } from './clipboard';
import { around as nodeAround, insertMedia, insertPictures, linkRange, setAttrs, shownAs } from './commands';
import { serialize } from './html';
import { atSelection, closeFind, EmbedForm, FigureBar, FindBar, LinkCard, LinkForm, SlashMenu, TableBar, type PickLink } from './Panels';
import { Float } from './Float';
import { PartBar, partAt } from './PartBar';
import { schema } from './schema';
import { slash } from './slash';
import { Tool, Toolbar } from './Toolbar';
import { Uploads, type Picture } from './uploads';
import { createView, hold, putIn, retype, showValue, showWriters, type Writer } from './view';
import { selectedFigure } from './views';
import { minutesToRead, wordsIn } from './words';
import type { Answer } from '../assist/offer';
import { t } from '../words';

export type RichTextProps = {
  /** The name of the field, for people who cannot see where it stands. */
  label: string;
  value: string;
  /** Called with every change, and what this showed before it. Wait before saving it. */
  onChange: (html: string, before: string) => void;
  /** Who else writes in here, and in which paragraph. */
  writers?: Writer[];
  /** The cursor went into another paragraph. */
  onPlace?: (paragraph: number) => void;
  /**
   * `field` has its tools above the text, `page` shows them beside the
   * selection, `full` fills the window until `onDone`.
   */
  mode?: 'field' | 'page' | 'full';
  onDone?: () => void;
  /** Typed before this was here, to be typed again. Even without a letter, the cursor goes into the text. */
  typed?: string;
  /** Put a file in the library. Without it, nothing can be added from the device. */
  onUpload?: (file: File) => Promise<Picture>;
  /** Let the person choose a file of one kind from the library. */
  pickMedia?: (kind: MediaKind) => Promise<Picture | null>;
  /** The same for several pictures at once. Without it, they are chosen one by one. */
  pickMany?: () => Promise<Picture[] | null>;
  /** Let the person choose a page to link to. */
  pickLink?: PickLink;
  /** Let the person ask the AI about the whole text, or the selected part of it. */
  askAi?: (html: string, part: boolean) => Promise<Answer | undefined>;
  /** Files still going up. They are not in the value yet. */
  onUploading?: (count: number) => void;
  placeholder?: string;
  readOnly?: boolean;
  required?: boolean;
  invalid?: boolean;
  describedBy?: string;
  /** With `page`: write in this element, where the text is shown already. The tools are drawn beside it. */
  mount?: HTMLElement;
  onReady?: (view: EditorView) => void;
  /** Draw an embed as the page around the text does. */
  frame?: (url: string) => HTMLElement | null;
  /** Undo for the whole page. Without it, the text has an undo history of its own. */
  onUndo?: (redo: boolean) => void;
  /** Escape, when it closes nothing in here. */
  onEscape?: () => void;
};

type Panel = { kind: 'link'; pos: number | null } | { kind: 'embed' | 'button' } | null;

const THEME = 'gesso.writing.theme';
function savedTheme(): 'light' | 'dark' {
  try {
    const saved = localStorage.getItem(THEME);
    if (saved === 'light' || saved === 'dark') return saved;
  } catch {
    // Storage can be turned off. The system's choice still works.
  }
  return isDark() ? 'dark' : 'light';
}

export function RichText(props: RichTextProps) {
  const { label, value, mode = 'field', readOnly = false, pickLink, mount: place } = props;
  const latest = useRef(props);
  latest.current = props;
  const id = useId();
  const slashId = `${id}-blocks`;
  const [, draw] = useState(0);
  const [full, setFull] = useState(mode === 'full');
  const [theme, setTheme] = useState(savedTheme);
  const [panel, setPanel] = useState<Panel>(null);
  const latestPanel = useRef(panel);
  latestPanel.current = panel;
  const [finding, setFinding] = useState(false);
  const [near, setNear] = useState(false);
  const [pressing, setPressing] = useState(false);
  const [notice, setNotice] = useState('');
  const mount = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const file = useRef<HTMLInputElement>(null);
  const view = useRef<EditorView | null>(null);
  const uploads = useRef<Uploads | null>(null);
  const shown = useRef(value);
  /** The value on screen as it was given or passed on, which is not always spelled as this would write it. */
  const given = useRef(value);
  const paragraph = useRef(-1);
  const busy = useRef(0);

  const library = async (pos: number | null, kind: MediaKind) => {
    const picture = await latest.current.pickMedia?.(kind).catch(() => setNotice(t('richtext.RichText.the_media_library_could_not')));
    const v = view.current;
    if (!v || v.isDestroyed) return;
    if (picture) {
      const attrs = shownAs(picture);
      if (pos === null) insertMedia(attrs)(v.state, v.dispatch);
      else setAttrs(pos, { ...attrs, ...(attrs.kind ? {} : { alt: v.state.doc.nodeAt(pos)?.attrs.alt || attrs.alt }), upload: null })(v.state, v.dispatch);
    }
    v.focus();
  };
  const pictures = async () => {
    const { pickMany, pickMedia } = latest.current;
    const found = await (pickMany ? pickMany() : pickMedia!('image').then((one) => one && [one])).catch(() => setNotice(t('richtext.RichText.the_media_library_could_not')));
    const v = view.current;
    if (!v || v.isDestroyed) return;
    if (found) insertPictures(found.map(shownAs))(v.state, v.dispatch);
    v.focus();
  };
  const another = (pos: number) => {
    const node = view.current?.state.doc.nodeAt(pos);
    if (node) void library(pos, node.type.name === 'figure' ? 'image' : node.attrs.kind === 'file' ? 'document' : node.attrs.kind);
  };
  const replace = props.pickMedia ? another : null;
  const blocks = useMemo(
    () => blocksFor({
      upload: props.onUpload ? () => file.current?.click() : null,
      library: props.pickMedia ? (kind) => void library(null, kind) : null,
      pictures: props.pickMedia ? () => void pictures() : null,
      embed: () => setPanel({ kind: 'embed' }),
      button: () => setPanel({ kind: 'button' }),
    }),
    [!props.onUpload, !props.pickMedia],
  );
  const latestBlocks = useRef(blocks);
  latestBlocks.current = blocks;

  const openLink = (pos: number | null = null) => {
    // The words of a button are all one link.
    const button = view.current && nodeAround(view.current.state, (node) => node.type === schema.nodes.button);
    setPanel({ kind: 'link', pos: pos ?? button?.pos ?? null });
  };
  const askAi = async () => {
    const v = view.current!;
    const { from, to, empty } = v.state.selection;
    const part = !empty && !(v.state.selection instanceof AllSelection);
    const answer = await latest.current.askAi!(serialize(part ? v.state.doc.cut(from, to) : v.state.doc), part).catch((cause: unknown) => setNotice(messageOf(cause)));
    if (v.isDestroyed) return;
    if (answer) putIn(v, answer.text, part || answer.added);
    v.focus();
  };
  const ai = props.askAi && !readOnly ? () => void askAi() : undefined;
  const leaveFull = () => {
    setPanel(null);
    if (mode === 'full') latest.current.onDone?.();
    else setFull(false);
  };
  const shortcuts = (e: KeyboardEvent): boolean => {
    if (!(e.metaKey || e.ctrlKey)) {
      if (e.key === 'Escape' && latest.current.onEscape && !(view.current && slash(view.current.state))) {
        latest.current.onEscape();
        return true;
      }
      if (!e.altKey || e.key !== 'F10') return false;
      // The tools for what is selected come before the ones that are always there.
      const bars = [...(root.current?.querySelectorAll('[role=toolbar]') ?? [])];
      (bars.find((b) => b.closest('[popover]')) ?? bars[0])?.querySelector<HTMLElement>('[tabindex="0"]')?.focus();
      return true;
    }
    const key = e.key.toLowerCase();
    const { onUndo } = latest.current;
    // A search or an address being typed has its own undo.
    if (onUndo && !(e.target instanceof HTMLInputElement) && !e.altKey && (key === 'z' || (key === 'y' && !e.shiftKey))) onUndo(key === 'y' || e.shiftKey);
    else if (key === 'k' && !e.shiftKey && !latest.current.readOnly) {
      const v = view.current;
      const at = v?.state.selection;
      // Only a picture can be a link as a whole.
      if (at && !at.$from.parent.type.spec.code && (!selectedFigure(at) || at.node.type.name === 'figure')) openLink(selectedFigure(at) ? at.from : null);
    } else if (key === 'f' && !e.shiftKey) setFinding(true);
    else if (key === 'f' && mode !== 'full' && !place) setFull((on) => !on);
    else return false;
    return true;
  };
  const latestShortcuts = useRef(shortcuts);
  latestShortcuts.current = shortcuts;

  const root = useRef<HTMLElement | null>(null);
  /** The focus went from the text or its tools to `relatedTarget`. */
  const left = (e: FocusEvent) => {
    paragraph.current = -1;
    const to = e.relatedTarget;
    const mine = (at: Node) => root.current?.contains(at) || place?.contains(at) || at === (root.current?.getRootNode() as ShadowRoot | undefined)?.host;
    if (to instanceof Node ? !mine(to) : document.hasFocus()) setNear(to === null && !!latestPanel.current);
  };

  useLayoutEffect(() => {
    const send = latest.current.onUpload;
    uploads.current = send
      ? new Uploads((f) => (latest.current.onUpload ?? send)(f), (job) => setNotice(job.state === 'failed' ? t('richtext.RichText.was_not_uploaded', { name: job.file.name, error: job.error }) : ''))
      : null;
    const v = createView({
      value: latest.current.value,
      mount: place,
      history: !latest.current.onUndo,
      uploads: uploads.current,
      slashId,
      blocks: () => latestBlocks.current,
      placeholder: () => latest.current.placeholder ?? t('richtext.RichText.write_paste_or_type_to'),
      readOnly: () => !!latest.current.readOnly,
      attributes: (state) => {
        const { label: name, readOnly: fixed, required, invalid, describedBy } = latest.current;
        const attrs: Record<string, string> = { role: 'textbox', tabindex: '0', 'aria-multiline': 'true', 'aria-label': name };
        // A block with one paragraph is published as that paragraph, without the look of an article.
        if (place && state.doc.childCount === 1 && state.doc.firstChild?.type.name === 'paragraph') attrs.class = 'rt-text rt-line';
        if (fixed) attrs['aria-readonly'] = 'true';
        if (required) attrs['aria-required'] = 'true';
        if (invalid) attrs['aria-invalid'] = 'true';
        if (describedBy) attrs['aria-describedby'] = describedBy;
        // Without a tab stop, text that cannot be edited could not be scrolled by keyboard.
        if (fixed) attrs.tabindex = '0';
        return attrs;
      },
      replace: latest.current.pickMedia ? another : null,
      frame: latest.current.frame,
      tell: setNotice,
      onKey: (e) => latestShortcuts.current(e),
      onUpdate: (now, tr, written) => {
        if (written) {
          const html = serialize(now.state.doc);
          if (html !== shown.current && tr.getMeta('fromOutside') !== true) {
            shown.current = html;
            const before = given.current;
            given.current = html;
            latest.current.onChange(html, before);
          }
        }
        const at = now.state.selection.$from.index(0);
        if (at !== paragraph.current && now.hasFocus()) latest.current.onPlace?.((paragraph.current = at));
        const count = uploads.current?.busy(now.state) ?? 0;
        if (count !== busy.current) {
          busy.current = count;
          latest.current.onUploading?.(count);
        }
        draw((n) => n + 1);
      },
    });
    view.current = v;
    const near = () => setNear(true);
    const press = () => setPressing(true);
    place?.addEventListener('focusin', near);
    place?.addEventListener('focusout', left);
    place?.addEventListener('pointerdown', press);
    // What is stored may be written another way. That alone is not a change.
    shown.current = serialize(v.state.doc);
    draw((n) => n + 1);
    latest.current.onReady?.(v);
    return () => {
      place?.removeEventListener('focusin', near);
      place?.removeEventListener('focusout', left);
      place?.removeEventListener('pointerdown', press);
      view.current = null;
      v.destroy();
      if (busy.current) latest.current.onUploading?.(0);
    };
  }, []);

  // The one editor moves between the page and the full window, with its undo history.
  useLayoutEffect(() => {
    const v = view.current;
    if (!v || place) return;
    mount.current?.append(v.dom);
    if (full) dialog.current?.showModal();
    if (full || near) v.focus();
  }, [full]);

  useLayoutEffect(() => {
    const { typed } = latest.current;
    const v = view.current;
    if (!v || typed === undefined) return;
    v.focus();
    retype(v, typed);
  }, []);

  const latestNames = useRef('[]');
  const first = useRef(true);
  // Before anything else can be typed, so an older value never replaces a newer text.
  useLayoutEffect(() => {
    const v = view.current;
    if (first.current) {
      first.current = false;
      return;
    }
    if (!v || value === given.current) return;
    const show = () => {
      if (v.isDestroyed || latest.current.value !== value) return;
      shown.current = given.current = value;
      if (value !== serialize(v.state.doc)) showValue(v, value);
    };
    // A letter that is being put together would be lost. Until then this goes on from what it shows.
    if (!v.composing) return show();
    const later = () => setTimeout(show);
    v.dom.addEventListener('compositionend', later, { once: true });
    return () => v.dom.removeEventListener('compositionend', later);
  }, [value]);
  const names = JSON.stringify(props.writers ?? []);
  useEffect(() => {
    if (view.current && (names !== '[]' || latestNames.current !== '[]')) showWriters(view.current, latest.current.writers ?? []);
    latestNames.current = names;
  }, [names]);
  // Attributes and whether it can be edited come from the props.
  useEffect(() => view.current?.setProps({}), [label, readOnly, props.required, props.invalid, props.describedBy, props.placeholder]);

  useEffect(() => {
    if (view.current) hold(view.current, !!panel || finding);
  }, [panel, finding]);
  // Always, not only while pressing: a quick tap is over before an effect of it would run.
  useEffect(() => {
    const up = () => setPressing(false);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
    return () => {
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
    };
  }, []);
  useEffect(() => {
    try {
      if (full) localStorage.setItem(THEME, theme);
    } catch {
      // Not remembered, then.
    }
  }, [theme]);

  const v = view.current;
  const state = v?.state;
  const words = state ? wordsIn(state.doc) : 0;
  const editing = !!v && !!state && !readOnly;
  const selection = state?.selection;
  const idle = editing && near && !panel && !finding && !pressing && !slash(state);
  const onFigure = !!selection && selectedFigure(selection);
  const onText = (selection instanceof TextSelection || selection instanceof AllSelection) && !selection.empty && !selection.$from.parent.type.spec.code;
  const onLink = !!state && selection instanceof TextSelection && selection.empty && !!linkRange(state).link;
  const count = busy.current;
  const mode_ = full ? 'full' : mode === 'full' ? 'field' : mode;

  const stats = (
    <span class="rt-stats">
      {words.toLocaleString()} {words === 1 ? t('richtext.RichText.word') : t('richtext.RichText.words')}
      {words > 0 && t('richtext.RichText.min_read', { words: minutesToRead(words) })}
    </span>
  );
  const findBar = v && state && finding && (
    <FindBar view={v} state={state} close={() => {
      setFinding(false);
      closeFind(v);
    }} />
  );
  const toolbar = editing && (
    <div class="rt-top">
      <Toolbar view={v} state={state} blocks={blocks} onUndo={props.onUndo} onAi={ai} onLink={() => openLink(onFigure ? selection.from : null)}
        onFind={full ? undefined : () => setFinding(true)} onExpand={full ? undefined : () => setFull(true)} />
    </div>
  );
  const text = !place && (
    <div ref={mount} class="rt-sheet" onPointerDown={() => setPressing(true)} />
  );
  const extras = (
    <>
      <p class="rt-notice" role="status">
        {count > 0 ? t('richtext.RichText.uploading', { value: count === 1 ? t('richtext.RichText.a_file') : t('richtext.RichText.files', { count }) }) : notice}
        {!count && notice && <button type="button" class="rt-tool" aria-label={t('richtext.RichText.dismiss_message')} onClick={() => setNotice('')}>×</button>}
      </p>
      <input ref={file} type="file" accept="image/*" multiple hidden tabIndex={-1} aria-hidden="true" onChange={(e) => {
        const files = [...(e.currentTarget.files ?? [])];
        e.currentTarget.value = '';
        if (v && uploads.current && files.length) addFiles(v, files, uploads.current);
        v?.focus();
      }} />
      {editing && panel?.kind === 'link' && <LinkForm view={v} pos={panel.pos} pickLink={pickLink} close={() => setPanel(null)} />}
      {editing && panel?.kind === 'button' && <LinkForm button view={v} pos={null} pickLink={pickLink} close={() => setPanel(null)} />}
      {editing && panel?.kind === 'embed' && <EmbedForm view={v} close={() => setPanel(null)} />}
      {idle && onFigure && <FigureBar view={v} state={state} editLink={openLink} replace={replace} pictures={props.pickMedia ? () => void pictures() : null} />}
      {idle && !onFigure && !onText && !onLink && (partAt(state) ? <PartBar view={v} state={state} editLink={openLink} /> : <TableBar view={v} state={state} />)}
      {idle && onLink && <LinkCard view={v} state={state} edit={() => openLink()} />}
      {idle && onText && mode_ !== 'field' && (
        <Float at={atSelection(v)} class="rt-tools" side={window.matchMedia?.('(pointer: coarse)').matches ? 'bottom' : 'top'}>
          <Toolbar floating view={v} state={state} blocks={blocks} onAi={ai} onLink={() => openLink()} />
        </Float>
      )}
      {editing && near && <SlashMenu view={v} state={state} id={slashId} blocks={blocks} />}
    </>
  );
  const around = {
    onFocusCapture: () => setNear(true),
    onFocusOut: left,
    onKeyDown: (e: KeyboardEvent) => {
      // Shortcuts in here are about this text, never about the page around it.
      e.stopPropagation();
      if (!e.defaultPrevented && !v?.dom.contains(e.target as Node)) {
        if (latestShortcuts.current(e)) e.preventDefault();
        else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'z' && !(e.target instanceof HTMLInputElement)) {
          e.preventDefault();
          v?.someProp('handleKeyDown', (f) => f(v, e));
        }
      }
    },
  };

  if (full) {
    return (
      <dialog {...around} ref={(el) => {
        dialog.current = el;
        root.current = el;
      }} class="rt rt--full" data-theme={theme} aria-label={t('richtext.RichText.writing', { label })} onCancel={(e) => {
        // The file dialog reports its own cancel here too.
        if (e.target !== e.currentTarget) return;
        e.preventDefault();
        leaveFull();
      }}>
        <header>
          <strong>{label}</strong>
          {stats}
          <Tool label={t('richtext.RichText.find_in_text')} icon="find" keys="Mod-f" onClick={() => setFinding(true)} />
          <Tool label={theme === 'dark' ? t('richtext.RichText.use_light_colors') : t('richtext.RichText.use_dark_colors')} icon={theme === 'dark' ? 'sun' : 'moon'} onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')} />
          <Button variant="primary" onClick={leaveFull}>{t('richtext.RichText.done')}</Button>
        </header>
        {toolbar}
        {findBar}
        <div class="rt-scroll">{text}</div>
        {extras}
      </dialog>
    );
  }
  return (
    <div {...around} ref={(el) => void (root.current = el)} class={`rt rt--${mode_}${readOnly ? ' is-fixed' : ''}${props.invalid ? ' is-invalid' : ''}`}>
      {mode_ === 'field' && toolbar}
      {findBar}
      {text}
      {mode_ === 'field' && <div class="rt-foot">{stats}</div>}
      {extras}
    </div>
  );
}
