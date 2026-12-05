
/** Services tab filters (kept per browser tab); matching lives in services_filter.js. */
window.servicesGrid = function servicesGrid() {
  var STORE_KEY = 'neo.servicesFilters';
  var session = window.NeoUtil.store('session');
  return {
    q: '',
    status: 'all', // all | installed | available
    category: 'all',
    plugin: 'all', // all | core | <plugin id>
    counts: { all: 0, installed: 0, available: 0 },

    init() {
      var cards = this.$root.querySelectorAll('[data-svc]');
      var installed = 0;
      cards.forEach(function (c) {
        if (c.dataset.enabled === 'true') installed++;
      });
      this.counts = { all: cards.length, installed: installed, available: cards.length - installed };
      var saved = session.getJson(STORE_KEY, null);
      if (saved) {
        this.q = saved.q || '';
        this.status = saved.status || 'all';
        this.category = saved.category || 'all';
        this.plugin = saved.plugin || 'all';
      }
      // Drop filters whose category / plugin is gone after a config change.
      var root = this.$root;
      var hasCard = function (pred) {
        return Array.prototype.some.call(cards, pred);
      };
      var cat = this.category;
      if (cat !== 'all' && !hasCard(function (c) { return c.dataset.cat === cat; })) this.category = 'all';
      var pl = this.plugin;
      if (pl !== 'all' && !root.querySelector('select option[value="' + (window.CSS && CSS.escape ? CSS.escape(pl) : pl) + '"]')) {
        this.plugin = 'all';
      }
      var self = this;
      this.$watch('q', function () { self.persist(); });
      this.$watch('status', function () { self.persist(); });
      this.$watch('category', function () { self.persist(); });
      this.$watch('plugin', function () { self.persist(); });
    },

    persist() {
      session.setJson(STORE_KEY, { q: this.q, status: this.status, category: this.category, plugin: this.plugin });
    },

    onKey(e) {
      if (e.key !== '/' || e.ctrlKey || e.metaKey || e.altKey) return;
      var t = e.target;
      var tag = (t && t.tagName) || '';
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || (t && t.isContentEditable)) return;
      if (document.querySelector('dialog[open]')) return;
      e.preventDefault();
      if (this.$refs.search) this.$refs.search.focus();
    },

    /** The current filters, with any of status/category/plugin replaced by `overrides`. */
    matches(el, overrides) {
      overrides = overrides || {};
      // Read every filter up front so Alpine tracks them all, even the ones an override discards.
      var filters = {
        q: this.q,
        status: 'status' in overrides ? overrides.status : this.status,
        category: 'category' in overrides ? overrides.category : this.category,
        plugin: 'plugin' in overrides ? overrides.plugin : this.plugin,
      };
      return window.NeoServicesFilter.serviceMatches(
        window.NeoServicesFilter.cardFromDataset(el.dataset),
        filters
      );
    },

    tabCount(status) {
      var self = this;
      var cards = this.$root.querySelectorAll('[data-svc]');
      var n = 0;
      for (var i = 0; i < cards.length; i++) {
        if (self.matches(cards[i], { status: status })) n++;
      }
      return n;
    },

    categoryAvailable(cat) {
      if (cat === this.category) return true;
      var self = this;
      return Array.prototype.some.call(this.$root.querySelectorAll('[data-svc]'), function (c) {
        return self.matches(c, { category: cat });
      });
    },

    pluginAvailable(url) {
      if (url === this.plugin) return true;
      var self = this;
      return Array.prototype.some.call(this.$root.querySelectorAll('[data-svc]'), function (c) {
        return self.matches(c, { plugin: url });
      });
    },

    visibleCount(section) {
      if (!section) return 0;
      var self = this;
      return Array.prototype.filter.call(section.querySelectorAll('[data-svc]'), function (c) {
        return self.matches(c);
      }).length;
    },

    sectionVisible(section) {
      return this.visibleCount(section) > 0;
    },

    anyVisible() {
      return this.visibleCount(this.$root) > 0;
    },

    resetFilters() {
      this.q = '';
      this.status = 'all';
      this.category = 'all';
      this.plugin = 'all';
    },
  };
};
