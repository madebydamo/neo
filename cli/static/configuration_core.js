// configuration_core.js — the config page shell's decisions without DOM access
// (configuration.js, loaded after this file): tab labels and URLs, which htmx
// requests navigate #config-content, the unsaved-changes check, which tab and
// breadcrumb a swapped-in page means, and where the fused sticky-bar plate
// goes. Tested by configuration_core.test.js.
(function (root, factory) {
  var api = factory();
  if (root) root.NeoConfigCore = api;
  if (typeof module === 'object' && module.exports) module.exports = api;
})(typeof window !== 'undefined' ? window : null, function () {
  'use strict';

  var TABS = {
    services: { label: 'Services', url: '/configuration' },
    guides: { label: 'Guides', url: '/configuration/guides' },
    settings: { label: 'Settings', url: '/configuration/settings' },
    versioning: { label: 'Versioning', url: '/configuration/versioning' },
  };

  function tabInfo(tab) {
    return Object.prototype.hasOwnProperty.call(TABS, tab) ? TABS[tab] : TABS.services;
  }

  /** Breadcrumb label of a tab; unknown tabs are Services. */
  function sectionLabel(tab) {
    return tabInfo(tab).label;
  }

  /** Content URL of a tab; unknown tabs are Services. */
  function tabUrl(tab) {
    return tabInfo(tab).url;
  }

  /** Whether an htmx target (element or selector string) is #config-content. */
  function isConfigContentTarget(target) {
    if (!target) return false;
    if (typeof target === 'string') {
      return target === '#config-content' || target === 'config-content';
    }
    if (target.id === 'config-content') return true;
    // htmx sometimes reports the requesting elt; treat swaps into #config-content as nav.
    return !!(target.getAttribute && target.getAttribute('hx-target') === '#config-content');
  }

  /** A request that replaces #config-content, however htmx reports its target. */
  function isNavRequest(detail) {
    return (
      isConfigContentTarget(detail.target) ||
      isConfigContentTarget(detail.elt) ||
      isConfigContentTarget(detail.requestConfig && detail.requestConfig.target)
    );
  }

  /** Whether an option form's Alpine data holds unsaved edits. */
  function formDirty(data) {
    return !!(data && typeof data.isDirty === 'function' && data.isDirty());
  }

  /** Requests after which the open pane holds stale values (changes discarded). */
  function discardsChanges(path) {
    return path === '/actions/reset' || path === '/changes/revert';
  }

  /**
   * Tab and breadcrumb for what #config-content shows: { pane, detail, tab }.
   * `content` needs querySelector; `detail` null clears the breadcrumb; `tab`
   * null keeps the current one; `pane` is the option pane, if any.
   */
  function shellState(content) {
    var q = function (sel) {
      return content ? content.querySelector(sel) : null;
    };
    var pane = q('#options-pane');
    if (pane) {
      return {
        pane: pane,
        detail: pane.getAttribute('data-service'),
        tab: pane.getAttribute('data-is-core') === 'true' ? 'settings' : 'services',
      };
    }
    var guide = q('#guide-page');
    if (guide) return { pane: null, detail: guide.getAttribute('data-guide-title') || 'Guide', tab: 'guides' };
    if (q('#privacy-map')) return { pane: null, detail: 'Privacy map', tab: 'guides' };
    // Infer the active tab from grid/branches partials (Back/Forward history restore).
    var tab = null;
    if (q('#core-grid')) tab = 'settings';
    else if (q('#versioning-root') || q('#branches-section')) tab = 'versioning';
    else if (q('#guides-grid')) tab = 'guides';
    else if (q('#services-grid')) tab = 'services';
    return { pane: null, detail: null, tab: tab };
  }

  /**
   * The fused glass plate under the action bar and the option-pane save strip:
   * null while the strip is not stuck (`stickyTop` = its CSS top), else the
   * plate box from the top of the action bar to the bottom of the strip.
   */
  function fusedPlate(stickyTop, actionRect, saveRect) {
    if (!(saveRect.top <= stickyTop + 0.5)) return null;
    return {
      top: actionRect.top,
      left: actionRect.left,
      width: actionRect.width,
      height: Math.max(0, saveRect.bottom - actionRect.top),
    };
  }

  /** A swap error from an OOB unit-controls / update-out update whose row is gone. */
  function isStaleUnitSwap(responseText) {
    return !!responseText && (/id="unit-controls-/.test(responseText) || /id="update-out-/.test(responseText));
  }

  return {
    sectionLabel: sectionLabel,
    tabUrl: tabUrl,
    isConfigContentTarget: isConfigContentTarget,
    isNavRequest: isNavRequest,
    formDirty: formDirty,
    discardsChanges: discardsChanges,
    shellState: shellState,
    fusedPlate: fusedPlate,
    isStaleUnitSwap: isStaleUnitSwap,
  };
});
