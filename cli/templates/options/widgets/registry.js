// NeoWidgets — register UI widgets that live next to their Handlebars templates.
// Browser: load this file before each widget script and option_form.js.
// Node tests: require() this file first so globalThis.NeoWidgets exists.
(function (root) {
  const NeoWidgets = {
    _reg: Object.create(null),

    register(name, def) {
      if (!name || typeof name !== 'string') {
        throw new Error('NeoWidgets.register: name is required');
      }
      if (!def || typeof def !== 'object') {
        throw new Error('NeoWidgets.register: definition is required');
      }
      this._reg[name] = def;
      return def;
    },

    get(name) {
      if (!name) return undefined;
      return this._reg[name];
    },

    names() {
      return Object.keys(this._reg);
    },

    /** Methods of every widget plus fresh per-form state from each widget's state() factory. */
    mixins() {
      const out = {};
      this.names().forEach((name) => {
        const def = this._reg[name];
        if (def.mixins && typeof def.mixins === 'object') Object.assign(out, def.mixins);
        if (typeof def.state === 'function') Object.assign(out, def.state());
      });
      return out;
    },

    resetForTests() {
      this._reg = Object.create(null);
    },
  };

  root.NeoWidgets = NeoWidgets;
  if (typeof module === 'object' && module.exports) {
    module.exports = NeoWidgets;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
