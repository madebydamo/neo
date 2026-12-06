// Helpers shared by every page's scripts. Loaded first, so it must not touch document.body at load time.
(function (root, factory) {
  var api = factory();
  if (root) {
    root.NeoUtil = api;
    root.neoToast = api.toast;
    if (root.document) api.wireHooks(root.document);
  }
  if (typeof module === 'object' && module.exports) module.exports = api;
})(typeof window !== 'undefined' ? window : null, function () {
  /** Escape text for HTML body and attribute contexts. */
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  /** Transient alert in #toast-host; type: 'success'|'error'|'info'|'warning'. */
  function toast(message, type) {
    var host = document.getElementById('toast-host');
    if (!host) return;
    var kind = type || 'info';
    var alertClass =
      kind === 'success'
        ? 'alert-success'
        : kind === 'error'
          ? 'alert-error'
          : kind === 'warning'
            ? 'alert-warning'
            : 'alert-info';
    var el = document.createElement('div');
    el.className = 'alert ' + alertClass + ' shadow-lg text-sm max-w-sm';
    el.setAttribute('role', 'status');

    var msg = document.createElement('span');
    msg.textContent = String(message == null ? '' : message);
    el.appendChild(msg);

    var dismiss = document.createElement('button');
    dismiss.type = 'button';
    dismiss.className = 'btn btn-ghost btn-xs btn-circle';
    dismiss.setAttribute('aria-label', 'Dismiss');
    dismiss.textContent = '✕';
    dismiss.addEventListener('click', function () {
      if (el.parentNode) el.parentNode.removeChild(el);
    });
    el.appendChild(dismiss);

    host.appendChild(el);
    setTimeout(function () {
      if (el.parentNode) el.parentNode.removeChild(el);
    }, 4000);
  }

  /** 'local' | 'session' storage that never throws (private windows, blocked data): reads fall back, writes drop. */
  function store(kind, win) {
    function area() {
      return (win || window)[kind + 'Storage'];
    }
    function get(key) {
      try {
        return area().getItem(key);
      } catch (e) {
        return null;
      }
    }
    function set(key, value) {
      try {
        area().setItem(key, value);
      } catch (e) {}
    }
    return {
      get: get,
      set: set,
      remove: function (key) {
        try {
          area().removeItem(key);
        } catch (e) {}
      },
      getJson: function (key, fallback) {
        try {
          var raw = get(key);
          return raw ? JSON.parse(raw) : fallback;
        } catch (e) {
          return fallback;
        }
      },
      setJson: function (key, value) {
        set(key, JSON.stringify(value));
      },
    };
  }

  /** Run fn once the document is parsed (right away when it already is). */
  function onReady(doc, fn) {
    if (doc.readyState === 'loading') doc.addEventListener('DOMContentLoaded', fn);
    else fn();
  }

  /** Mark a home-screen launch; call it from a script at the end of the body. */
  function markStandalone() {
    try {
      var standalone =
        window.navigator.standalone === true ||
        window.matchMedia('(display-mode: standalone)').matches ||
        window.matchMedia('(display-mode: fullscreen)').matches ||
        window.matchMedia('(display-mode: minimal-ui)').matches;
      if (!standalone) return;
      document.documentElement.classList.add('neo-standalone');
      if (document.body) document.body.classList.add('neo-standalone');
    } catch (e) {}
  }

  /** False without a pane. Callers do not confirm: the leave guard in configuration.js asks about unsaved edits. */
  function reloadPane() {
    var pane = document.getElementById('options-pane');
    var url = pane && pane.dataset && pane.dataset.loadUrl;
    if (!url || typeof htmx === 'undefined') return false;
    htmx.ajax('GET', url, { target: '#config-content', swap: 'innerHTML' });
    return true;
  }

  /** Rejects with the server's `error` field, or `<fallback> (<status>).` for any other failure. */
  function readJson(res, fallback) {
    var generic = (fallback || 'Request failed') + ' (' + res.status + ').';
    return res.json().then(
      function (j) {
        if (!res.ok) throw new Error((j && j.error) || generic);
        return j;
      },
      function () {
        throw new Error(generic);
      }
    );
  }

  /** Seconds as m:ss, or h:mm:ss from an hour on. */
  function clockText(sec) {
    sec = Math.max(0, Math.floor(sec || 0));
    var h = Math.floor(sec / 3600);
    var m = Math.floor((sec % 3600) / 60);
    var s = sec % 60;
    var ss = (s < 10 ? '0' : '') + s;
    if (h) return h + ':' + (m < 10 ? '0' : '') + m + ':' + ss;
    return m + ':' + ss;
  }

  /** True when every word of query is in text (case-insensitive); an empty query matches. */
  function matchesWords(query, text) {
    var words = String(query || '').toLowerCase().split(/\s+/).filter(Boolean);
    var hay = String(text || '').toLowerCase();
    return words.every(function (w) {
      return hay.indexOf(w) >= 0;
    });
  }

  /** POST body as JSON (fetch Response promise); headers adds to Content-Type. */
  function postJson(url, body, headers) {
    return fetch(url, {
      method: 'POST',
      credentials: 'same-origin',
      headers: Object.assign({ 'Content-Type': 'application/json' }, headers),
      body: JSON.stringify(body),
    });
  }

  /** run() every ms (number or function) while the tab is visible and alive() holds; kick() runs now. */
  function poller(opts) {
    var win = opts.win || window;
    var timer = null;
    function stop() {
      if (timer) win.clearTimeout(timer);
      timer = null;
    }
    function schedule() {
      stop();
      if (win.document.visibilityState === 'hidden') return;
      if (opts.alive && !opts.alive()) return;
      timer = win.setTimeout(kick, typeof opts.ms === 'function' ? opts.ms() : opts.ms);
    }
    function kick() {
      stop();
      opts.run();
      schedule();
    }
    return { kick: kick, schedule: schedule, stop: stop };
  }

  /** Did an htmx swap into this target replace the page content or the option pane? */
  function isContentSwap(target) {
    return (
      target.id === 'config-content' ||
      !!(target.closest && target.closest('#config-content') && target.id === 'options-pane')
    );
  }

  /** props: class, text, attrs {name: value}, on {event: fn}, else element properties; empty children skipped. */
  function h(tag, props, ...children) {
    var el = document.createElement(tag);
    Object.keys(props || {}).forEach(function (k) {
      var v = props[k];
      if (k === 'class') el.className = v;
      else if (k === 'text') el.textContent = v;
      else if (k === 'attrs') Object.keys(v).forEach(function (a) { el.setAttribute(a, v[a]); });
      else if (k === 'on') Object.keys(v).forEach(function (e) { el.addEventListener(e, v[e]); });
      else el[k] = v;
    });
    children.forEach(function (c) {
      if (c) el.appendChild(c);
    });
    return el;
  }

  /**
   * In-page window.confirm / alert / prompt that browser-driving agents can answer. A first paragraph
   * followed by a blank line is the title. opts: message, okLabel, cancelLabel, cancel (false: no Cancel),
   * danger, input (show a text field). Resolves true / false, or with input the text / null.
   */
  function dialog(opts) {
    opts = opts || {};
    var doc = document;
    var paras = String(opts.message == null ? '' : opts.message).split(/\n\s*\n/);
    var title = paras.length > 1 ? paras.shift() : '';
    var asks = opts.input != null;
    return new Promise(function (resolve) {
      var settled = false;
      var dlg;
      function done(ok) {
        if (settled) return;
        settled = true;
        if (dlg.open) dlg.close();
        dlg.remove();
        if (asks) resolve(ok ? field.value : null);
        else resolve(ok);
      }
      var field = asks
        ? h('input', { type: 'text', class: 'input input-bordered input-sm w-full mt-3', value: String(opts.input), attrs: { 'aria-label': title || paras.join(' ') } })
        : null;
      var cancel = opts.cancel === false
        ? null
        : h('button', { type: 'button', class: 'btn btn-sm btn-ghost', text: opts.cancelLabel || 'Cancel', attrs: { 'data-neo-dialog': 'cancel' }, on: { click: function () { done(false); } } });
      var ok = h('button', {
        type: 'submit',
        class: 'btn btn-sm ' + (opts.danger ? 'btn-error' : 'btn-primary'),
        text: opts.okLabel || 'OK',
        attrs: { 'data-neo-dialog': 'ok' },
      });
      var box = h(
        'form',
        { class: 'modal-box max-w-md', attrs: { method: 'dialog' }, on: { submit: function (e) { e.preventDefault(); done(true); } } },
        title ? h('h3', { class: 'font-bold text-lg mb-2', text: title }) : null,
        h('p', { class: 'text-sm whitespace-pre-line', text: paras.join('\n\n') }),
        field,
        h('div', { class: 'modal-action' }, cancel, ok)
      );
      dlg = h(
        'dialog',
        { class: 'modal modal-bottom sm:modal-middle', attrs: { role: 'alertdialog', 'data-neo-dialog': '' } },
        box,
        h('div', { class: 'modal-backdrop', on: { click: function () { done(opts.cancel === false); } } })
      );
      // Escape: the browser fires cancel, then close.
      dlg.addEventListener('cancel', function (e) {
        e.preventDefault();
        done(opts.cancel === false);
      });
      doc.body.appendChild(dlg);
      if (dlg.showModal) dlg.showModal();
      else dlg.setAttribute('open', '');
      (field || ok).focus();
      if (field) field.select();
    });
  }

  function confirm(message, opts) {
    return dialog(Object.assign({}, opts, { message: message }));
  }

  function alert(message, opts) {
    return dialog(Object.assign({}, opts, { message: message, cancel: false })).then(function () {});
  }

  function prompt(message, value, opts) {
    return dialog(Object.assign({}, opts, { message: message, input: value == null ? '' : value }));
  }

  /** fn(htmx:confirm detail) → true/undefined passes, false drops, or a Promise<boolean>; runs before hx-confirm. */
  var requestGuards = [];
  function guardRequests(fn) {
    requestGuards.push(fn);
  }

  /** Run checks in order: true / false when all answer at once, else a Promise. */
  function runChecks(checks) {
    for (var i = 0; i < checks.length; i++) {
      var r = checks[i]();
      if (r === false) return false;
      if (r && typeof r.then === 'function') {
        var rest = checks.slice(i + 1);
        return r.then(function (ok) {
          return ok ? runChecks(rest) : false;
        });
      }
    }
    return true;
  }

  function confirmLabel(elt) {
    if (!elt || !elt.getAttribute) return 'OK';
    var own = elt.getAttribute('data-neo-confirm-ok');
    if (own) return own;
    var text = (elt.textContent || '').replace(/\s+/g, ' ').trim();
    if (text && text.length <= 32) return text;
    return elt.getAttribute('aria-label') || elt.getAttribute('title') || 'OK';
  }

  /** Red OK button: destructive buttons, or a question about deleting or erasing. */
  function confirmDanger(elt, question) {
    if (elt && elt.closest && elt.closest('.btn-error, [class*="text-error"]')) return true;
    return /cannot be undone|delete|erase|discard/i.test(question || '');
  }

  /** issueRequest(true) sends the request without htmx asking again. */
  function onHtmxConfirm(e) {
    var d = e.detail || {};
    var checks = requestGuards.map(function (g) {
      return function () {
        return g(d);
      };
    });
    if (d.question) {
      checks.push(function () {
        return confirm(d.question, { okLabel: confirmLabel(d.elt), danger: confirmDanger(d.elt, d.question) });
      });
    }
    var r = runChecks(checks);
    if (r === true) return;
    e.preventDefault();
    if (r === false) return;
    r.then(function (ok) {
      if (ok) d.issueRequest(true);
    });
  }

  /** Copy text to the clipboard; the button says "Copied" for a moment. */
  function copy(text, button, win) {
    win = win || window;
    var clip = win.navigator && win.navigator.clipboard;
    if (!clip) return;
    if (button.neoCopyLabel == null) button.neoCopyLabel = button.textContent;
    clip.writeText(text).then(function () {
      button.textContent = 'Copied';
      win.setTimeout(function () {
        button.textContent = button.neoCopyLabel;
      }, 1500);
    }, function () {});
  }

  function copyText(doc, button) {
    var src = doc.getElementById(button.getAttribute('data-neo-copy'));
    if (src) copy(src.textContent.trim(), button, doc.defaultView);
  }

  /**
   * Delegated markup hooks (swapped-in content too):
   * - [data-neo-reload]: click reloads the page.
   * - [data-neo-scroll-to="<id>"]: smooth scroll without changing the URL hash.
   * - img[data-neo-icon-fallback]: a broken icon hides and shows its next sibling.
   * - [data-neo-copy="<id>"]: copies that element's text; the button says "Copied".
   * - [data-neo-remove-closest="<selector>"]: removes the closest match (e.g. Cancel of an inline form).
   * - hx-confirm: an in-page dialog (onHtmxConfirm); OK reads data-neo-confirm-ok, else the button's text.
   */
  function wireHooks(doc) {
    doc.addEventListener('htmx:confirm', onHtmxConfirm);
    doc.addEventListener('click', function (e) {
      var t = e.target;
      if (!t || !t.closest) return;
      if (t.closest('[data-neo-reload]')) {
        doc.defaultView.location.reload();
        return;
      }
      var link = t.closest('[data-neo-scroll-to]');
      if (link) {
        e.preventDefault();
        var target = doc.getElementById(link.getAttribute('data-neo-scroll-to'));
        if (target) target.scrollIntoView({ behavior: 'smooth', block: 'start' });
        return;
      }
      var copy = t.closest('[data-neo-copy]');
      if (copy) {
        copyText(doc, copy);
        return;
      }
      var remover = t.closest('[data-neo-remove-closest]');
      if (remover) {
        var gone = remover.closest(remover.getAttribute('data-neo-remove-closest'));
        if (gone) gone.remove();
      }
    });
    // error does not bubble: listen in the capture phase.
    doc.addEventListener(
      'error',
      function (e) {
        var img = e.target;
        if (!img || img.tagName !== 'IMG' || !img.hasAttribute('data-neo-icon-fallback')) return;
        img.style.display = 'none';
        if (img.nextElementSibling) img.nextElementSibling.style.display = 'flex';
      },
      true
    );
  }

  return {
    wireHooks: wireHooks,
    esc: esc,
    toast: toast,
    store: store,
    onReady: onReady,
    markStandalone: markStandalone,
    reloadPane: reloadPane,
    readJson: readJson,
    postJson: postJson,
    poller: poller,
    copy: copy,
    matchesWords: matchesWords,
    clockText: clockText,
    isContentSwap: isContentSwap,
    h: h,
    dialog: dialog,
    confirm: confirm,
    alert: alert,
    prompt: prompt,
    guardRequests: guardRequests,
    runChecks: runChecks,
    confirmLabel: confirmLabel,
  };
});
