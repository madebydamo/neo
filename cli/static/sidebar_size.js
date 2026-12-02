// Navigator sidebar view: width, mode and display options.
//
//   rail  the slim icon column (4rem)
//   wide  icons with the service name, a search box and the options below
//
// Computers (md+) and phones keep their own mode: a computer starts as the
// rail, the phone drawer starts wide. On a computer, drag the right edge
// (#sidebar-resizer): below SNAP_PX the sidebar snaps to the rail, above it
// becomes wide. Double-click the edge or click the footer button
// (#sidebar-mode) to switch; arrow keys on the focused edge step the width.
//
// Options for the wide sidebar (footer buttons, off by default):
//   taglines  the one-line description under each name
//   recent    the last apps you opened, above the list (sidebar_tools.js)
//
// Kept per browser (localStorage): it depends on the screen, so it does not
// follow the user to other devices like the order does. #sidebar carries the
// result as data-mode / data-taglines / data-recent for neo.css, and every
// change fires `neo:sidebar-view` on the document.
(function (root, factory) {
  var api = factory((root && root.NeoUtil) || require('./neo_util.js'));
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root && root.document) {
    root.NeoSidebarSize = api;
    api.autostart(root);
  }
})(typeof window !== 'undefined' ? window : null, function (NeoUtil) {
  'use strict';

  var STORAGE_KEY = 'neo-sidebar-size-v1';
  var RAIL_PX = 64;
  var MIN_WIDE_PX = 168;
  var MAX_WIDE_PX = 360;
  var DEFAULT_WIDE_PX = 232;
  var SNAP_PX = (RAIL_PX + MIN_WIDE_PX) / 2;
  var KEY_STEP_PX = 16;
  var OPTIONS = ['taglines', 'recent'];
  var COMPUTER_QUERY = '(min-width: 768px)';

  // --- Model (pure; covered by sidebar_size.test.js) ---

  function clampWide(px) {
    var n = Math.round(Number(px));
    if (!isFinite(n)) return DEFAULT_WIDE_PX;
    return Math.min(MAX_WIDE_PX, Math.max(MIN_WIDE_PX, n));
  }

  /**
   * A stored value as { mode, width, phone, taglines, recent }: mode is the
   * computer mode, phone the phone drawer's, width the computer's wide width.
   */
  function normalize(raw) {
    var r = raw && typeof raw === 'object' ? raw : {};
    var s = {
      mode: r.mode === 'wide' ? 'wide' : 'rail',
      width: r.width === undefined ? DEFAULT_WIDE_PX : clampWide(r.width),
      phone: r.phone === 'rail' ? 'rail' : 'wide',
    };
    OPTIONS.forEach(function (k) { s[k] = r[k] === true; });
    return s;
  }

  function with_(state, patch) {
    var s = normalize(state);
    Object.keys(patch).forEach(function (k) { s[k] = patch[k]; });
    return s;
  }

  /** State for a sidebar dragged to `px`; the rail keeps the last wide width. */
  function fromDrag(state, px) {
    var s = normalize(state);
    if (px < SNAP_PX) return with_(s, { mode: 'rail' });
    return with_(s, { mode: 'wide', width: clampWide(px) });
  }

  /** Switch the computer mode, or the phone mode when `phone` is true. */
  function toggle(state, phone) {
    var s = normalize(state);
    var key = phone ? 'phone' : 'mode';
    var patch = {};
    patch[key] = s[key] === 'wide' ? 'rail' : 'wide';
    return with_(s, patch);
  }

  function toggleOption(state, name) {
    var s = normalize(state);
    if (OPTIONS.indexOf(name) < 0) return s;
    var patch = {};
    patch[name] = !s[name];
    return with_(s, patch);
  }

  /** Arrow key on the edge: grow or shrink by `dir` steps (snaps like a drag). */
  function step(state, dir) {
    var s = normalize(state);
    var now = s.mode === 'wide' ? s.width : RAIL_PX;
    var next = now + dir * KEY_STEP_PX;
    if (s.mode === 'rail' && dir > 0) next = Math.max(next, MIN_WIDE_PX);
    if (s.mode === 'wide' && dir < 0 && now <= MIN_WIDE_PX) next = RAIL_PX;
    return fromDrag(s, next);
  }

  var model = {
    normalize: normalize,
    fromDrag: fromDrag,
    toggle: toggle,
    toggleOption: toggleOption,
    step: step,
    clampWide: clampWide,
  };

  // --- DOM ---

  var win = null;
  var doc = null;
  var storage = NeoUtil.store('local');
  var state = normalize(null);
  var computer = null; // MediaQueryList for md+

  function isPhone() {
    return !!computer && !computer.matches;
  }

  function setPressed(id, on, onLabel, offLabel) {
    var btn = doc.getElementById(id);
    if (!btn) return;
    var label = on ? onLabel : offLabel;
    btn.setAttribute('title', label);
    btn.setAttribute('aria-label', label);
    btn.setAttribute('aria-pressed', on ? 'true' : 'false');
  }

  function apply(s) {
    state = s;
    var sb = doc.getElementById('sidebar');
    if (!sb) return;
    var mode = isPhone() ? s.phone : s.mode;
    var wide = mode === 'wide';
    sb.setAttribute('data-mode', mode);
    sb.setAttribute('data-taglines', s.taglines ? 'true' : 'false');
    sb.setAttribute('data-recent', s.recent ? 'true' : 'false');
    sb.style.setProperty('--neo-sidebar-w', s.width + 'px');
    setPressed('sidebar-mode', wide, 'Hide names', 'Show names');
    setPressed('sidebar-opt-taglines', s.taglines, 'Hide descriptions', 'Show descriptions');
    setPressed('sidebar-opt-recent', s.recent, 'Hide recently used', 'Show recently used');
    var edge = doc.getElementById('sidebar-resizer');
    if (edge) {
      edge.setAttribute('aria-valuemin', String(RAIL_PX));
      edge.setAttribute('aria-valuemax', String(MAX_WIDE_PX));
      edge.setAttribute('aria-valuenow', String(s.mode === 'wide' ? s.width : RAIL_PX));
    }
    var evt;
    try {
      evt = new win.CustomEvent('neo:sidebar-view', { detail: { mode: mode, state: s } });
    } catch (_) {
      return;
    }
    doc.dispatchEvent(evt);
  }

  function commit(s) {
    apply(s);
    storage.setJson(STORAGE_KEY, s);
  }

  function bindResizer() {
    var edge = doc.getElementById('sidebar-resizer');
    var sb = doc.getElementById('sidebar');
    if (!edge || !sb) return;
    var start = null; // state when the drag began

    edge.addEventListener('pointerdown', function (e) {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation(); // not a sidebar_layout drag
      start = state;
      try { edge.setPointerCapture(e.pointerId); } catch (_) {}
      // Iframes swallow pointer events: the viewer must not catch the drag.
      doc.body.classList.add('neo-sidebar-resizing');
    });
    edge.addEventListener('pointermove', function (e) {
      if (!start) return;
      apply(fromDrag(start, e.clientX - sb.getBoundingClientRect().left));
    });
    function end() {
      if (!start) return;
      start = null;
      doc.body.classList.remove('neo-sidebar-resizing');
      commit(state);
    }
    edge.addEventListener('pointerup', end);
    edge.addEventListener('pointercancel', end);
    edge.addEventListener('lostpointercapture', end);
    edge.addEventListener('dblclick', function () { commit(toggle(state, false)); });
    edge.addEventListener('keydown', function (e) {
      var dir = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        commit(toggle(state, false));
      } else if (dir) {
        e.preventDefault();
        commit(step(state, dir));
      }
    });
  }

  function bindButtons() {
    var btn = doc.getElementById('sidebar-mode');
    if (btn) btn.addEventListener('click', function () { commit(toggle(state, isPhone())); });
    OPTIONS.forEach(function (name) {
      var opt = doc.getElementById('sidebar-opt-' + name);
      if (opt) opt.addEventListener('click', function () { commit(toggleOption(state, name)); });
    });
  }

  function autostart(w) {
    win = w;
    doc = w.document;
    try { computer = w.matchMedia(COMPUTER_QUERY); } catch (_) { computer = null; }
    // Before the first paint (the script runs after the aside): no rail-to-wide jump.
    apply(normalize(storage.getJson(STORAGE_KEY, null)));
    NeoUtil.onReady(doc, function () {
      bindResizer();
      bindButtons();
    });
    if (computer && computer.addEventListener) {
      computer.addEventListener('change', function () { apply(state); });
    }
    // Another tab of this browser changed it.
    win.addEventListener('storage', function (e) {
      if (e.key === STORAGE_KEY) apply(normalize(storage.getJson(STORAGE_KEY, null)));
    });
  }

  function current() {
    return state;
  }

  return {
    model: model,
    autostart: autostart,
    current: current,
    STORAGE_KEY: STORAGE_KEY,
    RAIL_PX: RAIL_PX,
    MIN_WIDE_PX: MIN_WIDE_PX,
    MAX_WIDE_PX: MAX_WIDE_PX,
  };
});
