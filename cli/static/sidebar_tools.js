// Navigator sidebar helpers on top of sidebar_size.js (mode, options) and
// sidebar_layout.js (order, groups):
//
//   search   wide sidebar: #sidebar-search filters the apps by name, description
//            or address. Enter opens the first match, Arrow Down moves into the
//            list, Escape clears. neo.js sends "/" here.
//   recent   wide sidebar, option "recent": copies of the last apps opened
//            (not the open one) above the list. Kept per browser. neo.js marks
//            every copy active and fires `neo:service-opened`.
//   tooltip  icon column on a computer: the name and description show at once
//            on hover, in place of the slow browser tooltip.
(function (root, factory) {
  var api = factory((root && root.NeoUtil) || require('./neo_util.js'));
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root && root.document) {
    root.NeoSidebarTools = api;
    api.autostart(root);
  }
})(typeof window !== 'undefined' ? window : null, function (NeoUtil) {
  'use strict';

  var RECENT_KEY = 'neo-sidebar-recent-v1';
  var RECENT_KEEP = 8;
  var RECENT_SHOW = 3;

  // --- Model (pure; covered by sidebar_tools.test.js) ---

  /** True when every word of `query` is in one of `fields` (case-insensitive). */
  function matches(query, fields) {
    var words = String(query || '').toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length) return true;
    var hay = fields.filter(Boolean).join(' ').toLowerCase();
    return words.every(function (w) { return hay.indexOf(w) >= 0; });
  }

  /** `name` first, without duplicates or junk, at most `keep` entries. */
  function pushRecent(list, name, keep) {
    var out = [name];
    (Array.isArray(list) ? list : []).forEach(function (n) {
      if (typeof n === 'string' && n && out.indexOf(n) < 0) out.push(n);
    });
    return out.slice(0, keep || RECENT_KEEP);
  }

  /** The first `n` recent names that exist and are not the open app. */
  function pickRecent(list, active, available, n) {
    return (Array.isArray(list) ? list : []).filter(function (name) {
      return name !== active && available.indexOf(name) >= 0;
    }).slice(0, n);
  }

  var model = { matches: matches, pushRecent: pushRecent, pickRecent: pickRecent };

  // --- DOM ---

  var win = null;
  var doc = null;
  var storage = NeoUtil.store('local');

  function $(id) {
    return doc.getElementById(id);
  }

  function sidebar() {
    return $('sidebar');
  }

  function isWide() {
    var sb = sidebar();
    return !!sb && sb.getAttribute('data-mode') === 'wide';
  }

  /** Sidebar items rendered from the server (not the recent copies). */
  function items() {
    var c = $('nav-services');
    return c ? Array.prototype.slice.call(c.querySelectorAll('.svc-btn[data-name]')) : [];
  }

  function text(el, sel) {
    var t = el.querySelector(sel);
    return t ? t.textContent.trim() : '';
  }

  // Search

  function query() {
    var input = $('sidebar-search');
    return input && isWide() ? input.value.trim() : '';
  }

  function applySearch() {
    var sb = sidebar();
    if (!sb) return;
    var q = query();
    var any = false;
    items().forEach(function (el) {
      var hit = matches(q, [el.getAttribute('data-name'), text(el, '.svc-tagline'), el.getAttribute('data-sub')]);
      el.classList.toggle('neo-search-miss', !hit);
      if (hit) any = true;
    });
    if (q) sb.setAttribute('data-search', 'on');
    else sb.removeAttribute('data-search');
    var empty = $('sidebar-search-empty');
    if (empty) empty.classList.toggle('hidden', !q || any);
    renderRecent();
  }

  function firstHit() {
    return items().filter(function (el) { return !el.classList.contains('neo-search-miss'); })[0] || null;
  }

  function bindSearch() {
    var input = $('sidebar-search');
    if (!input) return;
    input.addEventListener('input', applySearch);
    input.addEventListener('keydown', function (e) {
      if (e.key === 'Enter') {
        var hit = firstHit();
        if (hit) {
          e.preventDefault();
          hit.click();
          input.value = '';
          applySearch();
          input.blur();
        }
      } else if (e.key === 'ArrowDown') {
        var first = firstHit();
        if (first) {
          e.preventDefault();
          first.focus();
        }
      } else if (e.key === 'Escape') {
        e.stopPropagation(); // not the phone drawer's Escape
        input.value = '';
        applySearch();
        input.blur();
      }
    });
  }

  // Recent

  function activeName() {
    var a = doc.querySelector('#nav-services .svc-btn.active');
    return a ? a.getAttribute('data-name') : null;
  }

  function renderRecent() {
    var box = $('sidebar-recent');
    var list = $('sidebar-recent-items');
    var sb = sidebar();
    if (!box || !list || !sb) return;
    var on = isWide() && sb.getAttribute('data-recent') === 'true' && !query();
    var byName = {};
    items().forEach(function (el) { byName[el.getAttribute('data-name')] = el; });
    var names = on ? pickRecent(storage.getJson(RECENT_KEY, []), activeName(), Object.keys(byName), RECENT_SHOW) : [];
    list.textContent = '';
    names.forEach(function (name) {
      var copy = byName[name].cloneNode(true);
      copy.removeAttribute('data-node-id');
      copy.removeAttribute('id');
      copy.classList.remove('active', 'text-primary-content', 'neo-dragging', 'neo-search-miss');
      copy.classList.add('neo-recent-item');
      list.appendChild(copy);
    });
    box.classList.toggle('hidden', names.length === 0);
  }

  function bindRecent() {
    doc.addEventListener('neo:service-opened', function (e) {
      var name = e.detail && e.detail.name;
      if (!name) return;
      storage.setJson(RECENT_KEY, pushRecent(storage.getJson(RECENT_KEY, []), name, RECENT_KEEP));
      renderRecent();
    });
  }

  // Tooltip

  var tip = null;
  var tipFor = null;
  var hoverQuery = null;

  function tooltipsOn() {
    return !isWide() && !!hoverQuery && hoverQuery.matches && !doc.body.classList.contains('neo-sidebar-dragging');
  }

  function hideTip() {
    tipFor = null;
    if (tip) tip.classList.remove('is-shown');
  }

  function showTip(el) {
    if (!tip) {
      tip = doc.createElement('div');
      tip.id = 'neo-sidebar-tip';
      tip.setAttribute('role', 'tooltip');
      doc.body.appendChild(tip);
    }
    // The browser tooltip would show a second label a second later.
    if (el.hasAttribute('title')) {
      el.setAttribute('data-neo-title', el.getAttribute('title'));
      el.removeAttribute('title');
    }
    var name;
    var sub;
    if (el.classList.contains('neo-group-tile')) {
      name = el.getAttribute('aria-label') || 'Group';
      sub = text(el, '.neo-group-count') + ' apps. Right-click to rename.';
    } else {
      name = text(el, '.svc-name') || el.getAttribute('data-name') || '';
      sub = text(el, '.svc-tagline');
    }
    tip.textContent = '';
    var strong = doc.createElement('strong');
    strong.textContent = name;
    tip.appendChild(strong);
    if (sub) {
      var span = doc.createElement('span');
      span.textContent = sub;
      tip.appendChild(span);
    }
    var r = el.getBoundingClientRect();
    var sb = sidebar().getBoundingClientRect();
    tip.style.left = sb.right + 8 + 'px';
    tip.style.top = r.top + r.height / 2 + 'px';
    tip.classList.add('is-shown');
    tipFor = el;
  }

  /** Back to the browser tooltip (it shows the address) in the wide sidebar. */
  function restoreTitles() {
    doc.querySelectorAll('#sidebar [data-neo-title]').forEach(function (el) {
      el.setAttribute('title', el.getAttribute('data-neo-title'));
      el.removeAttribute('data-neo-title');
    });
  }

  function bindTooltip() {
    var sb = sidebar();
    if (!sb) return;
    try { hoverQuery = win.matchMedia('(hover: hover) and (min-width: 768px)'); } catch (_) { hoverQuery = null; }
    sb.addEventListener('mouseover', function (e) {
      var el = e.target.closest && e.target.closest('.svc-btn, .neo-group-tile');
      if (!el || !tooltipsOn()) { hideTip(); return; }
      if (el !== tipFor) showTip(el);
    });
    sb.addEventListener('mouseleave', hideTip);
    sb.addEventListener('pointerdown', hideTip);
    var scroll = $('sidebar-scroll');
    if (scroll) scroll.addEventListener('scroll', hideTip, { passive: true });
  }

  function autostart(w) {
    win = w;
    doc = w.document;
    NeoUtil.onReady(doc, function () {
      bindSearch();
      bindRecent();
      bindTooltip();
      doc.addEventListener('neo:sidebar-view', function () {
        hideTip();
        if (isWide()) restoreTitles();
        applySearch();
      });
      doc.body.addEventListener('htmx:afterSwap', function (evt) {
        var t = evt.detail && evt.detail.target;
        if (t && t.id === 'nav-services') applySearch();
      });
      applySearch();
    });
  }

  return { model: model, autostart: autostart, RECENT_KEY: RECENT_KEY };
});
