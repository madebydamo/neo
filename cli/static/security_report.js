// Security report page (neo security serve): live check state, Check now
// ([data-security-check]), finding decisions (NeoSecurityReport.decide from Alpine).
(function (root, factory) {
  var api = factory((root && root.NeoUtil) || require('./neo_util.js'));
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root && root.document) {
    root.NeoSecurityReport = api;
    api.autostart(root);
  }
})(typeof window !== 'undefined' ? window : null, function (NeoUtil) {
  'use strict';

  var POLL_MS = 10000;

  /** 'busy' while a check runs, 'done' when it made a report newer than `shownFinished` (the page's), else 'idle'. */
  function stateAfter(st, shownFinished) {
    if (st.running || st.requested) return 'busy';
    return String(st.finished_at) !== String(shownFinished) ? 'done' : 'idle';
  }

  var win = null;

  function stateEl() {
    return win.document.getElementById('scan-state');
  }

  function paintState(mode) {
    var el = stateEl();
    if (!el) return;
    el.querySelectorAll('[data-when]').forEach(function (part) {
      var on = part.dataset.when === mode;
      part.classList.toggle('hidden', !on);
      part.classList.toggle('inline-flex', on && part.tagName === 'SPAN');
    });
  }

  // A finished check offers a reload instead of reloading itself, so an open chat is not cut off.
  var poller = null;
  function poll() {
    if (poller) return;
    paintState('busy');
    poller = NeoUtil.poller({ win: win, ms: POLL_MS, run: checkStatus });
    poller.schedule();
  }

  function checkStatus() {
    win
      .fetch('/status', { credentials: 'same-origin' })
      .then(function (r) {
        return NeoUtil.readJson(r);
      })
      .then(function (st) {
        var mode = stateAfter(st, stateEl().dataset.finished);
        if (mode === 'busy' || !poller) return;
        poller.stop();
        poller = null;
        paintState(mode);
      })
      .catch(function () { /* keep polling */ });
  }

  var post = NeoUtil.postJson;

  function decide(id, action, reason) {
    return post('/findings/' + id + '/' + action, action === 'accept' ? { reason: reason || '' } : {}).then(
      function (r) {
        if (r.ok) {
          win.location.hash = 'f-' + id;
          win.location.reload();
          return;
        }
        return r.text().then(function (t) {
          throw new Error(t || r.statusText);
        });
      }
    );
  }

  function requestCheck(btn) {
    btn.disabled = true;
    post('/scan', {})
      .then(function (r) {
        if (r.ok) return poll();
        return r.text().then(function (t) {
          throw new Error(t);
        });
      })
      .catch(function (e) {
        btn.disabled = false;
        NeoUtil.toast('Could not start a check: ' + e.message, 'error');
      });
  }

  function openFinding() {
    var doc = win.document;
    var hash = win.location.hash;
    var d = hash.indexOf('#f-') === 0 && doc.getElementById(hash.slice(1));
    if (!d || d.tagName !== 'DETAILS') return;
    // Filtered out (e.g. a harmless finding under Open): show everything.
    if (d.offsetParent === null) {
      var all = doc.getElementById('show-all');
      if (all && all.getAttribute('aria-pressed') !== 'true') all.click();
    }
    d.open = true;
    win.requestAnimationFrame(function () {
      d.scrollIntoView({ block: 'start' });
    });
  }

  function localTimes(doc) {
    doc.querySelectorAll('time[data-ts]').forEach(function (t) {
      var s = Number(t.dataset.ts);
      if (!s) return;
      var d = new Date(s * 1000);
      t.dateTime = d.toISOString();
      t.textContent = d.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
      t.title = d.toString();
    });
  }

  function autostart(w) {
    win = w;
    var doc = w.document;
    w.addEventListener('hashchange', openFinding);
    doc.addEventListener('visibilitychange', function () {
      if (poller && doc.visibilityState === 'visible') poller.kick();
    });
    doc.addEventListener('click', function (e) {
      var t = e.target;
      if (!t || !t.closest) return;
      var check = t.closest('[data-security-check]');
      if (check) return requestCheck(check);
    });
    NeoUtil.onReady(doc, function () {
      var el = stateEl();
      if (el && el.dataset.scanning) poll();
      else paintState('idle');
      openFinding();
      localTimes(doc);
    });
  }

  return {
    stateAfter: stateAfter,
    decide: decide,
    autostart: autostart,
  };
});
