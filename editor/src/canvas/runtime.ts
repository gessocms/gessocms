/**
 * Page renderer that runs inside the sandboxed iframe.
 * Must stay self-contained: the parent injects this via Function.prototype.toString, so it cannot close over imports.
 * `safeUrl` is passed in from url.ts so the tested function is the one that ships.
 */
export function bootCanvas(
  safeUrl: (value: unknown, img?: boolean) => string,
  cssOk: (k: unknown, v: unknown) => boolean,
): void {
  const pageEl = document.getElementById('page');
  const hoverEl = document.getElementById('hover');
  const selEl = document.getElementById('sel');
  const labelEl = document.getElementById('sel-label');
  if (!pageEl || !hoverEl || !selEl || !labelEl) return;
  const page = pageEl;
  const hover = hoverEl;
  const sel = selEl;
  const selLabel = labelEl;

  let tree: CanvasNode | null = null;
  let selId: string | null = null;
  let hoverId: string | null = null;
  let marks: string[] = [];
  let direct = false;
  let preview = false;
  let editable = false;
  let editing: { el: HTMLElement; id: string; start: string; sent: string; rich: boolean } | null = null;
  let typed = 0;
  let typedFrom = 0;
  let linkR: Range | 1 | null = null;

  type CanvasNode = {
    id: string;
    kind: string;
    props: Record<string, unknown>;
    style: Record<string, unknown>;
    children: CanvasNode[];
  };

  const str = (v: unknown): string => (typeof v === 'string' ? v : '');
  const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
  const safeHref = (v: unknown): string => {
    const u = safeUrl(v);
    if (u) return u;
    const s = typeof v === 'string' ? v.trim() : '';
    return s.length < 2049 && /^#|^mailto:[^:\s]+$/i.test(s) && !/[\s<>"'\\]/.test(s) ? s : '';
  };

  function readNode(raw: unknown): CanvasNode | null {
    if (!raw || typeof raw !== 'object') return null;
    const n = raw as { id?: unknown; kind?: unknown; props?: unknown; children?: unknown };
    if (typeof n.id !== 'string' || !n.id || typeof n.kind !== 'string') return null;
    const props = n.props && typeof n.props === 'object' && !Array.isArray(n.props) ? (n.props as Record<string, unknown>) : {};
    const rawStyle = 'style' in n ? n.style : undefined;
    const style =
      rawStyle && typeof rawStyle === 'object' && !Array.isArray(rawStyle)
        ? Object.fromEntries(Object.entries(rawStyle))
        : {};
    const children: CanvasNode[] = [];
    if (Array.isArray(n.children)) {
      for (const c of n.children) {
        const node = readNode(c);
        if (node) children.push(node);
      }
    }
    return { id: n.id, kind: n.kind, props, style, children };
  }

  function headingTag(level: unknown): string {
    const n = num(level);
    if (n === 2) return 'h2';
    if (n === 3) return 'h3';
    if (n === 4) return 'h4';
    if (n === 5) return 'h5';
    if (n === 6) return 'h6';
    return 'h1';
  }

  function tagFor(node: CanvasNode): string {
    switch (node.kind) {
      case 'heading':
        return headingTag(node.props.level);
      case 'text':
        return 'p';
      case 'button':
        return safeUrl(node.props.href, false) ? 'a' : 'button';
      case 'link':
        return 'a';
      case 'image':
        return 'img';
      case 'section':
        return 'section';
      default:
        return 'div';
    }
  }

  function applyStyle(el: HTMLElement, node: CanvasNode): void {
    el.style.cssText = '';
    const padding = num(node.props.padding);
    if (padding !== null && padding >= 0 && padding <= 256) el.style.padding = padding + 'px';
    const gap = num(node.props.gap);
    if (gap !== null && gap >= 0 && gap <= 128) el.style.gap = gap + 'px';
    for (const [k, v] of Object.entries(node.style)) {
      if (cssOk(k, v)) el.style.setProperty(`${k}`, `${v}`);
    }
  }

  function applyContent(el: HTMLElement, node: CanvasNode): void {
    const props = node.props;
    el.setAttribute('data-node-id', node.id);
    if (node.kind === 'button' || node.kind === 'embed') el.setAttribute('data-kind', node.kind);
    applyStyle(el, node);
    if (editing && editing.id === node.id) return;
    switch (node.kind) {
      case 'heading':
      case 'text':
        if (props.rich === true) fillInline(el, str(props.text));
        else el.textContent = str(props.text);
        break;
      case 'button':
        el.textContent = str(props.label) || str(props.text) || 'Button';
        {
          const href = safeUrl(props.href, false);
          if (el.tagName === 'A' && href) {
            if (preview) el.removeAttribute('href');
            else el.setAttribute('href', href);
            el.setAttribute('rel', 'noopener noreferrer');
          }
        }
        break;
      case 'link': {
        const href = safeUrl(props.href, false);
        if (href) {
          if (preview) el.removeAttribute('href');
          else el.setAttribute('href', href);
          el.setAttribute('rel', 'noopener noreferrer');
        } else {
          el.removeAttribute('href');
          el.removeAttribute('rel');
        }
        el.textContent = str(props.text) || href;
        break;
      }
      case 'image': {
        const src = safeUrl(props.src, true);
        if (src) {
          if (el.getAttribute('src') !== src) el.setAttribute('src', src);
        } else el.removeAttribute('src');
        el.setAttribute('alt', str(props.alt));
        break;
      }
      case 'embed':
        el.textContent = 'Embed';
        break;
    }
  }

  function renderNode(node: CanvasNode): HTMLElement {
    const el = document.createElement(tagFor(node));
    applyContent(el, node);
    for (const c of node.children) el.appendChild(renderNode(c));
    return el;
  }

  function morph(parent: Element, nodes: CanvasNode[]): void {
    const byId = new Map<string, HTMLElement>();
    for (const child of Array.from(parent.children)) {
      if (!(child instanceof HTMLElement)) continue;
      const id = child.getAttribute('data-node-id');
      if (id) byId.set(id, child);
    }
    const next: HTMLElement[] = [];
    const keep = new Set<HTMLElement>();
    for (const node of nodes) {
      const prev = byId.get(node.id);
      let el: HTMLElement;
      if (prev && prev.tagName.toLowerCase() === tagFor(node)) {
        applyContent(prev, node);
        morph(prev, node.children);
        el = prev;
      } else {
        el = renderNode(node);
      }
      next.push(el);
      keep.add(el);
    }
    for (const el of byId.values()) if (!keep.has(el)) el.remove();
    for (let i = 0; i < next.length; i++) {
      const want = next[i];
      if (parent.children[i] !== want) parent.insertBefore(want, parent.children[i] ?? null);
    }
  }

  function findKind(n: CanvasNode, id: string): string | null {
    if (n.id === id) return n.kind === 'collection-list' ? 'collection list' : n.kind;
    for (const c of n.children) {
      const k = findKind(c, id);
      if (k) return k;
    }
    return null;
  }

  function hit(target: EventTarget | null): HTMLElement | null {
    const el = target instanceof Element ? target.closest('[data-node-id]') : null;
    return el instanceof HTMLElement ? el : null;
  }

  function nodeAt(target: EventTarget | null): string | null {
    return hit(target)?.getAttribute('data-node-id') ?? null;
  }

  function place(box: HTMLElement, el: Element | null): void {
    if (!el) {
      box.hidden = true;
      return;
    }
    const r = el.getBoundingClientRect();
    box.style.top = r.top + window.scrollY + 'px';
    box.style.left = r.left + window.scrollX + 'px';
    box.style.width = r.width + 'px';
    box.style.height = r.height + 'px';
    box.hidden = false;
  }

  function paint(): void {
    const selEl = selId ? page.querySelector('[data-node-id="' + CSS.escape(selId) + '"]') : null;
    place(sel, selEl);
    selLabel.textContent = selEl && tree ? findKind(tree, selId!) ?? '' : '';
    const hoverEl = hoverId && hoverId !== selId ? page.querySelector('[data-node-id="' + CSS.escape(hoverId) + '"]') : null;
    place(hover, hoverEl);
  }

  function fillInline(el: HTMLElement, html: string): void {
    const t = document.createElement('template');
    t.innerHTML = String(html).slice(0, 32768);
    for (const node of [...t.content.querySelectorAll('*')]) {
      const n = node.tagName.toLowerCase();
      if (/^(script|style|svg|iframe|object|embed)$/.test(n)) node.remove();
      else if (!/^(a|b|br|em|i|strong)$/.test(n)) node.replaceWith(...node.childNodes);
      else {
        const href = n === 'a' ? safeHref(node.getAttribute('href')) : '';
        while (node.attributes.length) node.removeAttribute(node.attributes[0].name);
        if (href) node.setAttribute('href', href);
      }
    }
    el.replaceChildren(t.content);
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
    const href = safeHref(v);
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

  /** Tell the editor about new text. The element keeps the caret and its own undo. */
  function sendText(): void {
    clearTimeout(typed);
    typed = 0;
    if (!editing) return;
    const { el, id, rich, sent } = editing;
    const text = rich ? el.innerHTML : (el.textContent ?? '');
    if (text === sent) return;
    editing.sent = text;
    parent.postMessage({ type: 'gesso:edit', id, text }, '*');
  }

  function stopEdit(commit: boolean): void {
    const cur = editing;
    if (!cur) return;
    if (!commit) {
      if (cur.rich) fillInline(cur.el, cur.start);
      else cur.el.textContent = cur.start;
    }
    sendText();
    editing = null;
    cur.el.removeAttribute('contenteditable');
    parent.postMessage({ type: 'gesso:editing' }, '*');
    paint();
  }

  function startEdit(target: EventTarget | null, id: string): void {
    if (!editable || editing) return;
    const el = hit(target);
    if (!el) return;
    const tag = el.tagName;
    if (tag === 'IMG' || tag === 'SECTION' || tag === 'DIV') return;
    const rich = tag === 'P' || /^H[1-6]$/.test(tag);
    const start = rich ? el.innerHTML : (el.textContent ?? '');
    editing = { el, id, start, sent: start, rich };
    parent.postMessage({ type: 'gesso:editing', id }, '*');
    el.setAttribute('contenteditable', rich ? 'true' : 'plaintext-only');
    if (el.contentEditable !== 'plaintext-only' && !rich) el.contentEditable = 'true';
    el.focus();
  }

  function setTree(raw: unknown, nextSel: unknown, nextMarks: unknown, nextEdit: unknown): void {
    tree = readNode(raw);
    selId = typeof nextSel === 'string' ? nextSel : null;
    hoverId = null;
    marks = [];
    editable = nextEdit === true;
    if (Array.isArray(nextMarks)) {
      for (const id of nextMarks) if (typeof id === 'string') marks.push(id);
    }
    if (!tree) page.replaceChildren();
    else morph(page, [tree]);
    paintMarks();
    paint();
  }

  addEventListener('message', (e: MessageEvent) => {
    if (e.source !== parent) return;
    const d = e.data;
    if (!d || typeof d !== 'object') return;
    const type = (d as { type?: unknown }).type;
    if (type === 'gesso:mode') {
      direct = d.direct === true;
      page.classList.toggle('direct', direct);
    }
    if (type === 'gesso:tree') {
      const msg = d as { tree?: unknown; selection?: unknown; marks?: unknown; editable?: unknown; preview?: boolean };
      preview = msg.preview === true;
      setTree(msg.tree, msg.selection, msg.marks, msg.editable);
    }
    else if (type === 'gesso:reveal' && typeof d.id === 'string') {
      page.querySelector('[data-node-id="' + CSS.escape(d.id) + '"]')?.scrollIntoView({ block: 'nearest' });
    }
    else if (type === 'gesso:sel') {
      selId = typeof (d as { id?: unknown }).id === 'string' ? (d as { id: string }).id : null;
      if (direct && selId && !editing) {
        page.querySelector('[data-node-id="' + CSS.escape(selId) + '"]')?.scrollIntoView({ block: 'nearest' });
      }
      paint();
    } else if (type === 'gesso:link') applyLink((d as { href?: unknown }).href);
  });

  page.addEventListener('mousemove', (e) => {
    if (preview) return;
    const id = nodeAt(e.target);
    if (id === hoverId) return;
    hoverId = id;
    paint();
  });
  page.addEventListener('mouseleave', () => {
    hoverId = null;
    paint();
  });
  page.addEventListener(
    'click',
    (e) => {
      if (editing) return;
      e.preventDefault();
      e.stopPropagation();
      if (preview) return;
      const id = nodeAt(e.target);
      if (!id) return;
      selId = id;
      paint();
      parent.postMessage({ type: 'gesso:select', id }, '*');
      if (direct && editable && e.target instanceof HTMLElement) {
        startEdit(e.target, id);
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
      if (!editable) return;
      e.preventDefault();
      e.stopPropagation();
      const id = nodeAt(e.target);
      if (!id) return;
      selId = id;
      paint();
      parent.postMessage({ type: 'gesso:select', id }, '*');
      startEdit(e.target, id);
    },
    true,
  );
  page.addEventListener(
    'paste',
    (e) => {
      if (!editing) return;
      e.preventDefault();
      const t = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      document.execCommand('insertText', false, t);
    },
    true,
  );
  // Save while typing: at a pause, and every few seconds without one.
  page.addEventListener('input', () => {
    if (!typed) typedFrom = Date.now();
    clearTimeout(typed);
    typed = setTimeout(sendText, Date.now() - typedFrom > 3000 ? 0 : 400);
  });
  addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && !event.defaultPrevented && !preview) {
      parent.postMessage({ type: 'gesso:exit-focus' }, '*');
    }
  });
  page.addEventListener(
    'keydown',
    (e) => {
      if (!editing) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        stopEdit(false);
      } else if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        stopEdit(true);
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
      if (editing && e.target === editing.el) stopEdit(true);
    },
    true,
  );

  addEventListener('scroll', paint, { passive: true });
  addEventListener('resize', paint);
  parent.postMessage({ type: 'gesso:ready' }, '*');
}
