import { find, pagesOf } from './find.mjs';

(function () {
  var root = document.getElementById('docs-search');
  if (!root) return;

  var input = root.querySelector('input');
  var list = root.querySelector('[data-results]');
  var indexUrl = root.getAttribute('data-index');
  if (!input || !list || !indexUrl) return;

  var mac = /Mac|iPhone|iPad/.test(navigator.platform);
  var key = root.querySelector('[data-key]');
  if (key) { key.textContent = mac ? '⌘K' : 'Ctrl K'; key.hidden = false; }

  var docs = null;
  var timer = 0;

  function get(url) {
    return fetch(url, { credentials: 'same-origin' }).then(function (res) {
      if (!res.ok) throw new Error('index');
      return res.text();
    });
  }

  /* Once: the box is entered, and somebody types, while it still loads. */
  function load() {
    docs = docs || Promise.all([get(indexUrl), get(root.getAttribute('data-topics'))]).then(function (got) {
      return pagesOf(JSON.parse(got[0]), got[1]);
    });
    docs.catch(function () { docs = null; });
    return docs;
  }

  function safeHref(url) {
    if (typeof url !== 'string' || !url) return '';
    try {
      var parsed = new URL(url, location.origin);
      if (parsed.origin !== location.origin) return '';
      return parsed.pathname + parsed.search + parsed.hash;
    } catch (e) {
      return '';
    }
  }

  function render(hits) {
    list.textContent = '';
    if (!hits.length) {
      var empty = document.createElement('p');
      empty.className = 'search-empty';
      empty.textContent = 'No matching pages.';
      list.appendChild(empty);
      list.hidden = false;
      return;
    }
    var ul = document.createElement('ul');
    ul.className = 'search-hits';
    hits.forEach(function (hit) {
      var href = safeHref(hit.url);
      if (!href) return;
      var li = document.createElement('li');
      var a = document.createElement('a');
      a.href = href;
      var title = document.createElement('strong');
      title.textContent = hit.section ? hit.title + ' › ' + hit.section : hit.title;
      a.appendChild(title);
      if (hit.snippet) {
        var excerpt = document.createElement('span');
        excerpt.textContent = hit.snippet;
        a.appendChild(excerpt);
      }
      li.appendChild(a);
      ul.appendChild(li);
    });
    list.appendChild(ul);
    list.hidden = false;
  }

  function search(query) {
    if (!query.trim()) {
      list.hidden = true;
      list.textContent = '';
      return;
    }
    load().then(function (pages) {
      /* Somebody typed on while the index was loading. */
      if (input.value === query) render(find(pages, query));
    }).catch(function () {
      list.textContent = '';
      var err = document.createElement('p');
      err.className = 'search-empty';
      err.textContent = 'Search index unavailable.';
      list.appendChild(err);
      list.hidden = false;
    });
  }

  input.addEventListener('input', function () {
    clearTimeout(timer);
    var query = input.value;
    timer = setTimeout(function () { search(query); }, 60);
  });

  input.addEventListener('focus', function () {
    if (input.value.trim()) search(input.value);
    else load().catch(function () {});
  });

  document.addEventListener('keydown', function (event) {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      input.focus();
      input.select();
    }
    if (event.key === 'Escape') {
      list.hidden = true;
      if (document.activeElement === input) input.blur();
    }
  });

  /* The arrows go through what was found, like Tab. */
  root.addEventListener('keydown', function (event) {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    var stops = [input].concat(Array.from(list.querySelectorAll('a')));
    var next = stops[stops.indexOf(document.activeElement) + (event.key === 'ArrowDown' ? 1 : -1)];
    if (!next || list.hidden) return;
    event.preventDefault();
    next.focus();
  });
  input.addEventListener('keydown', function (event) {
    var first = list.querySelector('a');
    if (event.key === 'Enter' && first && !list.hidden) first.click();
  });

  document.addEventListener('click', function (event) {
    if (!root.contains(event.target)) list.hidden = true;
  });
})();
