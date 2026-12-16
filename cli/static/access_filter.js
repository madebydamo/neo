// Access page quick filters over data-neo-tags; the port diagram dims instead of hiding so its lines keep their places.
(function (root) {
  'use strict';

  function hasToken(list, token) {
    return String(list || '').split(/\s+/).indexOf(token) !== -1;
  }

  /** True when the space-separated `tags` contain `filter` ("all" matches all). */
  function tagsMatch(tags, filter) {
    return !filter || filter === 'all' || hasToken(tags, filter);
  }

  /** True when `from` (space-separated place ids) contains `origin` (none: all). */
  function reachedFrom(from, origin) {
    return !origin || hasToken(from, origin);
  }

  function applyFilter(el, filter) {
    var found = {};
    el.querySelectorAll('[data-neo-tags]').forEach(function (row) {
      var ok = tagsMatch(row.getAttribute('data-neo-tags'), filter);
      var sec = row.getAttribute('data-neo-section') || '';
      if (ok && sec) found[sec] = (found[sec] || 0) + 1;
      if (row.getAttribute('data-neo-filter-mode') === 'dim') {
        row.classList.toggle('opacity-15', !ok);
      } else {
        row.hidden = !ok;
      }
    });
    el.querySelectorAll('[data-neo-filter-empty]').forEach(function (note) {
      note.hidden = filter === 'all' || (found[note.getAttribute('data-neo-filter-empty')] || 0) > 0;
    });
    return found;
  }

  var STORE_KEY = 'neo.accessFilter';

  function geoInputKey(form) {
    var el = form && form.querySelector ? form.querySelector('[data-neo-geo-focus]') : null;
    return el ? el.getAttribute('data-neo-geo-focus') : null;
  }

  function findGeoInput(el, key) {
    if (!el || !key) return null;
    var found = null;
    el.querySelectorAll('[data-neo-geo-input]').forEach(function (input) {
      if (!found && input.getAttribute('data-neo-geo-input') === key) found = input;
    });
    return found;
  }

  function geoDialog(el, key) {
    if (!el || !key) return null;
    var found = null;
    el.querySelectorAll('dialog[data-neo-geo-dialog]').forEach(function (d) {
      if (!found && d.getAttribute('data-neo-geo-dialog') === key) found = d;
    });
    return found;
  }

  function openGeoKey(el) {
    var d = el && el.querySelector ? el.querySelector('dialog[data-neo-geo-dialog][open]') : null;
    return d ? d.getAttribute('data-neo-geo-dialog') : null;
  }

  function openGeoDialog(el, key) {
    var d = geoDialog(el, key);
    if (!d) return false;
    if (!d.open && typeof d.showModal === 'function') d.showModal();
    return true;
  }

  var reopenGeo = null;

  function accessFilter() {
    var session = root.NeoUtil ? root.NeoUtil.store('session') : null;
    return {
      filter: 'all',
      // Place selected in the map (a phone lists only what it reaches).
      origin: null,
      init() {
        var phone = false;
        try {
          phone = !!root.matchMedia && !root.matchMedia('(min-width: 1024px)').matches;
        } catch (e) {}
        var savedPin = session ? session.getJson('neo.accessPin', undefined) : undefined;
        if (typeof savedPin === 'string' && savedPin.indexOf('o-') === 0) this.origin = savedPin.slice(2);
        // A phone shows one place at a time: start with the internet.
        else if (savedPin === undefined && phone) this.origin = 'web';
        var saved = session ? session.getJson(STORE_KEY, null) : null;
        // Drop a filter whose chip is gone.
        if (saved && this.$root.querySelector('[data-neo-filter="' + saved + '"]')) this.filter = saved;
        var self = this;
        var geo = reopenGeo;
        reopenGeo = null;
        if (!geo) {
          var invalid = this.$root.querySelector('dialog[data-neo-geo-dialog] [aria-invalid="true"]');
          var holder = invalid && invalid.closest ? invalid.closest('dialog') : null;
          geo = holder ? holder.getAttribute('data-neo-geo-dialog') : null;
        }
        if (geo) openGeoDialog(this.$root, geo);
        // Before the first paint, so the rows do not show and then vanish.
        applyFilter(self.$root, self.filter);
        this.$nextTick(function () {
          if (root.NeoAccessMap) {
            root.NeoAccessMap.mount(self.$root.querySelector('[data-neo-map]'), phone ? 'o-web' : null);
          }
        });
        this.$watch('filter', function (f) {
          if (session) session.setJson(STORE_KEY, f);
          applyFilter(self.$root, f);
        });
      },
      /** The map selected a box: a place also picks what a phone lists. */
      onPin(d) {
        if (d && d.id && d.id.indexOf('o-') === 0) this.origin = d.id.slice(2);
        else if (d && !d.id && d.prev && d.prev.indexOf('o-') === 0) this.origin = null;
      },
      reaches(el) {
        return reachedFrom(el.getAttribute('data-neo-from'), this.origin);
      },
      openGeo(key) {
        openGeoDialog(this.$root, key);
      },
      geoClosed(e) {
        var d = e && e.target;
        if (!d || !d.isConnected || !this.$root.isConnected) return;
        var key = d.getAttribute('data-neo-geo-dialog');
        var opener = null;
        this.$root.querySelectorAll('[data-neo-geo-open]').forEach(function (b) {
          if (!opener && b.getAttribute('data-neo-geo-open') === key) opener = b;
        });
        if (opener) opener.focus({ preventScroll: true });
      },
      pick(f) {
        this.filter = this.filter === f ? 'all' : f;
      },
      /** From the map or the verdict: filter the lists and scroll to them. */
      show(f) {
        this.filter = f;
        var lists = this.$root.querySelector('#access-lists');
        if (lists) lists.scrollIntoView({ behavior: 'smooth', block: 'start' });
      },
    };
  }

  // A change re-renders #access-page: keep the page where it was.
  if (typeof document !== 'undefined' && document.addEventListener) {
    var kept = null;
    var keptInput = null;
    document.addEventListener('htmx:beforeSwap', function (e) {
      var t = e.detail && e.detail.target;
      kept = t && t.id === 'access-page' ? root.scrollY : null;
      keptInput = kept !== null ? geoInputKey(e.detail.requestConfig && e.detail.requestConfig.elt) : null;
      reopenGeo = kept !== null && e.detail.shouldSwap !== false ? openGeoKey(t) : null;
    });
    document.addEventListener('htmx:afterSettle', function (e) {
      var t = e.detail && e.detail.target;
      if (kept !== null && t && (t.id === 'access-page' || !t.isConnected)) {
        root.scrollTo(0, kept);
        kept = null;
        var input = findGeoInput(document, keptInput);
        keptInput = null;
        if (input) input.focus({ preventScroll: true });
      }
    });
  }

  var NeoAccessFilter = {
    tagsMatch: tagsMatch,
    applyFilter: applyFilter,
    reachedFrom: reachedFrom,
    geoInputKey: geoInputKey,
    findGeoInput: findGeoInput,
    openGeoKey: openGeoKey,
    openGeoDialog: openGeoDialog,
    accessFilter: accessFilter,
  };
  root.NeoAccessFilter = NeoAccessFilter;
  root.accessFilter = accessFilter;
  if (typeof module === 'object' && module.exports) {
    module.exports = NeoAccessFilter;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
