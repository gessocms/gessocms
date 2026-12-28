import { t } from '../words';

/**
 * Page renderer that runs inside the sandboxed canvas document.
 *
 * It draws the tags `gesso-render` publishes (crates/gesso-render/src/html.rs) under the same
 * stylesheet, so layout, colours and type match the published page. Anything only the editor
 * needs is a marker attribute, styled in frame.ts, that never changes a visible element's box.
 *
 * Must stay self-contained: the parent injects this via Function.prototype.toString, so it
 * cannot close over imports. The helpers are passed in so the tested functions are the ones
 * that ship.
 */
export function bootCanvas(
  publishedUrl: (value: unknown, img?: boolean) => string,
  cssOk: (k: unknown, v: unknown) => boolean,
  embedOf: (value: unknown) => { provider: string; title: string } | null,
  richNodes: typeof import('./rich').richNodes,
  rules: typeof import('./rich').RULES,
  blocks: RegExp,
  sourceName: (raw: string) => string,
  /** What people call each kind of block. */
  names: Record<string, string>,
  /** The icons that are marks of other sites. */
  sites: string[],
  /** What stands around the element of a block in each state, in the order a published page has them. */
  STATES: [id: string, before: string, after: string][],
): void {
  // They are written beside this script, in frame.ts.
  const byId = (id: string) => document.getElementById(id)!;
  const page = byId('page');
  const hover = byId('hover');
  const sel = byId('sel');
  const selLabel = byId('sel-label');
  const tip = byId('tip');
  const lock = byId('lock');
  const plug = byId('plug');

  let tree: CanvasNode | null = null;
  let site: Site | null = null;
  /** What the bindings show, and why some of them show nothing. */
  let bound: { nodes: Fields; problems: Fields; pager: Fields | null; drafts?: unknown; names?: unknown; drawn?: Fields } = { nodes: {}, problems: {}, pager: null };
  /** What the lists of a section came to: one of them is not to be seen while it is empty, or shows something. */
  let hides = false;
  let fills = false;
  /** Bound nodes that this item leaves out. One that is selected is shown as a placeholder. */
  let veiled = new Set<string>();
  let reveal = '';
  /** Lists without items that show their text for that, and the blocks in them. */
  let closed = new Set<string>();
  /** Some text folds out. It is open while it, or something in it, is selected. */
  let folds = false;
  let selId: string | null = null;
  let hovered: Element | null = null;
  let locked: Element | null = null;
  /** The copy of a list item that was clicked, so the outline stays where the pointer is. */
  let picked: Element | null = null;
  /** Selected in the editor and to be kept in view while images load, until somebody scrolls or clicks. */
  let follow = false;
  let marks: string[] = [];
  /** The words carry marks of what came and went. */
  let dyed = false;
  let direct = false;
  let preview = false;
  /** The page is shown in dark mode. */
  let dark = false;
  /** What the blocks need there, or on a page that is read in the other direction. */
  let night: Fields = {};
  /** The selected block is shown as in this state. */
  let forced = '';
  let editable = false;
  let editing: {
    el: HTMLElement; id: string; start: string; sent: string; rich: boolean;
    /** The text as the editor keeps it, which may be written another way than it is typed. */
    stored: string;
    writer: Writing | null;
  } | null = null;
  /** The writing editor, for formatted text. It comes with the first one that is picked. */
  let writers: Promise<typeof import('../richtext/inPlace').write | null> | null = null;
  /** The tools for whole blocks. They come once somebody may change the page. */
  let hands: import('./stage').Hands | null = null;
  let reached = false;
  /** This person may change the design, so any block may go anywhere. */
  let design = false;
  let ai = false;
  /** What stands around the page and this person may change somewhere else. */
  let opens: unknown[] = [];
  /** To be written in as soon as it is on the page. */
  let next: { id: string; sample: boolean } | null = null;
  /** Edits sent, and how many of them the page on screen has seen. The same for selections. */
  let sent = 0;
  let picks = 0;
  let heard = 0;
  let echo = false;
  let last = { at: 0, way: 0, size: 0, text: '' };
  const waiting = new Map<number, (answer: Fields) => void>();
  let linkR: Range | 1 | null = null;

  type Fields = Record<string, unknown>;
  type Writing = import('../richtext/inPlace').Writing;
  type CanvasNode = {
    id: string;
    kind: string;
    props: Fields;
    style: Fields;
    binding: Fields | null;
    content: string;
    children: CanvasNode[];
  };
  /** `html` is the site header or footer as published, one element. */
  type Region = { region: string; node: CanvasNode | null; html: string; nodes: Fields; drawn: Fields };
  type Site = {
    root: Fields | null;
    before: Region[];
    after: Region[];
    extras: Fields | null;
  };
  /** Where a node is drawn: in a list, with which values, or in which part of the site. */
  type At = import('../richtext/inPlace').Place['at'];
  type Place = { inList: boolean; values: Fields; region: string; drawn: Fields; like?: () => CanvasNode[] };
  /** One element of the published page. */
  type View = {
    key: string;
    kind: string;
    tag: string;
    attrs: Record<string, string>;
    style: [string, string][];
    text: string;
    /** `rich` is cleaned like published rich text. `raw` is HTML the server wrote. */
    as: 'text' | 'rich' | 'raw';
    /** What to say when the element takes no space, or '' to leave it alone. */
    hollow: string;
    /** Its children stand side by side. */
    columns?: boolean;
    children: View[];
  };

  const REGIONS: Record<string, [string, string]> = {
    header: [t('canvas.runtime.site_header'), t('canvas.runtime.edit_the_header')],
    nav: [t('canvas.runtime.site_menu'), t('canvas.runtime.edit_the_menu')],
    footer: [t('canvas.runtime.site_footer'), t('canvas.runtime.edit_the_footer')],
    'site-header': [t('canvas.runtime.site_header'), t('canvas.runtime.edit_the_menu')],
    'site-footer': [t('canvas.runtime.site_footer'), t('canvas.runtime.edit_the_menu_and_the_footer')],
    extension: [t('canvas.runtime.added_by_a_plugin'), t('canvas.runtime.edit_in_plugins')],
  };
  /** Styles of the theme, the header and the plugins. A published page has them before those of text and lists. */
  const extras = new CSSStyleSheet();
  const after = new CSSStyleSheet();
  after.replaceSync((document.querySelector('style')?.textContent ?? '').replace(/^.*?(?=:where\(\.gesso)/s, ''));
  /** How blocks look while they are pointed at or focused, in the order of a published page. */
  const stateful = new CSSStyleSheet();
  let states: string[] = [];
  /** Where the blocks come from that move into place. */
  let moves: Record<string, string[]> = {};
  document.adoptedStyleSheets = [extras, after, stateful];
  const narrow = matchMedia('(max-width:768px)');
  const phone = matchMedia('(max-width:480px)');

  const str = (v: unknown): string => (typeof v === 'string' ? v : '');
  const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
  const rec = (v: unknown): Fields | null => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : null);

  function readNode(raw: unknown): CanvasNode | null {
    const n = rec(raw);
    if (!n || typeof n.id !== 'string' || !n.id || typeof n.kind !== 'string') return null;
    return {
      id: n.id,
      kind: n.kind,
      props: rec(n.props) ?? {},
      style: rec(n.style) ?? {},
      binding: rec(n.binding),
      content: str(n.content),
      children: readAll(n.children, readNode),
    };
  }

  /** `node` with what is new at one place in it. `own` leaves the children there as they are. */
  function put(node: CanvasNode, at: number[], raw: unknown, own: boolean): CanvasNode {
    const [first, ...rest] = at;
    if (first !== undefined) return { ...node, children: node.children.map((child, i) => (i === first ? put(child, rest, raw, own) : child)) };
    const now = readNode(raw) ?? node;
    return own ? { ...now, children: node.children } : now;
  }

  function readAll<T>(raw: unknown, read: (v: unknown) => T | null): T[] {
    return Array.isArray(raw) ? raw.map(read).filter((v): v is T & {} => v !== null) : [];
  }

  function readSite(raw: unknown): Site | null {
    const s = rec(raw);
    if (!s) return null;
    const region = (v: unknown): Region | null => {
      const r = rec(v);
      const node = r && readNode(r.node);
      const html = str(r?.html);
      return node || html ? { region: str(r?.region), node, html, nodes: rec(r?.nodes) ?? {}, drawn: rec(r?.drawn) ?? {} } : null;
    };
    return {
      root: rec(s.root),
      before: readAll(s.before, region),
      after: readAll(s.after, region),
      extras: rec(s.extras),
    };
  }

  /** Declarations in cascade order: by name within a width, wider widths first, as published. */
  function styleOf(node: CanvasNode, lines = false): [string, string][] {
    const all: Fields = { ...(lines && { 'white-space': 'pre-line' }), ...node.style };
    for (const [key, max] of [['padding', 256], ['gap', 128]] as const) {
      const n = num(node.props[key]);
      if (n !== null && n >= 0 && n <= max && !(key in all)) all[key] = n + 'px';
    }
    Object.assign(all, night[node.id]);
    const keys = Object.keys(all).sort();
    const modes = dark ? ['', 'dark:'] : [''];
    const widths = ['', ...(narrow.matches ? ['tablet:'] : []), ...(phone.matches ? ['mobile:'] : [])];
    return ['', ...(forced && node.id === selId ? [forced + ':'] : [])].flatMap((state) => modes.flatMap((mode) => widths.flatMap((width) => {
      const at = width + mode + state;
      return keys
        .filter((k) => k.startsWith(at) && !k.includes(':', at.length) && cssOk(k, all[k]))
        .map((k): [string, string] => [k.slice(at.length), str(all[k]).trim()]);
    })));
  }

  function el(key: string, tag: string, more: Partial<View> = {}): View {
    return { key, tag, kind: '', attrs: {}, style: [], text: '', as: 'text', hollow: '', children: [], ...more };
  }

  /** A box the editor needs and the published page does not have, so it takes no part in layout. */
  function group(key: string, children: View[], attrs: Record<string, string> = {}): View {
    return el(key, 'div', { style: [['display', 'contents']], children, attrs });
  }

  const called = ({ kind, props }: CanvasNode): string => names[str(props.shows) || kind] ?? kind;

  /** Stands in for something that publishes as nothing. Never shown in a preview. */
  function missing(v: View, why: string): View | null {
    return preview ? null : { ...v, tag: 'div', attrs: { ...v.attrs, 'data-empty': why } };
  }

  /** An embed, in a block or in rich text. A card stands for what plays on the published page. */
  function frame(embed: { provider: string; title: string }, title: string): Partial<View> {
    return {
      attrs: { class: 'gesso-embed', 'data-provider': embed.provider },
      children: [
        el('card', 'div', {
          attrs: { 'data-card': '' },
          children: [
            el('b', 'b', { text: title || embed.title }),
            el('s', 'span', { text: t('canvas.runtime.shown_on_the_published_page') }),
          ],
        }),
      ],
    };
  }

  const within = (node: CanvasNode, id: string): boolean => node.id === id || node.children.some((c) => within(c, id));

  /** Made to stay away from visitors until somebody has written in it: `waits` in gesso-server's render. */
  function waits({ kind, props, binding, content, children }: CanvasNode): boolean {
    const has =
      /^(image|audio)$/.test(kind) ? str(props.src)
      // The mark of another site is there to lead to it.
      : kind === 'icon' ? (sites.includes(str(props.icon)) ? str(props.href) : str(props.icon))
      : (kind === 'button' && str(props.label)) || str(props.text) || content;
    return props.optional === true && !binding && (kind === 'accordion' || !children.length) && !has.replace(/<\/?p>|<br>|&nbsp;/g, '').trim();
  }

  /** Nothing in it for visitors yet: it waits itself, or holds what waits and nothing else to see. */
  function vacant(node: CanvasNode): boolean {
    const bare = (n: CanvasNode): boolean =>
      waits(n) || (!/^(heading|text|image|button|link|embed|collection-list|video|form|logo|menu|code|audio|breadcrumbs|contents|search|modes|languages|addon)$/.test(n.kind) && !(n.kind === 'icon' && str(n.props.href)) && !n.binding && !str(n.props.text) && !n.content && n.children.every(bare));
    const any = (n: CanvasNode): boolean => waits(n) || n.children.some(any);
    return any(node) && bare(node);
  }

  /** The words of a block without their formatting. */
  function plain({ props, content }: CanvasNode): string {
    const holder = document.createElement('template');
    const said = str(props.label) || str(props.text) || content;
    holder.innerHTML = said;
    return (props.rich === true ? holder.content.textContent! : said).replace(/\s+/g, ' ').trim();
  }

  /** A list without items reads as published. Its blocks come back when it, or one of them, is selected. */
  function shut(node: CanvasNode): void {
    closed.add(node.id);
    veiled.add(node.id);
    node.children.forEach(shut);
  }

  function draw(node: CanvasNode, place: Place, seen: Set<string>): View | null {
    const { kind, props, binding } = node;
    if ((preview || place.region) && vacant(node)) return null;
    const v = el(node.id, 'div', { kind, columns: inColumns(node.style) });
    const classes = str(props.classes).replace(/[^\w -]/g, '').replace(/[^ ]+/g, 'c-$&').trim();
    if (classes) v.attrs.class = classes;
    const worn = { ...node.style, ...(night[node.id] as Fields) };
    for (const key in worn) {
      // The rest of its look is on the element itself, which outweighs a stylesheet.
      const [, at, mode, state, prop] = /^(tablet:|mobile:)?(dark:)?([a-z-]+):(.+)$/.exec(key) ?? [];
      const nr = STATES.findIndex(([id]) => id === state);
      if (nr < 0 || (mode && !dark) || !cssOk(key, worn[key])) continue;
      v.attrs['data-state'] = node.id;
      const width = ['', 'tablet:', 'mobile:'].indexOf(at ?? '');
      const own = `[data-state="${CSS.escape(node.id)}"]`;
      const css = prop + ':' + str(worn[key]);
      const rule = state !== 'enter' ? `${STATES[nr][1]}${own}${STATES[nr][2]}{${css}!important}`
        // Blocks move into place only in a preview, not while somebody works on them.
        : preview ? `@media(prefers-reduced-motion:no-preference){${own}{animation:enter-${node.id} linear both;animation-timeline:view();animation-range:entry 0% entry min(100%,240px)}}` : '';
      if (state === 'enter') moves[node.id] = [...(moves[node.id] ?? []), css];
      const place = (nr * 2 + (mode ? 1 : 0)) * 3 + width;
      states[place] = (states[place] ?? '') + (at ? `@media(max-width:${width > 1 ? 480 : 768}px){${rule}}` : rule);
    }
    const isList = kind === 'collection-list';
    const parts = rec(binding?.props) ?? {};
    const field = str(binding?.field);
    /** What the binding gives this copy of the node. Null without a binding, or an item to read. */
    const shown = binding && !isList ? rec(place.values[node.id]) : null;
    const main = str(kind === 'image' ? parts.src : parts.label) || field;
    const problem = place.region ? '' : str(bound.problems[node.id]);
    if (shown?.hidden === true) {
      veiled.add(node.id);
      if (preview || place.region || seen.has(node.id) || (!problem && reveal !== node.id)) return null;
    }
    if (!place.region) {
      // The first copy of a list item stands for the block. Later ones point to it.
      v.attrs[seen.has(node.id) ? 'data-copy' : 'data-node-id'] = node.id;
      seen.add(node.id);
    }
    const name = main || str(parts.href) || str(binding?.href) || str(parts.alt);
    if (shown?.hidden === true) return missing(v, problem || t('canvas.runtime.no_here_so_visitors_do', { name: sourceName(name) }));

    if (kind === 'part') {
      // Its blocks are edited in the part, so a click on them picks the part.
      v.style = [['display', 'contents']];
      v.children = node.children.flatMap((c) => draw(c, { ...place, region: place.region || 'part' }, seen) ?? []);
      return v.children.length ? v : missing({ ...v, style: [] }, t('canvas.runtime.this_shared_part_has_nothing'));
    }
    if (kind === 'image') {
      const image = rec(shown?.image);
      const src = publishedUrl(shown ? image?.src : props.src, true);
      v.style = styleOf(node);
      if (!src && !main && !problem) v.attrs['data-choose'] = '';
      if (!src) return main && preview ? null : missing(v, problem || (main ? `{${sourceName(main)}}` : t('canvas.runtime.choose_an_image')));
      v.tag = 'img';
      v.attrs.src = src;
      v.attrs.alt = str(shown ? image?.alt : props.alt);
      for (const side of ['width', 'height']) if (num(image?.[side])) v.attrs[side] = image![side] + '';
      return v;
    }
    if (kind === 'embed') {
      const href = shown?.href ?? props.href;
      // What an owner let in from another service.
      const embed = /^code/.test(href as string) ? { provider: '', title: '' } : embedOf(href);
      v.style = styleOf(node);
      if (!embed) return missing(v, problem || t('canvas.runtime.add_the_address', { kind: called(node) }));
      const { attrs, children } = frame(embed, str(shown?.text) || str(props.text));
      return { ...v, attrs: { ...v.attrs, ...attrs, class: `${classes} gesso-embed`.trim() }, children: children! };
    }
    if (/^(icon|video|form|logo|menu|code|audio|breadcrumbs|contents|search|modes|languages|addon)$/.test(kind)) {
      const own = drawHtml(node.id, str(place.drawn[node.id]));
      v.style = styleOf(node);
      if (!own) {
        // It was chosen, and its HTML is on the way or the file is gone.
        const set = kind === 'logo' || str(props.icon ?? props.src ?? props.form);
        const asks: Record<string, string> = {
          icon: t('canvas.runtime.choose_an_icon'),
          video: t('canvas.runtime.choose_a_video'),
          form: t('canvas.runtime.choose_a_form'),
          menu: t('canvas.runtime.the_menu_has_no_links'),
          audio: t('canvas.runtime.choose_a_recording'),
          code: t('canvas.runtime.paste_your_code'),
          modes: t('canvas.runtime.visitors_cannot_choose_between_light'),
        };
        return missing(v, (!set && asks[kind]) || called(node));
      }
      // Without its buttons a click picks the block instead of playing it.
      delete own.attrs.controls;
      return { ...own, kind, attrs: { ...own.attrs, ...v.attrs, class: own.attrs.class }, style: v.style };
    }
    if (kind === 'divider') return { ...v, tag: 'hr', style: styleOf(node), attrs: { ...v.attrs, class: `${classes} gesso-line`.trim() } };
    if (isList) {
      const list = rec(place.values[node.id]);
      if (place.inList && !list && problem) return missing(v, problem);
      const rows = readAll(list?.rows, rec);
      const settings = rec(binding?.list);
      const empty = str(settings?.empty);
      const alone = settings?.hide_empty === true && !empty.trim();
      if (rows.length || empty.trim()) fills = true;
      else if (alone && list && (preview || place.region)) {
        hides = true;
        return null;
      }
      const quiet = !rows.length && !preview && !!list && !problem && (!!place.region || (!!empty.trim() && !within(node, reveal)));
      if (quiet && !place.region) shut(node);
      v.style = styleOf(node);
      if (rows.length || preview || quiet) {
        v.children = rows.flatMap((values, i) =>
          node.children.flatMap((c) => {
            const child = draw(c, { ...place, inList: true, values }, seen);
            if (!child) return [];
            const item = !place.region && Array.isArray(list?.items) ? str(list.items[i]) : '';
            const one = str(rec(bound.names)?.[str(binding?.collection)]);
            // Which one to open, for whoever wants to change its words.
            return [{ ...child, key: i + ':' + child.key, attrs: { ...child.attrs, ...(item && { 'data-item': item, 'data-one': one }) } }];
          }),
        );
        if (!rows.length && list && empty.trim()) v.children = [el(node.id + '-empty', 'p', { text: empty })];
        const pager = !place.region && bound.pager?.node === node.id && drawHtml('pager', str(bound.pager?.html));
        if (pager) v.children.push(pager);
        if (!place.region) v.hollow = t('canvas.runtime.add_blocks_to_show_for');
        if (alone && rows.length && !field && !preview && !place.region && Array.isArray(bound.drafts) && bound.drafts.includes(binding?.collection)) {
          v.attrs['data-draft'] = t('canvas.runtime.drafts_visitors_do_not_see');
        }
        return v;
      }
      if (!binding) v.attrs['data-note'] = t('canvas.runtime.choose_a_collection_for_this', { value: direct ? t('canvas.runtime.page_content') : t('canvas.runtime.design') });
      else if (problem) v.attrs['data-note'] = problem;
      else if (list) {
        v.attrs['data-note'] =
          (field ? t('canvas.runtime.this_item_has_nothing_in', { field: sourceName(field) }) : t('canvas.runtime.no_published_item_fits_this')) + (empty.trim() ? t('canvas.runtime.visitors_read', { empty: empty.trim() }) : alone ? t('canvas.runtime.visitors_do_not_see_this') : t('canvas.runtime.it_is_empty_on_your'));
      }
    }

    const words = !!main && !!shown && !isList;
    const rich = (words ? shown : props).rich === true;
    const at = { ...place, inList: place.inList || isList, ...(isList && { values: {} }) };
    const outer = [hides, fills];
    if (kind === 'section') hides = fills = false;
    v.children = node.children.flatMap((c, i) => {
      const like = () => [...(place.like?.() ?? []).flatMap((o) => o.children[i] ?? []), ...node.children.filter((o) => o !== c && o.kind === c.kind)];
      return draw(c, { ...at, like }, seen) ?? [];
    });
    if (kind === 'section') {
      const gone = hides && !fills;
      hides = outer[0];
      fills ||= outer[1];
      if (gone) return null;
    }
    v.style = styleOf(node, words && shown?.lines === true);
    v.as = rich ? 'rich' : 'text';
    // With no item to show, a bound block names its field instead.
    const named = !!main && !shown && !isList && !preview && !place.region;
    const own = (named && `{${sourceName(main)}}`) || str(props.text) || node.content;
    if (kind === 'heading') v.tag = 'h' + Math.min(Math.max(num(props.level) ?? 1, 1), 6);
    else if (kind === 'text') v.tag = v.children.length || rich ? 'div' : 'p';
    else if (kind === 'section') v.tag = 'section';
    else if (kind === 'button' || kind === 'link') {
      const from = str(parts.href) || str(binding?.href) || (props.href === undefined && field);
      const href = publishedUrl(shown && from ? shown.href : props.href);
      v.tag = href || kind === 'link' ? 'a' : 'button';
      if (href) v.attrs.href = href;
      else if (kind === 'button') v.attrs.type = 'button';
    }
    if (words) v.text = str(shown?.text);
    else if (kind === 'button') v.text = (!named && str(props.label)) || own || t('canvas.runtime.button');
    // Not around blocks that say it, as on a card of a page that was brought here.
    else if (kind === 'link' && (props.label !== '' || !v.children.length)) v.text = own || str(props.href);
    else v.text = own;
    const awaited = waits(node);
    if (awaited) {
      // As tall as it will be, with what stands in the same place next to it as an example.
      // Another one next to it may wait for its words as well.
      const like = place.like?.().find((o) => !waits(o) && plain(o));
      const words = like ? plain(like) : '';
      v.text = '';
      v.attrs['data-ghost'] = words ? t('canvas.runtime.like_words', { words: words.length > 40 ? words.slice(0, 40) + '…' : words }) : t('canvas.runtime.write_here');
    }
    // A tag that changes while somebody types, as when they make a word bold, would replace the element.
    if (editing?.id === node.id && !place.region) v.tag = editing.el.tagName.toLowerCase();
    const textual = /^(heading|text|button|link)$/.test(kind);
    const long = rich && blocks.test(v.text);
    const look = str(props.look).replace(/[^\w-]/g, '');
    if (kind === 'accordion') {
      folds = true;
      const { 'data-state': _, class: __, ...head } = v.attrs;
      if (look) head.class = 't-' + look;
      if (!place.region && !head['data-copy']) head['data-text'] = '';
      v.tag = 'details';
      v.attrs.class = ('gesso-fold ' + classes).trim();
      if (props.open === true || (!preview && !place.region && !!selId && within(node, selId))) v.attrs.open = '';
      v.children.unshift(el('#', 'summary', { attrs: head, text: v.text }));
      v.text = '';
      return v;
    }
    if (/^(list|quote|table|tabs)$/.test(kind)) return shaped(v, node, classes);
    const all = (long ? 'gesso-rich ' : v.tag === 'button' ? 'gesso-button ' : '') + (look && (kind === 'button' ? 'b-' : 't-') + look + ' ') + classes;
    if (all) v.attrs.class = all.trim();
    // The title of an item can lead to its page.
    const to = kind === 'heading' && !rich ? publishedUrl(shown?.href) : '';
    const free = textual && !main && !to && !v.children.length && !place.region && !v.attrs['data-copy'];
    if (free) v.attrs['data-text'] = kind === 'text' && rich ? 'rich' : '';
    if (main && !place.region) v.attrs['data-bound'] = '';
    if (!v.children.length && !v.text && !words && !awaited) v.hollow = t('canvas.runtime.empty', { kind: called(node) });
    const day = str(shown?.datetime);
    if (v.text && (day || to || v.children.length)) {
      let run = day
        ? el('#', 'time', { attrs: { datetime: day }, text: v.text, as: v.as })
        : el('#', 'span', { style: [['display', 'contents']], text: v.text, as: v.as });
      if (to) run = el('to', 'a', { attrs: { href: to }, style: [['color', 'inherit'], ['text-decoration', 'inherit']], ...(day ? { children: [run] } : { text: v.text, as: v.as }) });
      v.children = [run, ...v.children];
      v.text = '';
    }
    return v;
  }

  /** A list, a quote, a table or tabs, whose children get a tag from it: `give_places` in gesso-server's render. */
  function shaped(v: View, { id, kind, props, children }: CanvasNode, classes: string): View {
    const of = (nodes: CanvasNode[], child: View) => nodes.find((n) => n.id === child.key);
    // Words become the part themselves, anything else stands inside it.
    const part = (tag: string, child: View, own: boolean, attrs = {}) =>
      own ? { ...child, tag, attrs: { ...child.attrs, ...attrs } } : el('in-' + child.key, tag, { attrs, children: [child] });
    const words = (child: View) => child.kind === 'text';
    let name = kind;
    if (kind === 'list') {
      const { marks } = props;
      v.tag = marks === 'numbers' ? 'ol' : 'ul';
      name += marks === 'ticks' ? ' gesso-ticks' : marks === 'none' ? ' gesso-bare' : '';
      v.children = v.children.map((c) => part('li', c, words(c)));
    } else if (kind === 'quote') {
      v.tag = 'figure';
      v.children = v.children.map((c, i, all) => (!i ? part('blockquote', c, words(c)) : i < all.length - 1 ? c : part('figcaption', c, words(c))));
    } else if (kind === 'table') {
      name = 'sheet';
      const rows = v.children.map((c, y) => {
        const from = of(children, c);
        const own = /^(container|columns|gallery|spacer|button-group|social-links)$/.test(c.kind);
        const row = part('tr', c, own);
        row.columns = true;
        row.children = row.children.map((cell, x) => {
          const top = !y && props.head === true;
          const head = top || (!x && props.side === true);
          return part(head ? 'th' : 'td', cell, words(cell) && !of(own ? from!.children : children, cell)?.binding, head ? { scope: top ? 'col' : 'row' } : {});
        });
        return row;
      });
      const table = el(id + '-table', 'table', { children: [el(id + '-rows', 'tbody', { children: rows })] });
      if (v.text) table.children.unshift(el(id + '-title', 'caption', { text: v.text }));
      v.children = [table];
      v.text = '';
    } else {
      const folds = v.children.filter((c) => c.kind === 'accordion');
      const open = (test: (n: CanvasNode) => boolean) => folds.find((c) => test(of(children, c)!));
      const first = (selId && !preview && open((n) => within(n, selId!))) || open((n) => n.props.open === true) || folds[0];
      for (const fold of folds) {
        delete fold.attrs.open;
        if (fold === first) fold.attrs.open = '';
        if (preview) fold.attrs.name = id;
      }
    }
    v.attrs.class = `gesso-${name} ${classes}`.trim();
    if (!v.children.length) v.hollow = t('canvas.runtime.empty', { kind: names[kind] });
    return v;
  }

  /** One block, which may come from a shared part. */
  const only = (nodes: CanvasNode[]): boolean => nodes.length === 1 && (nodes[0].kind !== 'part' || only(nodes[0].children));

  function drawPage(root: CanvasNode): View | null {
    const seen = new Set<string>();
    const pass = () => draw(root, { inList: false, values: bound.nodes, region: '', drawn: bound.drawn ?? {} }, seen);
    veiled = new Set();
    closed = new Set();
    reveal = '';
    let v = pass();
    if (selId && (closed.has(selId) || (veiled.has(selId) && !seen.has(selId)))) {
      reveal = selId;
      seen.clear();
      v = pass();
    }
    // A page around one block is stored, and published, as that block alone unless it has a style.
    if (v && root.kind === 'page' && !Object.keys(root.style).length && only(root.children) && root.children[0].kind !== 'page') {
      v.style = [['display', 'contents']];
    }
    return v;
  }

  /** Our own element for HTML from the server, so that the styles of the site find it where they expect it. */
  function drawHtml(key: string, html: string): View | null {
    const holder = document.createElement('template');
    holder.innerHTML = html;
    const top = holder.content.firstElementChild;
    return top && { ...el(key, top.localName, { attrs: Object.fromEntries(Array.from(top.attributes, (a) => [a.name, a.value])) }), text: top.innerHTML, as: 'raw' };
  }

  function drawRegion({ region, node, html, nodes, drawn }: Region): View[] {
    const v = node ? draw(node, { inList: false, values: nodes, region, drawn }, new Set()) : drawHtml(region, html);
    // The blocks of a shared part have its id in front of their own.
    const part = node?.id.split('.')[1] ? node.id.split('.')[0] : '';
    return v ? [{ ...v, key: 'site-' + v.key, attrs: { ...v.attrs, 'data-region': region, ...(part && { 'data-part': part }) } }] : [];
  }

  function drawExtra(key: string): View[] {
    const text = str(site?.extras?.[key]);
    return text ? [{ ...group(key, [], { 'data-region': 'extension' }), text, as: 'raw' }] : [];
  }

  /** Whether the children of a node stand side by side on a wide screen. */
  function inColumns(style: Fields): boolean {
    const is = (prop: string) => str(style[prop] ?? style[prop.replace(/-(\w)/g, (_, c: string) => c.toUpperCase())]).trim().toLowerCase();
    const display = is('display');
    if (display === 'flex') return !is('flex-direction').startsWith('column');
    return display === 'grid' && !['', '1fr', 'none'].includes(is('grid-template-columns'));
  }

  /** Put plugin output under the first heading, or under the outermost row around it: `heading_place` in gesso-render. */
  function belowHeading(views: View[], extra: View[]): boolean {
    for (const [i, v] of views.entries()) {
      if (v.kind === 'collection-list' || (v.kind !== 'heading' && !belowHeading(v.children, v.columns ? [] : extra))) continue;
      if (v.kind === 'heading' || v.columns) views.splice(i + 1, 0, ...extra);
      return true;
    }
    return false;
  }

  function render(): void {
    states = [];
    moves = {};
    folds = false;
    const body = tree ? drawPage(tree) : null;
    // Plugin output stands around and in the page, not around the site.
    const own = body ? [body] : [];
    belowHeading(own, drawExtra('afterHeading'));
    const root = group('root', [
      ...(site?.before.flatMap(drawRegion) ?? []),
      ...(body ? [...drawExtra('start'), ...own, ...drawExtra('end')] : []),
      ...(site?.after.flatMap(drawRegion) ?? []),
    ]);
    if (site?.root) root.style = Object.entries(site.root).map(([k, v]) => [k, str(v)]);
    stateful.replaceSync(states.join('') + (preview ? Object.entries(moves).map(([id, css]) => `@keyframes enter-${id}{from{${css.join(';')}}}`).join('') : ''));
    morph(page, [root]);
    if (editing && !editing.el.isConnected) done();
    paintMarks();
    twins();
    hands?.changed();
    settle();
    if (next && editable && find(next.id)) begin(next.id, next.sample);
  }

  /** Point out the other items of a list that change with the selected block. */
  function twins(): void {
    page.querySelectorAll('[data-twin]').forEach((el) => el.removeAttribute('data-twin'));
    if (!selId || preview) return;
    const id = CSS.escape(selId);
    const at = selected();
    page.querySelectorAll(`[data-copy="${id}"],[data-node-id="${id}"]`).forEach((el) => {
      if (whole(el) !== at) el.setAttribute('data-twin', '');
    });
  }

  const drawn = new WeakMap<Element, { view: View; sig: string }>();

  function update(node: HTMLElement, v: View): void {
    const old = drawn.get(node);
    const { children, ...own } = v;
    // Text being typed is left alone. It is compared, and drawn as it was stored, once that is over.
    const typed = editing?.el === node;
    if (typed) take(v.text), (own.text = '');
    // The writing editor has classes of its own on its text.
    const kept = (k: string) => k === 'class' && typed && !!editing?.writer;
    const sig = JSON.stringify(own);
    drawn.set(node, { view: v, sig });
    if (old?.sig === sig) return;
    for (const k in old?.view.attrs) if (!(k in v.attrs) && !kept(k)) node.removeAttribute(k);
    for (const k in v.attrs) if (node.getAttribute(k) !== v.attrs[k] && !kept(k)) node.setAttribute(k, v.attrs[k]);
    if (old && old.view.attrs.src !== v.attrs.src) {
      for (const side of ['width', 'height']) if (!(side in v.attrs)) node.removeAttribute(side);
    }
    node.style.cssText = '';
    for (const [k, x] of v.style) node.style.setProperty(k, x);
    if (children.length || typed) return;
    if (v.as === 'raw') node.innerHTML = v.text;
    else if (v.as === 'rich') fillRich(node, v.text);
    else node.textContent = v.text;
    if (dyed) dye(node);
  }

  /** Turn the marks around words that came and went into elements. See versions/dye.ts. */
  function dye(node: HTMLElement): void {
    const walk = document.createTreeWalker(node, 4);
    const texts: Text[] = [];
    while (walk.nextNode()) if (/[\uE000\uE001]/.test((walk.currentNode as Text).data)) texts.push(walk.currentNode as Text);
    for (const text of texts) {
      const parts = document.createDocumentFragment();
      text.data.split(/([\uE000\uE001][^\uE002]*\uE002)/).forEach((words, i) => {
        if (!(i % 2)) return parts.append(words);
        const mark = document.createElement(words[0] === '\uE000' ? 'ins' : 'del');
        mark.setAttribute('data-dye', '');
        mark.textContent = words.slice(1, -1);
        parts.append(mark);
      });
      text.replaceWith(parts);
    }
  }

  function morph(parent: Element, views: View[]): void {
    const old = new Map<string, HTMLElement>();
    for (const child of Array.from(parent.children)) {
      const was = drawn.get(child)?.view;
      if (was && child instanceof HTMLElement) old.set(was.key + ' ' + was.tag, child);
    }
    // Text a node had of its own is stale once it has child blocks.
    if (views.length) for (const n of Array.from(parent.childNodes)) if (!(n instanceof Element && drawn.has(n))) n.remove();
    views.forEach((v, i) => {
      const name = v.key + ' ' + v.tag;
      const node = old.get(name) ?? document.createElement(v.tag);
      old.delete(name);
      update(node, v);
      morph(node, v.children);
      if (parent.children[i] !== node) parent.insertBefore(node, parent.children[i] ?? null);
    });
    for (const gone of old.values()) gone.remove();
  }

  /** Name what takes no space on the page, so it can still be seen and picked here. */
  function settle(): void {
    page.querySelectorAll<HTMLElement>('[data-hollow]').forEach((node) => {
      node.removeAttribute('data-hollow');
      node.removeAttribute('data-empty');
    });
    if (!preview) {
      const flat: [Element, string][] = [];
      page.querySelectorAll<HTMLElement>('[data-node-id]').forEach((node) => {
        const why = drawn.get(node)?.view.hollow;
        if (why && !node.offsetHeight && editing?.el !== node) flat.push([node, why]);
      });
      for (const [node, why] of flat) {
        node.setAttribute('data-hollow', '');
        node.setAttribute('data-empty', why);
      }
    }
    paint();
  }

  /** An entry of a list is called what it is, such as a price, and not a box. */
  function findKind(n: CanvasNode, id: string, word = ''): string | null {
    if (n.id === id) return word || called(n);
    for (const c of n.children) {
      const k = findKind(c, id, str(n.props.repeats));
      if (k) return k;
    }
    return null;
  }

  function hit(target: EventTarget | null): HTMLElement | null {
    const el = target instanceof Element ? target.closest('[data-node-id],[data-copy],[data-region]') : null;
    return el instanceof HTMLElement ? el : null;
  }

  function nodeAt(target: EventTarget | null): string | null {
    const el = hit(target);
    return el?.getAttribute('data-node-id') ?? el?.getAttribute('data-copy') ?? null;
  }

  /**
   * What a click means while somebody writes. A box says nothing by itself, so on its empty part that
   * is the entry it belongs to, such as the whole price.
   */
  function meant(target: EventTarget | null): HTMLElement | null {
    const el = hit(target);
    const id = nodeAt(el);
    const path: CanvasNode[] = [];
    const walk = (n: CanvasNode): boolean => (n.id === id || n.children.some(walk)) && path.push(n) > 0;
    if (!direct || !tree || !walk(tree) || !/^(container|columns|section)$/.test(path[0].kind)) return el;
    const entry = path.find((_, i) => str(path[i + 1]?.props.repeats))?.id;
    return (entry && el!.closest<HTMLElement>(['data-node-id', 'data-copy'].map((name) => `[${name}="${CSS.escape(entry)}"]`).join())) || el;
  }

  /** The line that opens a text stands for all of it. */
  const whole = (el: Element | null) => (el?.localName === 'summary' ? el.parentElement : el);

  function find(id: string | null): Element | null {
    return id ? page.querySelector('[data-node-id="' + CSS.escape(id) + '"]') : null;
  }

  function selected(): Element | null {
    return selId && picked?.isConnected && nodeAt(picked) === selId ? whole(picked) : find(selId);
  }

  function box(el: Element): DOMRect {
    if (getComputedStyle(el).display !== 'contents') return el.getBoundingClientRect();
    const range = document.createRange();
    range.selectNodeContents(el);
    return range.getBoundingClientRect();
  }

  /** What a frame goes around. Whoever writes sees the words in it, and nothing of the box they stand in. */
  function framed(el: Element): DOMRect {
    const r = box(el);
    if (!direct) return r;
    let [x, y, width, height] = [r.left, r.top, r.width, r.height];
    if (/^(heading|text|link)$/.test(el instanceof HTMLElement ? drawn.get(el)?.view.kind ?? '' : '') || el.localName === 'summary') {
      const range = document.createRange();
      range.selectNodeContents(el);
      const words = range.getBoundingClientRect();
      if (words.width && words.height) [x, y, width, height] = [words.left, words.top, words.width, words.height];
    }
    // Outside of it where the window has the room, so nothing of it is covered.
    const more = x > 5 && x + width < innerWidth - 5 ? 5 : 0;
    return new DOMRect(x - more, y - more, width + 2 * more, height + 2 * more);
  }

  // The overlay is fixed, so it can never widen the page it is drawn over.
  function place(over: HTMLElement, el: Element | null): void {
    over.hidden = !el;
    if (!el) return;
    const r = framed(el);
    over.style.top = r.top + 'px';
    over.style.left = r.left + 'px';
    over.style.width = r.width + 'px';
    over.style.height = r.height + 'px';
    over.classList.toggle('low', r.top < 24 * (parseFloat(byId('ui')!.style.getPropertyValue('--z')) || 1));
  }

  function paint(): void {
    if (!locked?.isConnected) locked = null;
    // One thing at a time: what stands around the page, or something on it.
    const at = locked ? null : selected();
    place(sel, at && editing?.id === selId ? editing!.el : at);
    selLabel.textContent = at && tree ? findKind(tree, selId!) ?? '' : '';
    if (!hovered?.isConnected || preview) hovered = null;
    place(hover, hovered === at ? null : hovered);
    tip.textContent = REGIONS[hovered?.getAttribute('data-region') ?? '']?.[0] ?? '';
    place(lock, locked);
    hands?.paint();
  }

  /** An embed in rich text. The caption below it has its own words. */
  function drawFrame(embed: { provider: string; title: string }): HTMLElement {
    const view = el('frame', 'div', frame(embed, ''));
    const node = document.createElement('div');
    update(node, view);
    morph(node, view.children);
    return node;
  }

  function fillRich(into: HTMLElement, html: string): void {
    into.replaceChildren(richNodes(html, { rules, blocks, publishedUrl, embedOf }, drawFrame));
  }

  function applyLink(v?: unknown): void {
    if (!editing?.rich) return;
    if (v === undefined) {
      const s = getSelection();
      const n = s?.anchorNode;
      linkR = (s && s.rangeCount && s.getRangeAt(0).cloneRange()) || 1;
      parent.postMessage({ type: 'gesso:link', href: (n instanceof Element ? n : n?.parentElement)?.closest('a')?.getAttribute('href') || '' }, '*');
      return;
    }
    const r = linkR;
    linkR = null;
    editing.el.focus();
    const s = getSelection();
    if (r && r !== 1 && s) s.removeAllRanges(), s.addRange(r);
    if (typeof v !== 'string') return;
    const href = publishedUrl(v);
    if (!v.trim()) document.execCommand('unlink');
    else if (href) document.execCommand('createLink', false, href);
  }

  function paintMarks(): void {
    const want = new Set(marks);
    page.querySelectorAll('[data-node-id]').forEach((el) => {
      const id = el.getAttribute('data-node-id');
      if (id && want.has(id)) el.setAttribute('data-proposed', '');
      else el.removeAttribute('data-proposed');
    });
  }

  /** Whatever comes next is a new undo step after this text. */
  function fresh(el: Element, text: string): void {
    last = { at: 0, way: 0, size: el.textContent?.length ?? 0, text };
  }

  /** Tell the editor about new text. A pause, or a change of what somebody does, starts a new undo step. */
  function report(text: string, size: number): void {
    if (!editing) return;
    const was = last.text;
    let a = 0;
    while (a < text.length && text[a] === was[a]) a++;
    let b = 0;
    while (b < Math.min(text.length, was.length) - a && text.at(-1 - b) === was.at(-1 - b)) b++;
    const added = text.slice(a, text.length - b);
    const gone = was.slice(a, was.length - b);
    // Typing over a selection goes on as typing. Formatting, pasting and cutting are steps of their own.
    const format = added.includes('<') || (size === last.size && gone.includes('<'));
    const way = format || (added || gone).length > 12 ? 0 : added ? 1 : -1;
    if (!way || way !== last.way || Date.now() - last.at > 700) parent.postMessage({ type: 'gesso:step' }, '*');
    last = { at: Date.now(), way, size, text };
    parent.postMessage({ type: 'gesso:edit', id: editing.id, text, whole: !!editing.writer, n: ++sent }, '*');
  }

  function sendText(): void {
    if (!editing || editing.writer) return;
    const { el, rich } = editing;
    const text = rich ? el.innerHTML : (el.textContent ?? '');
    if (text === editing.sent) return;
    editing.sent = text;
    report(text, el.textContent?.length ?? 0);
    paint();
  }

  /** The text of the block that is being edited, as the editor keeps it now. */
  function take(text: string): void {
    // While an edit is on its way, this is an older text.
    if (!editing || heard !== sent || editing.stored === text) return;
    editing.stored = text;
    if (echo) return;
    // Undo, or somebody else, changed it.
    const { el, rich, writer } = editing;
    if (writer) writer.show(text);
    else {
      if (rich) fillRich(el, text);
      else el.textContent = text;
      editing.sent = rich ? el.innerHTML : text;
      const s = getSelection();
      s?.selectAllChildren(el);
      s?.collapseToEnd();
    }
    fresh(el, writer ? text : editing.sent);
  }

  function done(): void {
    const cur = editing;
    if (!cur) return;
    editing = null;
    cur.writer?.stop();
    cur.el.removeAttribute('contenteditable');
    // Drawn again from what was stored.
    if (cur.writer) cur.el.remove();
    parent.postMessage({ type: 'gesso:editing' }, '*');
  }

  /** What was typed stays. Undo takes it back. */
  function stopEdit(): void {
    const cur = editing;
    // A picture that is still going up would be lost with the place it belongs to.
    if (!cur || cur.writer?.busy()) return;
    sendText();
    done();
    if (cur.writer && tree) render();
    else settle();
  }

  function atEnd(el: HTMLElement): boolean {
    const s = getSelection();
    if (!s?.rangeCount || !s.isCollapsed) return false;
    const rest = document.createRange();
    rest.selectNodeContents(el);
    rest.setStart(s.focusNode!, s.focusOffset);
    return !rest.toString();
  }

  /** Whether a block is an entry of a list of single lines, such as what a price includes. */
  function inLines(id: string): boolean {
    const line = (n: CanvasNode) => /^(heading|text|button|link)$/.test(n.kind) && !n.children.length && n.props.rich !== true;
    const walk = (n: CanvasNode): boolean =>
      n.children.some((c) => c.id === id) ? !!str(n.props.repeats) && n.children.every(line) : n.children.some(walk);
    return !!tree && walk(tree);
  }

  /** The next text of the same entry, such as the amount of a price, that still waits for its words. */
  function nextEmpty(id: string): string | undefined {
    const entryOf = (n: CanvasNode, entry?: CanvasNode): CanvasNode | undefined => {
      if (n.id === id) return entry;
      const child = n.children.find((c) => within(c, id));
      return child && entryOf(child, str(n.props.repeats) ? child : entry);
    };
    const flat = (n: CanvasNode): CanvasNode[] => [n, ...n.children.flatMap(flat)];
    const entry = tree && entryOf(tree);
    const all = entry ? flat(entry) : [];
    return all.slice(all.findIndex((n) => n.id === id) + 1).find((n) => /^(heading|text|link)$/.test(n.kind) && waits(n))?.id;
  }

  /** Whether the focus, or a click, is still about the text that is being written. */
  const writingAt = (at: EventTarget | null) =>
    !!editing?.writer && at instanceof Element && (editing.el.contains(at) || at.id === 'tools');

  /** Run a script of the editor in here. Resolves to whether it came. */
  function bring(name: string): Promise<boolean> {
    return new Promise((resolve) => {
      const script = document.createElement('script');
      script.type = 'module';
      script.crossOrigin = 'anonymous';
      script.src = new URL('assets/' + name + '.js', document.baseURI).href;
      script.onload = () => resolve(true);
      script.onerror = () => (script.remove(), resolve(false));
      document.head.append(script);
    });
  }

  const loaded = globalThis as { gessoWrite?: typeof import('../richtext/inPlace').write; gessoHands?: typeof import('./hands').hands };

  function loadWriter() {
    return (writers ??= bring('write').then((came) => {
      if (came) return loaded.gessoWrite ?? null;
      // The panel beside the canvas has a field for the same text.
      return (writers = null);
    }));
  }

  function reach(): void {
    if (reached || preview || !editable) return;
    reached = true;
    void bring('hands').then((came) => {
      // The panel beside the canvas can move, add and remove as well.
      if (!came) return void (reached = false);
      hands = loaded.gessoHands?.({
        page,
        ui: byId('ui')!,
        now: () => ({ tree: tree as unknown as import('../state/types').Node | null, id: locked ? null : selId, direct, writing: editing ? (editing.writer ? 'text' : 'line') : '', editable: editable && !preview, design, ai }),
        find: (id) => (id === selId ? selected() : find(id)),
        at: (target) => nodeAt(target),
        box,
        framed,
        from() {
          const el = selected()?.closest<HTMLElement>('[data-item]');
          return el ? { item: el.dataset.item!, one: el.dataset.one! } : null;
        },
        pick(id) {
          if (editing?.id !== id) stopEdit();
          picked = null;
          pick(id);
          if (veiled.has(id)) render();
          else twins(), paint();
          bringIn();
        },
        write: begin,
        send: (act) => parent.postMessage({ type: 'gesso:act', ...act }, '*'),
      }) ?? null;
      hands?.changed();
      paint();
    });
  }

  /** Ask the editor for something the canvas has no access to. */
  function ask(what: string, more: Fields = {}): Promise<Fields> {
    return new Promise((resolve) => {
      const n = waiting.size ? Math.max(...waiting.keys()) + 1 : 1;
      waiting.set(n, resolve);
      parent.postMessage({ type: 'gesso:ask', what, n, ...more }, '*');
    });
  }

  async function startWriting(id: string, at: At): Promise<void> {
    page.classList.add('waiting');
    const write = await loadWriter();
    page.classList.remove('waiting');
    if (!write) return parent.postMessage({ type: 'gesso:unwritable' }, '*');
    const el = find(id);
    if (!editable || editing || selId !== id || !(el instanceof HTMLElement) || el.dataset.text !== 'rich') return;
    const stored = drawn.get(el)!.view.text;
    fresh(el, stored);
    parent.postMessage({ type: 'gesso:editing', id }, '*');
    editing = { el, id, start: stored, sent: stored, stored, rich: true, writer: null };
    editing.writer = write({
      block: el,
      tools: byId('tools')!,
      html: stored,
      at,
      frame: (url) => {
        const embed = embedOf(url);
        return embed && drawFrame(embed);
      },
      change: report,
      undo,
      ai,
      leave: () => (stopEdit(), hands?.focus()),
      ask: async (what, words) => (await ask(what, { words })).value ?? null,
      upload: async (file) => {
        const { value, error } = await ask('upload', { file });
        if (!value) throw new Error(str(error));
        return value as Awaited<ReturnType<Parameters<typeof write>[0]['upload']>>;
      },
      settled: () => setTimeout(leaveText),
    });
    settle();
  }

  /** Stop writing once the focus is neither in the text nor in its tools. Another window may have it. */
  function leaveText(): void {
    if (editing?.writer && document.hasFocus() && !writingAt(document.activeElement)) stopEdit();
  }

  const undo = (redo: boolean) => parent.postMessage({ type: 'gesso:undo', redo }, '*');

  function startEdit(target: EventTarget | null, id: string, at: At): void {
    if (!editable || editing) return;
    const el = hit(target);
    if (!el?.hasAttribute('data-text')) return;
    if (el.dataset.text) return void startWriting(id, at);
    el.removeAttribute('data-empty');
    const rich = /^(heading|text)$/.test(drawn.get(el)?.view.kind ?? '');
    const start = rich ? el.innerHTML : (el.textContent ?? '');
    editing = { el, id, start, sent: start, stored: drawn.get(el)!.view.text, rich, writer: null };
    fresh(el, start);
    parent.postMessage({ type: 'gesso:editing', id }, '*');
    el.setAttribute('contenteditable', rich ? 'true' : 'plaintext-only');
    if (el.contentEditable !== 'plaintext-only' && !rich) el.contentEditable = 'true';
    el.focus();
  }

  /** Write in a block that was not clicked, with the cursor behind its last word or with a `sample` selected. */
  function begin(id: string, sample = false): void {
    next = null;
    if (editing?.id === id) return;
    stopEdit();
    const at = find(id);
    const el = at?.localName === 'details' ? at.querySelector(':scope>summary') : at;
    if (!editable || editing || !(el instanceof HTMLElement)) return;
    picked = null;
    if (selId !== id) pick(id);
    startEdit(el, id, sample ? 'all' : null);
    const s = getSelection();
    if (editing) s?.selectAllChildren(el), sample || s?.collapseToEnd();
    paint();
    bringIn();
  }

  function bringIn(): void {
    selected()?.scrollIntoView({ block: 'nearest' });
  }

  /** Select what the editor selected. A click in here has selected and shown it already. */
  function select(id: string | null): boolean {
    const was = selId;
    selId = id;
    if (id !== was) locked = null;
    if (editing && (!id || (editing.writer && selId !== editing.id))) stopEdit();
    return selId !== was && (follow = !!selId);
  }

  /** What the button beside the label says about the binding of the selected block. */
  function setPlug(raw: unknown): void {
    byId('plug-text')!.textContent = str(raw);
    plug.hidden = !str(raw) || preview;
  }

  function pick(id: string): void {
    selId = id;
    parent.postMessage({ type: 'gesso:select', id, n: ++picks }, '*');
  }

  /** The selection that a message brings, unless something was picked here after it was sent. */
  const chosen = (d: Fields, id: unknown) => ((num(d.picks) ?? 0) !== picks ? selId : typeof id === 'string' ? id : null);

  /** The topmost place that differs: words that came or went, or a block with a mark. */
  function firstChange(): Element | null {
    const all = [...page.querySelectorAll('ins, del'), ...marks.map(find)].filter((el): el is Element => !!el);
    return all.sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top)[0] ?? null;
  }

  /** What somebody scrolls himself is told, so that another state of the page goes along. */
  let stood = 0;
  const moveBy = (by: number) => (scrollTo(0, scrollY + by), (stood = scrollY));
  addEventListener('scroll', () => {
    if (dyed && scrollY !== stood) parent.postMessage({ type: 'gesso:scrolled', by: scrollY - stood }, '*');
    stood = scrollY;
  });

  function setTree(nextTree: CanvasNode | null, nextSel: string | null, nextMarks: unknown, nextEdit: unknown): void {
    tree = nextTree;
    const moved = select(nextSel);
    marks = [];
    editable = nextEdit === true;
    if (!editable && editing?.writer) stopEdit();
    if (Array.isArray(nextMarks)) {
      for (const id of nextMarks) if (typeof id === 'string') marks.push(id);
    }
    render();
    if (moved) bringIn();
    // Nobody has to look for what changed.
    const change = dyed && firstChange()?.getBoundingClientRect();
    if (change) moveBy(change.top - innerHeight / 3);
    reach();
  }

  addEventListener('message', (e: MessageEvent) => {
    if (e.source !== parent) return;
    const d = e.data;
    if (!d || typeof d !== 'object') return;
    const type = (d as { type?: unknown }).type;
    if (type === 'gesso:hello') parent.postMessage({ type: 'gesso:ready' }, '*');
    if (type === 'gesso:site') {
      site = readSite(d.site);
      const fonts = document.getElementById('webfont') ?? document.head.appendChild(document.createElement('link'));
      fonts.id = 'webfont';
      fonts.setAttribute('rel', 'stylesheet');
      const href = publishedUrl(rec(d.site)?.webfont);
      if (!href) fonts.remove();
      else if (fonts.getAttribute('href') !== href) fonts.setAttribute('href', href);
      extras.replaceSync(str(site?.extras?.css));
      if (tree) render();
    }
    // Labels and buttons keep their size when the page is shown smaller than it is.
    if (type === 'gesso:scale') byId('ui')!.style.setProperty('--z', '' + (1 / (num(d.scale) || 1)));
    if (type === 'gesso:shown') {
      dark = d.dark === true;
      night = rec(d.night) ?? {};
      forced = str(d.state);
      document.documentElement.dataset.mode = dark ? 'dark' : 'light';
      if (tree) render();
    }
    if (type === 'gesso:mode') {
      direct = d.direct === true;
      document.body.classList.toggle('direct', direct);
      if (tree) render();
    }
    if (type === 'gesso:tree') {
      const msg = d as {
        tree?: unknown; changed?: [at: number[], node: unknown, own: boolean][]; selection?: unknown; marks?: unknown; editable?: unknown; preview?: boolean; bound?: unknown; plug?: unknown; dyed?: unknown;
      };
      preview = msg.preview === true;
      dyed = preview && msg.dyed === true;
      design = d.design === true;
      ai = d.ai === true;
      opens = Array.isArray(d.opens) ? d.opens : [];
      heard = num(d.heard) ?? 0;
      echo = d.echo === true;
      const values = rec(msg.bound);
      // What is not said again is as before.
      if (!msg.changed || 'bound' in msg) bound = { nodes: rec(values?.nodes) ?? {}, problems: rec(values?.problems) ?? {}, pager: rec(values?.pager), drafts: values?.drafts, names: values?.names, drawn: rec(values?.drawn) ?? {} };
      setPlug(msg.plug);
      const now = msg.changed ? msg.changed.reduce((all, [at, node, own]) => all && put(all, at, node, own), tree) : readNode(msg.tree);
      setTree(now, chosen(d, msg.selection), msg.marks, msg.editable);
    }
    else if (type === 'gesso:reveal' && typeof d.id === 'string') {
      find(d.id)?.scrollIntoView({ block: 'nearest' });
    }
    else if (type === 'gesso:sel') {
      const moved = select(chosen(d, d.id));
      setPlug((d as { plug?: unknown }).plug);
      if (reveal || folds || forced || (selId && veiled.has(selId))) render();
      else twins(), paint();
      if (moved) bringIn();
    } else if (type === 'gesso:write' && typeof d.id === 'string') {
      const sample = d.sample === true;
      if (find(d.id)) begin(d.id, sample);
      else next = { id: d.id, sample };
    } else if (type === 'gesso:done') stopEdit(), paint();
    else if (type === 'gesso:scroll') moveBy(num(d.by) ?? 0);
    else if (type === 'gesso:focus') hands?.focus();
    else if (type === 'gesso:link') applyLink((d as { href?: unknown }).href);
    else if (type === 'gesso:answer') {
      const n = num(d.n) ?? 0;
      waiting.get(n)?.(d as Fields);
      waiting.delete(n);
    }
  });

  page.addEventListener('mousemove', (e) => {
    if (preview) return;
    const el = whole(meant(e.target));
    if (el === hovered) return;
    hovered = el;
    paint();
  });
  page.addEventListener('mouseleave', () => {
    hovered = null;
    paint();
  });
  page.addEventListener(
    'click',
    (e) => {
      if (editing?.writer && !writingAt(e.target)) stopEdit();
      if (editing) return;
      e.preventDefault();
      e.stopPropagation();
      if (preview) return;
      const region = hit(e.target)?.getAttribute('data-region');
      locked = region ? hit(e.target) : null;
      lock.dataset.region = region ?? '';
      lock.dataset.part = locked?.getAttribute('data-part') ?? '';
      const open = byId('lock-open')!;
      open.textContent = REGIONS[region ?? '']?.[1] ?? '';
      // The words of a shared part are for everybody who writes.
      open.hidden = !opens.includes(region) && !(editable && lock.dataset.part);
      picked = meant(e.target);
      const id = nodeAt(picked);
      if (!id) return paint();
      pick(id);
      paint();
      if (hit(e.target)?.dataset.text === 'rich' && editable) void loadWriter();
      if (direct && editable && e.target instanceof HTMLElement) {
        if (hit(e.target)?.dataset.choose === '') return parent.postMessage({ type: 'gesso:act', what: 'picture', id }, '*');
        startEdit(e.target, id, { x: e.clientX, y: e.clientY });
        if (!editing) return;
        // The tools make room at once. The second click of a double one would land on them.
        paint();
        const range = document.caretRangeFromPoint?.(e.clientX, e.clientY);
        const s = getSelection();
        if (range && s && e.target.contains(range.startContainer)) s.removeAllRanges(), s.addRange(range);
      }
    },
    true,
  );
  page.addEventListener(
    'dblclick',
    (e) => {
      if (!editable || writingAt(e.target)) return;
      e.preventDefault();
      e.stopPropagation();
      const id = nodeAt(meant(e.target));
      if (!id) return;
      pick(id);
      paint();
      if (hit(e.target)?.hasAttribute('data-bound') && !plug.hidden) return askPlug(id);
      startEdit(e.target, id, { x: e.clientX, y: e.clientY });
    },
    true,
  );
  page.addEventListener(
    'paste',
    (e) => {
      if (!editing || editing.writer) return;
      e.preventDefault();
      const t = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      document.execCommand('insertText', false, t);
    },
    true,
  );
  // At once: what the editor does not know about is lost when the tab goes away.
  page.addEventListener('input', sendText);
  addEventListener('keydown', (event) => {
    if (event.defaultPrevented || preview) return;
    const key = event.key.toLowerCase();
    if (key === 'escape') parent.postMessage({ type: 'gesso:exit-focus' }, '*');
    if (key === 'enter' && (event.metaKey || event.ctrlKey)) {
      // On to what puts the page online.
      event.preventDefault();
      if (editing) stopEdit(), paint();
      parent.postMessage({ type: 'gesso:go' }, '*');
    } else if ((event.metaKey || event.ctrlKey) && !event.altKey && (key === 'z' || (key === 'y' && !event.shiftKey))) {
      // One history for the page, wherever the focus is.
      event.preventDefault();
      undo(key === 'y' || event.shiftKey);
    }
  });
  page.addEventListener('beforeinput', (e) => {
    const { inputType } = e as InputEvent;
    if (!/^history/.test(inputType)) return;
    e.preventDefault();
    undo(inputType === 'historyRedo');
  });
  page.addEventListener(
    'keydown',
    (e) => {
      if (!editing || editing.writer) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        stopEdit();
        paint();
        hands?.focus();
      } else if (e.key === ' ' && !e.isComposing && editing.el.localName === 'summary') {
        // The browser would fold the text instead of writing a space.
        e.preventDefault();
        document.execCommand('insertText', false, ' ');
      } else if ((e.key === 'Enter' || e.key === 'Tab') && !e.shiftKey && !e.metaKey && !e.ctrlKey) {
        // From the name of a new price to its amount. Then a list of lines goes on with Enter.
        const goOn = !e.isComposing && !!(editing.el.textContent ?? '').trim() && atEnd(editing.el) && nextEmpty(editing.id);
        if (goOn) {
          e.preventDefault();
          begin(goOn);
          return;
        }
        if (e.key === 'Tab') return;
        e.preventDefault();
        if (!e.isComposing && atEnd(editing.el) && (editing.el.textContent ?? '').trim() && inLines(editing.id)) {
          parent.postMessage({ type: 'gesso:act', what: 'again', id: editing.id }, '*');
        }
      } else if (editing.rich && (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey) {
        const k = e.key.toLowerCase();
        if (k === 'b' || k === 'i') {
          e.preventDefault();
          document.execCommand(k === 'b' ? 'bold' : 'italic');
        } else if (k === 'k') {
          e.preventDefault();
          applyLink();
        }
      }
    },
    true,
  );
  page.addEventListener(
    'focusout',
    (e) => {
      if (linkR) return;
      // The focus may be on its way to the tools, or back.
      if (editing?.writer) setTimeout(leaveText);
      else if (editing && e.target === editing.el) stopEdit();
    },
    true,
  );
  byId('tools')!.addEventListener('focusout', () => setTimeout(leaveText));
  // While somebody works in another part of the editor, nobody is typing here.
  addEventListener('blur', () => editing?.writer && parent.postMessage({ type: 'gesso:editing' }, '*'));
  addEventListener('focus', () => editing?.writer && parent.postMessage({ type: 'gesso:editing', id: editing.id }, '*'));

  const askPlug = (id: string) => {
    const at = selected();
    const r = at && box(at);
    parent.postMessage({ type: 'gesso:plug', id, x: r?.left ?? 0, y: r?.top ?? 0, height: r?.height ?? 0 }, '*');
  };
  plug.addEventListener('click', () => selId && askPlug(selId));
  byId('lock-open')!.addEventListener('click', () => {
    parent.postMessage({ type: 'gesso:open', region: lock.dataset.region, part: lock.dataset.part }, '*');
  });
  page.addEventListener(
    'load',
    (e) => {
      const img = e.target;
      // Published library images carry their size as attributes. Others have none. An image in
      // rich text may be set to be narrower than it is.
      if (img instanceof HTMLImageElement && img.naturalWidth && /^\/media\//.test(img.getAttribute('src') ?? '')) {
        const { naturalWidth: wide, naturalHeight: high } = img;
        const width = Math.min(Number(img.getAttribute('width')) || wide, wide);
        img.setAttribute('width', '' + width);
        img.setAttribute('height', '' + Math.round((high * width) / wide));
      }
      settle();
      if (follow) bringIn();
    },
    true,
  );
  for (const name of ['wheel', 'touchmove', 'pointerdown', 'keydown']) {
    addEventListener(name, () => (follow = false), { capture: true, passive: true });
  }
  // The editor tells the server that somebody is there, and can't see it from outside: tellUse in signed.ts.
  let used = 0;
  for (const name of ['pointerdown', 'pointermove', 'touchmove', 'keydown', 'wheel', 'input', 'drop']) {
    addEventListener(name, (e) => {
      const { movementX: x, movementY: y } = e as PointerEvent;
      if (!e.isTrusted || (name === 'pointermove' && x === 0 && y === 0) || Date.now() - used < 10_000) return;
      used = Date.now();
      parent.postMessage({ type: 'gesso:used' }, '*');
    }, { capture: true, passive: true });
  }
  for (const query of [narrow, phone]) query.addEventListener('change', render);
  addEventListener('scroll', paint, { passive: true });
  addEventListener('resize', settle);
  new ResizeObserver(paint).observe(document.body);
  parent.postMessage({ type: 'gesso:ready' }, '*');
}
