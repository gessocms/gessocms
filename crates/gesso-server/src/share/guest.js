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

    function thread({ id, resolved, messages }) {
      const box = make('article', '', { className: resolved ? 'thread resolved' : 'thread' });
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

    // One form serves for both: it moves below the thread that is answered.
    function answer(box, reply, id) {
      home();
      const cancel = make('button', words.cancel, { type: 'button', className: 'cancel' });
      cancel.addEventListener('click', () => {
        home();
        reply.focus();
      });
      form.dataset.thread = id;
      form.append(cancel);
      reply.hidden = true;
      box.append(form);
      form.elements[form.elements.name.value ? 'body' : 'name'].focus();
    }

    function home() {
      form.querySelector('.cancel')?.remove();
      for (const button of list.querySelectorAll('.reply')) button.hidden = false;
      delete form.dataset.thread;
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
          body: JSON.stringify({ path, name: name.value, body: body.value, thread: form.dataset.thread }),
        });
        home();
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
