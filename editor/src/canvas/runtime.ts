/**
 * Page renderer that runs inside the sandboxed iframe.
 * Must stay self-contained: the parent injects this via Function.prototype.toString, so it cannot close over imports.
 */
export function bootCanvas(): void {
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

  type CanvasNode = {
    id: string;
    kind: string;
    props: Record<string, unknown>;
    children: CanvasNode[];
  };

  const str = (v: unknown): string => (typeof v === 'string' ? v : '');
  const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

  function safeUrl(value: unknown, img: boolean): string {
    if (typeof value !== 'string') return '';
    const s = value.trim();
    if (!s || s.length > 2048) return '';
    if (s.startsWith('/') && !s.startsWith('//') && !s.includes('\\')) return s;
    const l = s.toLowerCase();
    if (l.startsWith('https:') || l.startsWith('http:')) {
      try {
        const u = new URL(s);
        if (u.protocol !== 'http:' && u.protocol !== 'https:') return '';
        return s;
      } catch {
        return '';
      }
    }
    if (img && /^data:image\/(?:png|jpe?g|gif|webp);base64,[a-z0-9+/]+=*$/i.test(s)) return s;
    return '';
  }

  function readNode(raw: unknown): CanvasNode | null {
    if (!raw || typeof raw !== 'object') return null;
    const n = raw as { id?: unknown; kind?: unknown; props?: unknown; children?: unknown };
    if (typeof n.id !== 'string' || !n.id || typeof n.kind !== 'string') return null;
    const props = n.props && typeof n.props === 'object' && !Array.isArray(n.props) ? (n.props as Record<string, unknown>) : {};
    const children: CanvasNode[] = [];
    if (Array.isArray(n.children)) {
      for (const c of n.children) {
        const node = readNode(c);
        if (node) children.push(node);
      }
    }
    return { id: n.id, kind: n.kind, props, children };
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

  function applyStyle(el: HTMLElement, props: Record<string, unknown>): void {
    const padding = num(props.padding);
    if (padding !== null && padding >= 0 && padding <= 256) el.style.padding = padding + 'px';
    const gap = num(props.gap);
    if (gap !== null && gap >= 0 && gap <= 128) el.style.gap = gap + 'px';
  }

  function renderNode(node: CanvasNode): HTMLElement {
    let el: HTMLElement;
    const props = node.props;
    switch (node.kind) {
      case 'heading':
        el = document.createElement(headingTag(props.level));
        el.textContent = str(props.text);
        break;
      case 'text':
        el = document.createElement('p');
        el.textContent = str(props.text);
        break;
      case 'button': {
        const href = safeUrl(props.href, false);
        if (href) {
          el = document.createElement('a');
          el.setAttribute('href', href);
          el.setAttribute('rel', 'noopener noreferrer');
        } else {
          el = document.createElement('button');
          el.setAttribute('type', 'button');
        }
        el.setAttribute('data-kind', 'button');
        el.textContent = str(props.label) || str(props.text) || 'Button';
        break;
      }
      case 'link': {
        el = document.createElement('a');
        const href = safeUrl(props.href, false);
        if (href) {
          el.setAttribute('href', href);
          el.setAttribute('rel', 'noopener noreferrer');
        }
        el.textContent = str(props.text) || href;
        break;
      }
      case 'image': {
        const img = document.createElement('img');
        const src = safeUrl(props.src, true);
        if (src) img.setAttribute('src', src);
        img.setAttribute('alt', str(props.alt));
        el = img;
        break;
      }
      case 'section':
        el = document.createElement('section');
        break;
      case 'collection-list':
        el = document.createElement('div');
        break;
      default:
        el = document.createElement('div');
    }
    el.setAttribute('data-node-id', node.id);
    applyStyle(el, props);
    for (const c of node.children) el.appendChild(renderNode(c));
    return el;
  }

  function findKind(n: CanvasNode, id: string): string | null {
    if (n.id === id) return n.kind === 'collection-list' ? 'collection list' : n.kind;
    for (const c of n.children) {
      const k = findKind(c, id);
      if (k) return k;
    }
    return null;
  }

  function nodeAt(target: EventTarget | null): string | null {
    const el = target instanceof Element ? target : null;
    const hit = el && el.closest('[data-node-id]');
    return hit ? hit.getAttribute('data-node-id') : null;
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

  function setTree(raw: unknown, nextSel: unknown): void {
    tree = readNode(raw);
    selId = typeof nextSel === 'string' ? nextSel : null;
    hoverId = null;
    page.replaceChildren(tree ? renderNode(tree) : document.createTextNode(''));
    paint();
  }

  addEventListener('message', (e: MessageEvent) => {
    if (e.source !== parent) return;
    const d = e.data;
    if (!d || typeof d !== 'object') return;
    const type = (d as { type?: unknown }).type;
    if (type === 'gesso:tree') setTree((d as { tree?: unknown }).tree, (d as { selection?: unknown }).selection);
    else if (type === 'gesso:sel') {
      selId = typeof (d as { id?: unknown }).id === 'string' ? ((d as { id: string }).id) : null;
      paint();
    }
  });

  page.addEventListener('mousemove', (e) => {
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
      e.preventDefault();
      e.stopPropagation();
      const id = nodeAt(e.target);
      if (!id) return;
      selId = id;
      paint();
      parent.postMessage({ type: 'gesso:select', id }, '*');
    },
    true,
  );

  addEventListener('scroll', paint, { passive: true });
  addEventListener('resize', paint);
  parent.postMessage({ type: 'gesso:ready' }, '*');
}
