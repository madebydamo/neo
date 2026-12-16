(function (root) {
  'use strict';

  var OPEN_URL = '/access/geo';
  var SET_URL = '/access/geo/set';
  var DIALOG_ID = 'access-geo-dialog';

  function attr(el, name) {
    return el && el.getAttribute ? el.getAttribute(name) : null;
  }

  function opsIn(region, op) {
    return region ? Array.prototype.slice.call(region.querySelectorAll('[data-neo-geo-op="' + op + '"]')) : [];
  }

  function focusAfter(op, value, region, input) {
    if (op === 'add') return input || null;
    if (op === 'toggle') {
      var chips = opsIn(region, 'toggle');
      return (
        chips.filter(function (b) {
          return attr(b, 'data-neo-geo-value') === value;
        })[0] ||
        chips[0] ||
        null
      );
    }
    if (op === 'remove') {
      var left = opsIn(region, 'remove');
      var next = left.filter(function (b) {
        return String(attr(b, 'data-neo-geo-value')) > String(value);
      })[0];
      return next || left[left.length - 1] || input || null;
    }
    if (op === 'default') return input || opsIn(region, 'toggle')[0] || null;
    return null;
  }

  function restoredText(sent, now) {
    var typed = String(now || '').trim();
    var back = String(sent || '').trim();
    if (!typed) return back;
    return back ? back + ' ' + typed : typed;
  }

  function focusLost(doc, dialog) {
    var a = doc.activeElement;
    return !a || a === doc.body || a === dialog || !a.isConnected || !dialog.contains(a);
  }

  function markInput(input, failed) {
    if (!input) return;
    input.classList.toggle('input-error', failed);
    if (failed) input.setAttribute('aria-invalid', 'true');
    else input.removeAttribute('aria-invalid');
  }

  function geoDialog(win) {
    var state = { key: null, dirty: false, pending: 0, refreshOnIdle: false };
    var doc = win.document;

    function dialogEl() {
      return doc.getElementById(DIALOG_ID);
    }

    function opener(key) {
      var page = doc.getElementById('access-page');
      var found = null;
      if (!page || !key) return null;
      page.querySelectorAll('[data-neo-geo-open]').forEach(function (b) {
        if (!found && attr(b, 'data-neo-geo-open') === key) found = b;
      });
      return found;
    }

    function focusOpener(key) {
      var b = opener(key);
      if (b && typeof b.focus === 'function') b.focus({ preventScroll: true });
    }

    function refreshPage(key) {
      var page = doc.getElementById('access-page');
      var url = attr(page, 'data-neo-eval-url');
      if (!page || !url || !win.htmx) return;
      win.htmx.ajax('GET', url, { target: page, swap: 'outerHTML' }).then(function () {
        var d = dialogEl();
        if (!d || !d.open) focusOpener(key);
      });
    }

    function open(key) {
      var d = dialogEl();
      if (!d || !key || !win.htmx) return;
      if (d.open && state.key === key) return;
      state.key = key;
      state.dirty = false;
      win.htmx
        .ajax('GET', OPEN_URL + '?key=' + encodeURIComponent(key), {
          source: d,
          target: '#access-geo-body',
          swap: 'innerHTML',
        })
        .then(function () {
          if (state.key === key && !d.open && typeof d.showModal === 'function') d.showModal();
        });
    }

    function write(card, op, value) {
      if (!card || !win.htmx) return;
      state.pending += 1;
      win.htmx.ajax('POST', SET_URL, {
        source: card,
        values: { path: attr(card, 'data-neo-geo-path'), op: op, value: value },
      });
    }

    function onClick(e) {
      var t = e.target;
      if (!t || typeof t.closest !== 'function') return;
      var b = t.closest('[data-neo-geo-op]');
      if (b && !b.disabled && b.closest('#' + DIALOG_ID)) {
        e.preventDefault();
        write(b.closest('[data-neo-geo-card]'), attr(b, 'data-neo-geo-op'), attr(b, 'data-neo-geo-value') || '');
        return;
      }
      var o = t.closest('[data-neo-geo-open]');
      if (o) {
        e.preventDefault();
        open(attr(o, 'data-neo-geo-open'));
      }
    }

    function onSubmit(e) {
      var form = e.target;
      if (!form || !form.hasAttribute || !form.hasAttribute('data-neo-geo-add')) return;
      e.preventDefault();
      var input = form.querySelector('[data-neo-geo-input]');
      if (!input) return;
      var text = input.value.trim();
      input.focus({ preventScroll: true });
      if (!text) return;
      input.value = '';
      write(form.closest('[data-neo-geo-card]'), 'add', text);
    }

    function onAfterSwap(e) {
      var d = e.detail || {};
      var region = d.elt;
      if (!region || !region.hasAttribute || !region.hasAttribute('data-neo-geo-region')) return;
      var card = d.requestConfig && d.requestConfig.elt;
      if (!card || !card.hasAttribute || !card.hasAttribute('data-neo-geo-card')) return;
      var p = d.requestConfig.parameters || {};
      var err = card.querySelector('[data-neo-geo-error]');
      var failed = !!(err && err.textContent.trim());
      var input = card.querySelector('[data-neo-geo-input]');
      markInput(input, failed);
      if (!failed) state.dirty = true;
      if (failed && p.op === 'add' && input) input.value = restoredText(p.value, input.value);
      var dialog = dialogEl();
      if (dialog && dialog.open && focusLost(doc, dialog)) {
        var to = focusAfter(p.op, p.value, region, input);
        if (to) to.focus({ preventScroll: true });
      }
    }

    function onAfterRequest(e) {
      var card = e.detail && e.detail.elt;
      if (!card || !card.hasAttribute || !card.hasAttribute('data-neo-geo-card')) return;
      state.pending = Math.max(0, state.pending - 1);
      if (state.pending === 0 && state.refreshOnIdle) {
        state.refreshOnIdle = false;
        refreshPage(state.key);
      }
    }

    function onClose(e) {
      if (!e.target || e.target.id !== DIALOG_ID) return;
      var key = state.key;
      focusOpener(key);
      if (state.pending > 0) {
        state.refreshOnIdle = true;
      } else if (state.dirty) {
        refreshPage(key);
      }
      state.dirty = false;
    }

    return {
      state: state,
      open: open,
      write: write,
      onClick: onClick,
      onSubmit: onSubmit,
      onAfterSwap: onAfterSwap,
      onAfterRequest: onAfterRequest,
      onClose: onClose,
      start: function () {
        doc.addEventListener('click', onClick);
        doc.addEventListener('submit', onSubmit);
        doc.addEventListener('htmx:afterSwap', onAfterSwap);
        doc.addEventListener('htmx:afterRequest', onAfterRequest);
        doc.addEventListener('close', onClose, true);
      },
    };
  }

  var NeoAccessGeo = {
    focusAfter: focusAfter,
    restoredText: restoredText,
    geoDialog: geoDialog,
  };
  root.NeoAccessGeo = NeoAccessGeo;
  if (typeof module === 'object' && module.exports) {
    module.exports = NeoAccessGeo;
  } else if (root.document && root.document.addEventListener) {
    NeoAccessGeo.instance = geoDialog(root);
    NeoAccessGeo.instance.start();
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
