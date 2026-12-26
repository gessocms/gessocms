// The bar around a draft: keeps its address, and shows the comments of guests.
'use strict';

(() => {
  const main = document.querySelector('main');
  const root = main.dataset.root;
  const words = JSON.parse(main.dataset.words);
  const frame = document.getElementById('draft');
  const when = document.querySelector('time');
  const date = new Date(Number(when.dateTime));
  when.dateTime = date.toISOString();
  when.textContent = date.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });

  // Without the outer slashes, as the server names it.
  let path = decodeURI(new URL(frame.src).pathname).slice(root.length + '/_page'.length).replace(/^\/|\/$/g, '');
  let moved = false;

  const panel = document.getElementById('comments');
  const comments = panel && begin();
  comments?.load();

  frame.addEventListener('load', () => {
    let page;
    try {
      page = frame.contentWindow.location.pathname;
      if (frame.contentDocument.title) document.title = frame.contentDocument.title;
    } catch {
      return;
    }
    const start = root + '/_page';
    if (!page.startsWith(start)) return;
    const next = decodeURI(page.slice(start.length)).replace(/^\/|\/$/g, '');
    if (next === path) return;
    path = next;
    moved = true;
    // Copying the address or loading again shows the same page. The browser
    // keeps the steps in the frame, so this is not another one.
    history.replaceState(null, '', page.replace('/_page', ''));
    comments?.load();
  });
  // Going back after a reload can bring the frame another page than the bar.
  window.addEventListener('pageshow', (event) => {
    if (event.persisted && moved) comments?.load();
  });

  function make(tag, text, set) {
    const node = Object.assign(document.createElement(tag), set);
    if (text) node.textContent = text;
    return node;
  }

  function begin() {
    const toggle = document.getElementById('toggle');
    const count = document.getElementById('count');
    const list = document.getElementById('threads');
    const form = document.getElementById('write');
    const said = document.getElementById('said');
    const NAME = 'gesso-guest-name';
    let asked = 0;
    toggle.hidden = false;
    try {
      form.elements.name.value = localStorage.getItem(NAME) ?? '';
    } catch {
      // Private windows can refuse. The name is typed again then.
    }

    function show(open) {
      panel.hidden = !open;
      document.body.classList.toggle('talking', open);
      toggle.setAttribute('aria-expanded', String(open));
      (open ? document.getElementById('about') : toggle).focus();
    }
    toggle.addEventListener('click', () => show(panel.hidden));
    document.getElementById('close').addEventListener('click', () => show(false));
    panel.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') show(false);
    });

    async function ask(options) {
      const query = options ? '' : '?path=' + encodeURIComponent(path);
      const answer = await fetch(root + '/_comments' + query, options);
      const body = await answer.json().catch(() => ({}));
      if (!answer.ok) {
        const why = answer.status === 429 ? words.often : answer.status < 500 && body.message;
        throw Object.assign(new Error(why || words.failed), { field: body.field });
      }
      return body;
    }

    function draw({ threads }) {
      count.textContent = threads.length ? String(threads.length) : '';
      list.replaceChildren(...(threads.length ? threads.map(thread) : [make('p', words.none, { className: 'hint' })]));
    }

    function thread({ id, resolved, quote, messages }) {
      const box = make('article', '', { className: resolved ? 'thread resolved' : 'thread' });
      if (quote) {
        const at = make('button', words.about + quote, { type: 'button', className: 'quote' });
        at.addEventListener('click', () => {
          const small = matchMedia('(max-width: 720px)').matches;
          if (small) show(false);
          const there = places().find((one) => one.quote === quote);
          if (!there) {
            if (small) show(true);
            return tell(words.nowhere, true);
          }
          there.node.scrollIntoView({ block: 'center' });
          mark(there.node);
          setTimeout(unmark, 2500);
        });
        box.append(at);
      }
      for (const message of messages) {
        const by = make('p', '', { className: 'by' });
        const who = make('strong');
        // Whoever wrote chose the name. It must not turn the words after it.
        who.append(make('bdi', message.name ?? words.former));
        by.append(who);
        if (message.guest) by.append(' (' + words.guest + ')');
        const at = make('time', new Date(message.createdAt).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' }));
        at.dateTime = message.createdAt;
        by.append(' ', at);
        box.append(by, make('p', message.body, { className: 'body' }));
      }
      if (resolved) {
        box.append(make('p', words.resolved, { className: 'hint' }));
        return box;
      }
      const reply = make('button', words.reply, { type: 'button', className: 'reply' });
      reply.addEventListener('click', () => answer(box, reply, id));
      box.append(reply);
      return box;
    }

    // The draft runs no script of ours, and some browsers call none on it from
    // here. So a sheet lies over it while somebody points at a place.
    const point = document.getElementById('point');
    const spot = document.getElementById('spot');
    const ring = document.createElement('div');
    ring.className = 'mark';
    let about = '';

    const wordsOf = (node) => node.textContent.replace(/\s+/g, ' ').trim().slice(0, 300);

    /** Every text that can be pointed at, in the order of the page. */
    function places() {
      const all = [...(frame.contentDocument?.querySelectorAll('h1,h2,h3,h4,h5,h6,p,li,blockquote,figcaption,a,button,td,th,label,span,div') ?? [])];
      const holds = (node) => [...node.childNodes].some((one) => one.nodeType === 3 && one.data.trim());
      const inline = 'p,li,blockquote,figcaption,h1,h2,h3,h4,h5,h6,a,button,td,th,label';
      return all
        .filter((node) => holds(node) && !node.parentElement?.closest(inline) && node.getClientRects().length)
        .map((node) => ({ node, quote: wordsOf(node) }));
    }

    function mark(node) {
      const at = node.getBoundingClientRect();
      const base = frame.getBoundingClientRect();
      Object.assign(ring.style, {
        left: base.left + at.left + 'px', top: base.top + at.top + 'px', width: at.width + 'px', height: at.height + 'px',
      });
      document.body.append(ring);
    }
    const unmark = () => ring.remove();

    function choose(quote) {
      about = quote;
      point.textContent = quote ? words.whole : words.point;
      spot.textContent = quote ? words.about + quote : '';
    }

    point.addEventListener('click', () => {
      if (about) return choose('');
      const small = matchMedia('(max-width: 720px)').matches;
      const talking = (yes) => {
        if (!small) return;
        panel.hidden = !yes;
        document.body.classList.toggle('talking', yes);
      };
      talking(false);
      const sheet = make('div', '', { className: 'sheet', tabIndex: 0 });
      sheet.setAttribute('role', 'application');
      sheet.setAttribute('aria-label', words.pointing);
      // A phone has no keys to speak of.
      const keys = matchMedia('(any-hover: hover)').matches;
      const hint = make('p', keys ? words.pointing : words.touching, { className: 'pointing' });
      hint.setAttribute('role', 'status');
      sheet.append(hint);
      const base = frame.getBoundingClientRect();
      Object.assign(sheet.style, { left: base.left + 'px', top: base.top + 'px', width: base.width + 'px', height: base.height + 'px' });
      const all = places();
      let now = -1;
      let from;
      const at = (event) => {
        const found = frame.contentDocument.elementFromPoint(event.clientX - base.left, event.clientY - base.top);
        return all.findIndex(({ node }) => node === found || node.contains(found));
      };
      const go = (to) => {
        now = to;
        if (all[now]) mark(all[now].node);
        else unmark();
      };
      const done = (take) => {
        sheet.remove();
        unmark();
        window.removeEventListener('resize', cancel);
        talking(true);
        if (take && all[now]) choose(all[now].quote);
        (take && all[now] ? form.elements.body : point).focus();
      };
      const cancel = () => done(false);
      window.addEventListener('resize', cancel);
      sheet.addEventListener('pointerdown', (event) => (from = { y: event.clientY, moved: false }));
      sheet.addEventListener('pointermove', (event) => {
        if (from && event.pointerType === 'touch') {
          if (Math.abs(event.clientY - from.y) > 6 || from.moved) {
            frame.contentWindow.scrollBy(0, from.y - event.clientY);
            from = { y: event.clientY, moved: true };
            unmark();
          }
        } else go(at(event));
      });
      sheet.addEventListener('pointerup', (event) => {
        const moved = from?.moved;
        from = undefined;
        if (moved) return;
        go(at(event));
        if (all[now]) done(true);
      });
      sheet.addEventListener('wheel', (event) => {
        event.preventDefault();
        frame.contentWindow.scrollBy(0, event.deltaY);
        go(at(event));
      }, { passive: false });
      sheet.addEventListener('keydown', (event) => {
        const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
        if (step && all.length) {
          const next = Math.min(all.length - 1, Math.max(0, now + step));
          all[next].node.scrollIntoView({ block: 'center' });
          go(next);
          hint.textContent = all[next].quote;
        } else if (event.key === 'Enter' && all[now]) done(true);
        else if (event.key === 'Escape') cancel();
        else return;
        event.preventDefault();
        event.stopPropagation();
      });
      document.body.append(sheet);
      sheet.focus();
    });

    // One form serves for both: it moves below the thread that is answered.
    function answer(box, reply, id) {
      home();
      const cancel = make('button', words.cancel, { type: 'button', className: 'cancel' });
      cancel.addEventListener('click', () => {
        home();
        reply.focus();
      });
      form.dataset.thread = id;
      choose('');
      point.parentElement.hidden = true;
      form.append(cancel);
      reply.hidden = true;
      box.append(form);
      form.elements[form.elements.name.value ? 'body' : 'name'].focus();
    }

    function home() {
      form.querySelector('.cancel')?.remove();
      for (const button of list.querySelectorAll('.reply')) button.hidden = false;
      delete form.dataset.thread;
      point.parentElement.hidden = false;
      panel.append(form);
      tell('');
    }

    function tell(text, isProblem = false) {
      said.textContent = text;
      said.classList.toggle('problem', isProblem);
    }

    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      const { name, body } = form.elements;
      const button = form.querySelector('[type=submit]');
      button.disabled = true;
      tell('');
      try {
        const answer = await ask({
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ path, name: name.value, body: body.value, thread: form.dataset.thread, quote: about }),
        });
        home();
        choose('');
        body.value = '';
        draw(answer);
        tell(words.sent);
        body.focus();
      } catch (problem) {
        tell(problem instanceof TypeError ? words.failed : problem.message, true);
        form.elements[problem.field === 'name' ? 'name' : 'body'].focus();
      } finally {
        button.disabled = false;
      }
      try {
        localStorage.setItem(NAME, name.value);
      } catch {
        // As above.
      }
    });

    return {
      async load() {
        const mine = ++asked;
        home();
        choose('');
        count.textContent = '';
        list.replaceChildren(make('p', words.loading, { className: 'hint' }));
        form.hidden = false;
        try {
          const answer = await ask();
          if (mine === asked) draw(answer);
        } catch (problem) {
          if (mine !== asked) return;
          list.replaceChildren(make('p', problem instanceof TypeError ? words.failed : problem.message, { className: 'hint' }));
          form.hidden = true;
        }
      },
    };
  }
})();
