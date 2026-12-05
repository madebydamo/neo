// Config page shell: tabs, breadcrumb, unsaved-changes guard, sticky bars. Loaded after configuration_core.js.

(function () {
  NeoUtil.markStandalone();

  window.neoIsConfigFormDirty = function neoIsConfigFormDirty() {
    try {
      var pane = document.getElementById('options-pane');
      if (!pane) return false;
      if (typeof Alpine === 'undefined' || !Alpine.$data) return false;
      return NeoConfigCore.formDirty(Alpine.$data(pane));
    } catch (e) {
      return false;
    }
  };

  /** Resolves true when navigation may go on (form clean, or the user discards). */
  function confirmLeave() {
    if (!window.neoIsConfigFormDirty()) return Promise.resolve(true);
    return NeoUtil.confirm('You have unsaved changes. Discard them?', { okLabel: 'Discard', danger: true });
  }

  // One-shot: leave() confirms first, then sets this so the request guard does not re-prompt.
  var allowNextNav = false;

  window.configShell = function configShell() {
    var el = document.getElementById('config-shell');
    var initialTab = (el && el.getAttribute('data-initial-tab')) || 'services';
    var initialDetail = el && el.getAttribute('data-initial-detail');
    if (initialDetail === '') initialDetail = null;
    return {
      tab: initialTab, // 'services' | 'guides' | 'settings' | 'versioning'
      detail: initialDetail || null, // null | service/core section name when option pane is open

      sectionLabel() {
        return NeoConfigCore.sectionLabel(this.tab);
      },

      // htmx 1.9 ignores htmx.ajax's push: history comes from hx-push-url on the source (#config-nav-helper).
      navigateContent(url) {
        if (typeof htmx === 'undefined' || !htmx.ajax) return;
        allowNextNav = true;
        htmx.ajax('GET', url, {
          target: '#config-content',
          swap: 'innerHTML',
          source: document.getElementById('config-nav-helper'),
        });
      },

      leave(url, tab) {
        var self = this;
        confirmLeave().then(function (ok) {
          if (!ok) return;
          if (tab) self.tab = tab;
          self.navigateContent(url);
        });
      },

      // `detail` stays until afterSwap, so the layout does not collapse while the pane is on screen.
      loadTab(tab) {
        this.leave(NeoConfigCore.tabUrl(tab), tab);
      },

      goUp() {
        this.leave(NeoConfigCore.tabUrl(this.tab));
      },

      goHome() {
        this.leave('/configuration', 'services');
      },
    };
  };

  var navLoadBusy = false;

  function isEvalBusy() {
    var bar = document.getElementById('action-bar-dynamic');
    return !!(bar && bar.getAttribute('data-eval-busy') === 'true');
  }

  function syncBarBusy() {
    var el = document.getElementById('nav-busy');
    if (!el) return;
    var on = navLoadBusy || isEvalBusy();
    el.classList.toggle('is-busy', on);
    el.setAttribute('aria-hidden', on ? 'false' : 'true');
  }

  window.neoSetNavBusy = function (on) {
    navLoadBusy = !!on;
    syncBarBusy();
  };

  // Hold #config-content's height during a nav request so the page does not collapse before the swap.
  function lockConfigContentHeight() {
    var el = document.getElementById('config-content');
    if (!el) return;
    var h = el.offsetHeight;
    if (h > 0) el.style.minHeight = h + 'px';
  }

  function unlockConfigContentHeight() {
    var el = document.getElementById('config-content');
    if (!el) return;
    el.style.minHeight = '';
  }

  NeoUtil.guardRequests(function (detail) {
    try {
      if (!NeoConfigCore.isNavRequest(detail)) return true;
      if (allowNextNav) {
        allowNextNav = false;
        return true;
      }
      if (!window.neoIsConfigFormDirty()) return true;
      return confirmLeave();
    } catch (e) {
      return true;
    }
  });

  document.body.addEventListener('htmx:beforeRequest', function (evt) {
    if (NeoConfigCore.isNavRequest(evt.detail || {})) lockConfigContentHeight();
  });

  // An OOB push can replace an element whose hx-get is in flight; its late answer would throw in htmx.
  document.body.addEventListener('htmx:oobBeforeSwap', function (evt) {
    var t = evt.detail && evt.detail.target;
    if (t && t.classList && t.classList.contains('htmx-request')) htmx.trigger(t, 'htmx:abort');
  });

  // WS/OOB replaces #action-bar-dynamic; watch its parent so data-eval-busy folds into #nav-busy.
  (function observeEvalBusy() {
    if (typeof MutationObserver === 'undefined') return;
    var bar = document.getElementById('action-bar-dynamic');
    var parent = bar && bar.parentNode;
    if (!parent) return;
    var mo = new MutationObserver(function () {
      syncBarBusy();
    });
    mo.observe(parent, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['data-eval-busy'],
    });
  })();
  ['htmx:responseError', 'htmx:sendError'].forEach(function (name) {
    document.body.addEventListener(name, function (evt) {
      if (NeoConfigCore.isConfigContentTarget((evt.detail || {}).target)) unlockConfigContentHeight();
    });
  });

  window.addEventListener('beforeunload', function (e) {
    if (!window.neoIsConfigFormDirty()) return;
    e.preventDefault();
    e.returnValue = '';
  });

  /** `?focus=<option>` (guide links): open its section, scroll to the field and flash it. */
  function focusOptionFromUrl(pane) {
    var name = new URLSearchParams(location.search).get('focus');
    if (!name) return;
    var field = pane.querySelector('[data-option="' + CSS.escape(name) + '"]');
    if (!field) return;
    var section = field.closest('section[data-section]');
    try {
      if (section && typeof Alpine !== 'undefined' && Alpine.$data) {
        var d = Alpine.$data(field);
        if (d && d.openSections) {
          var next = Object.assign({}, d.openSections);
          next[section.getAttribute('data-section')] = true;
          d.openSections = next;
        }
        if (d && d.setPaneTab) d.setPaneTab('settings');
      }
    } catch (e) {}
    setTimeout(function () {
      field.scrollIntoView({ block: 'center', behavior: 'smooth' });
      field.classList.add('neo-guide-focus');
      setTimeout(function () {
        field.classList.remove('neo-guide-focus');
      }, 2400);
    }, 150);
  }

  document.body.addEventListener('htmx:afterRequest', function (evt) {
    var d = evt.detail || {};
    var path = (d.pathInfo && d.pathInfo.requestPath) || '';
    if (d.successful && NeoConfigCore.discardsChanges(path)) NeoUtil.reloadPane();
  });

  function syncConfigShellFromContent() {
    try {
      var shell = document.getElementById('config-shell');
      if (!shell || typeof Alpine === 'undefined' || !Alpine.$data) return;
      var data = Alpine.$data(shell);
      if (!data) return;
      var s = NeoConfigCore.shellState(document.getElementById('config-content'));
      data.detail = s.detail || null;
      if (s.tab) data.tab = s.tab;
      if (s.pane) focusOptionFromUrl(s.pane);
    } catch (e) {}
  }

  function resetConfigViewport() {
    window.scrollTo(0, 0);
    try {
      if (window.parent !== window) window.parent.scrollTo(0, 0);
    } catch (e) {}
  }

  function clearStickyBarsFuse() {
    document.documentElement.classList.remove('neo-bars-fused');
    var glass = document.getElementById('config-fused-glass');
    if (glass) {
      glass.hidden = true;
      glass.removeAttribute('style');
    }
  }

  // One fixed glass plate under the stuck bars: two layered backdrop blurs cannot merge at the seam.
  function updateStickyBarsFuse() {
    var save = document.getElementById('options-sticky-save');
    var action = document.getElementById('config-action-bar');
    var glass = document.getElementById('config-fused-glass');
    var plate = save && action
      ? NeoConfigCore.fusedPlate(parseFloat(getComputedStyle(save).top) || 0, action.getBoundingClientRect(), save.getBoundingClientRect())
      : null;
    if (!plate) {
      clearStickyBarsFuse();
      return;
    }
    document.documentElement.classList.add('neo-bars-fused');
    if (!glass) return;
    glass.hidden = false;
    glass.style.top = plate.top + 'px';
    glass.style.left = plate.left + 'px';
    glass.style.width = plate.width + 'px';
    glass.style.height = plate.height + 'px';
  }

  var stickyFuseRaf = 0;
  function scheduleStickyBarsFuse() {
    if (stickyFuseRaf) return;
    stickyFuseRaf = requestAnimationFrame(function () {
      stickyFuseRaf = 0;
      updateStickyBarsFuse();
    });
  }

  window.addEventListener('scroll', scheduleStickyBarsFuse, { passive: true });
  window.addEventListener('resize', scheduleStickyBarsFuse);

  // afterSwap (not afterSettle): breadcrumb in the same paint as the swap; reflow on the next frame.
  document.body.addEventListener('htmx:afterSwap', function (evt) {
    var t = evt.detail && evt.detail.target;
    if (!t || !NeoUtil.isContentSwap(t)) return;
    syncConfigShellFromContent();
    requestAnimationFrame(function () {
      unlockConfigContentHeight();
      resetConfigViewport();
      updateStickyBarsFuse();
    });
  });

  // Back/Forward restores from htmx's history cache without htmx:afterSwap.
  document.body.addEventListener('htmx:historyRestore', function () {
    syncConfigShellFromContent();
  });

  // Full page load: ?focus= deep links, and reopen the op monitor that ran before a reload.
  NeoUtil.onReady(document, function () {
    setTimeout(function () {
      var pane = document.getElementById('options-pane');
      if (pane) focusOptionFromUrl(pane);
    }, 400);
    if (window.NeoOpMonitor) window.NeoOpMonitor.resume(window);
    updateStickyBarsFuse();
  });

  // Emptying the dialog on close also ends its op monitors' WebSockets.
  function clearChangesMonitor() {
    var body = document.getElementById('changes-body');
    if (!body) return;
    body.innerHTML = '';
  }

  var changesModal = document.getElementById('changes-modal');
  if (changesModal) {
    changesModal.addEventListener('close', clearChangesMonitor);
  }

  // OOB unit-control updates for rows no longer in the page are harmless.
  document.body.addEventListener('htmx:swapError', function (evt) {
    var resp = evt.detail && evt.detail.xhr && evt.detail.xhr.responseText;
    if (NeoConfigCore.isStaleUnitSwap(resp)) evt.stopImmediatePropagation();
  });
})();
