(function () {
  'use strict';

  var root = document.getElementById('docs-search');
  if (!root) return;

  var input = root.querySelector('input');
  var list = root.querySelector('[data-results]');
  var indexUrl = root.getAttribute('data-index');
  if (!input || !list || !indexUrl) return;

  var docs = null;
  var timer = 0;

  function load() {
    if (docs) return Promise.resolve(docs);
    return fetch(indexUrl, { credentials: 'same-origin' }).then(function (res) {
      if (!res.ok) throw new Error('index');
      return res.json();
    }).then(function (data) {
      docs = Array.isArray(data) ? data : [];
      return docs;
    });
  }

  function tokens(query) {
    return query.toLowerCase().trim().split(/\s+/).filter(Boolean);
  }

  function score(item, toks) {
    var title = String(item.title || '').toLowerCase();
    var desc = String(item.description || '').toLowerCase();
    var body = String(item.body || '').toLowerCase();
    var path = String(item.path || '').toLowerCase();
    var total = 0;
    for (var i = 0; i < toks.length; i++) {
      var token = toks[i];
      if (title.indexOf(token) !== -1) total += 8;
      else if (path.indexOf(token) !== -1) total += 5;
      else if (desc.indexOf(token) !== -1) total += 4;
      else if (body.indexOf(token) !== -1) total += 1;
      else return 0;
    }
    if (title === toks.join(' ')) total += 12;
    return total;
  }

  function snippet(body, toks) {
    var text = String(body || '').replace(/\s+/g, ' ').trim();
    if (!text) return '';
    var lower = text.toLowerCase();
    var idx = -1;
    for (var i = 0; i < toks.length; i++) {
      idx = lower.indexOf(toks[i]);
      if (idx !== -1) break;
    }
    if (idx < 0) idx = 0;
    var start = Math.max(0, idx - 40);
    var slice = text.slice(start, start + 140);
    if (start > 0) slice = '\u2026' + slice;
    if (start + 140 < text.length) slice += '\u2026';
    return slice;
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
      title.textContent = hit.title;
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
    var toks = tokens(query);
    if (!toks.length) {
      list.hidden = true;
      list.textContent = '';
      return;
    }
    load().then(function (data) {
      render(data.map(function (item) {
        return { item: item, s: score(item, toks) };
      }).filter(function (row) {
        return row.s > 0;
      }).sort(function (a, b) {
        return b.s - a.s;
      }).slice(0, 8).map(function (row) {
        return {
          url: row.item.url,
          title: row.item.title || row.item.path || 'Untitled',
          snippet: snippet(row.item.body || row.item.description || '', toks)
        };
      }));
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
    else load();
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

  document.addEventListener('click', function (event) {
    if (!root.contains(event.target)) list.hidden = true;
  });
})();
