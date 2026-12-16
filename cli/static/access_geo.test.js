'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const { focusAfter, restoredText, geoDialog } = require('./access_geo.js');

function el(attrs, extra) {
  const e = Object.assign(
    {
      attrs: Object.assign({}, attrs),
      focused: 0,
      isConnected: true,
      getAttribute(n) {
        return n in this.attrs ? this.attrs[n] : null;
      },
      hasAttribute(n) {
        return n in this.attrs;
      },
      focus() {
        this.focused += 1;
      },
      querySelectorAll: () => [],
      querySelector: () => null,
      closest: () => null,
    },
    extra || {}
  );
  return e;
}

function region(buttons) {
  return el({}, {
    querySelectorAll: (sel) => {
      const m = /data-neo-geo-op="(\w+)"/.exec(sel);
      return buttons.filter((b) => b.getAttribute('data-neo-geo-op') === m[1]);
    },
  });
}

const chip = (op, value) => el({ 'data-neo-geo-op': op, 'data-neo-geo-value': value });

test('after removing a chip the focus goes to the next chip, else the last one, else the field', () => {
  const at = chip('remove', 'AT');
  const fr = chip('remove', 'FR');
  const input = el({});
  assert.equal(focusAfter('remove', 'DE', region([at, fr]), input), fr);
  assert.equal(focusAfter('remove', 'GB', region([at, fr]), input), fr);
  assert.equal(focusAfter('remove', 'IT', region([at, fr]), input), fr);
  assert.equal(focusAfter('remove', 'CH', region([at]), input), at);
  assert.equal(focusAfter('remove', 'CH', region([]), input), input);
});

test('a continent keeps the focus on its own chip; Use default goes to the field or the first chip', () => {
  const af = chip('toggle', 'AF');
  const as = chip('toggle', 'AS');
  assert.equal(focusAfter('toggle', 'AS', region([af, as]), null), as);
  assert.equal(focusAfter('toggle', 'XX', region([af, as]), null), af);
  const input = el({});
  assert.equal(focusAfter('default', '', region([]), input), input);
  assert.equal(focusAfter('default', '', region([af, as]), null), af);
  assert.equal(focusAfter('add', 'CH', region([]), input), input);
  assert.equal(focusAfter('other', '', region([]), input), null);
});

test('a refused entry comes back before what was typed since', () => {
  assert.equal(restoredText('Germany', ''), 'Germany');
  assert.equal(restoredText('Germany', ' FR '), 'Germany FR');
  assert.equal(restoredText('', 'FR'), 'FR');
});

function fakeWin() {
  const calls = [];
  const listeners = {};
  const dialog = el(
    { id: 'access-geo-dialog' },
    {
      id: 'access-geo-dialog',
      open: false,
      shown: 0,
      showModal() {
        this.open = true;
        this.shown += 1;
      },
      contains: (x) => x && x.inDialog === true,
    }
  );
  const opener = el({ 'data-neo-geo-open': 'app-immich' });
  const page = el(
    { 'data-neo-eval-url': '/configuration/access' },
    { querySelectorAll: () => [opener] }
  );
  const body = el({});
  const doc = {
    body,
    activeElement: body,
    getElementById: (id) => ({ 'access-geo-dialog': dialog, 'access-page': page })[id] || null,
    addEventListener: (n, f) => (listeners[n] = f),
  };
  const htmx = {
    ajax(verb, url, ctx) {
      calls.push({ verb, url, ctx });
      return { then: (f) => f() };
    },
  };
  return { win: { document: doc, htmx }, doc, dialog, opener, calls, listeners };
}

test('a chip opens the shared dialog with that geo, once', () => {
  const w = fakeWin();
  const g = geoDialog(w.win);
  g.open('app-immich');
  assert.equal(w.calls.length, 1);
  assert.equal(w.calls[0].url, '/access/geo?key=app-immich');
  assert.equal(w.calls[0].ctx.target, '#access-geo-body');
  assert.equal(w.dialog.shown, 1);
  g.open('app-immich');
  assert.equal(w.calls.length, 1);
});

function card(input) {
  const err = { textContent: '' };
  const c = el(
    { 'data-neo-geo-card': '', 'data-neo-geo-path': 'services.immich.geo.countryBlacklist' },
    {
      err,
      querySelector: (sel) =>
        sel === '[data-neo-geo-error]' ? err : sel === '[data-neo-geo-input]' ? input : null,
    }
  );
  return c;
}

function textInput() {
  const classes = new Set();
  return el({}, {
    value: '',
    inDialog: true,
    classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)), has: (c) => classes.has(c) },
    setAttribute(n, v) {
      this.attrs[n] = v;
    },
    removeAttribute(n) {
      delete this.attrs[n];
    },
  });
}

function swapped(c, parameters) {
  return { detail: { elt: el({ 'data-neo-geo-region': '' }), requestConfig: { elt: c, parameters } } };
}

test('Add sends the typed text, clears the field at once and keeps the focus there', () => {
  const w = fakeWin();
  const g = geoDialog(w.win);
  const input = textInput();
  const c = card(input);
  const form = el({ 'data-neo-geo-add': '' }, { querySelector: () => input, closest: () => c });
  let prevented = 0;
  input.value = ' cn, kp ';
  g.onSubmit({ target: form, preventDefault: () => (prevented += 1) });
  assert.equal(prevented, 1);
  assert.equal(input.value, '');
  assert.equal(input.focused, 1);
  assert.equal(w.calls.length, 1);
  assert.equal(w.calls[0].url, '/access/geo/set');
  assert.equal(w.calls[0].ctx.source, c);
  assert.deepEqual(w.calls[0].ctx.values, {
    path: 'services.immich.geo.countryBlacklist',
    op: 'add',
    value: 'cn, kp',
  });
  input.value = '   ';
  g.onSubmit({ target: form, preventDefault: () => {} });
  assert.equal(w.calls.length, 1);
});

test('a refused add puts the text back and marks the field; a good one clears the mark', () => {
  const w = fakeWin();
  const g = geoDialog(w.win);
  const input = textInput();
  const c = card(input);
  w.dialog.open = true;
  w.doc.activeElement = input;
  input.value = 'FR';
  c.err.textContent = 'not a two-letter country code';
  g.onAfterSwap(swapped(c, { op: 'add', value: 'Germany' }));
  assert.equal(input.value, 'Germany FR');
  assert.equal(input.classList.has('input-error'), true);
  assert.equal(input.getAttribute('aria-invalid'), 'true');
  assert.equal(input.focused, 0);
  assert.equal(g.state.dirty, false);
  c.err.textContent = '';
  g.onAfterSwap(swapped(c, { op: 'add', value: 'FR' }));
  assert.equal(input.classList.has('input-error'), false);
  assert.equal(input.getAttribute('aria-invalid'), null);
  assert.equal(g.state.dirty, true);
});

test('only the swapped list counts, not the parts swapped out of band', () => {
  const w = fakeWin();
  const g = geoDialog(w.win);
  const c = card(textInput());
  g.onAfterSwap({ detail: { elt: el({ id: 'geo-sum-app-immich' }), requestConfig: { elt: c, parameters: { op: 'add' } } } });
  assert.equal(g.state.dirty, false);
  g.onAfterSwap(swapped(c, { op: 'add', value: 'CH' }));
  assert.equal(g.state.dirty, true);
});

test('closing refreshes the page once after a write, and waits for writes still running', () => {
  const w = fakeWin();
  const g = geoDialog(w.win);
  const c = card(textInput());
  g.state.key = 'app-immich';
  g.onClose({ target: w.dialog });
  assert.equal(w.calls.length, 0);
  assert.equal(w.opener.focused, 1);

  g.write(c, 'remove', 'CN');
  g.onClose({ target: w.dialog });
  assert.equal(w.calls.length, 1);
  g.onAfterSwap(swapped(c, { op: 'remove', value: 'CN' }));
  g.onAfterRequest({ detail: { elt: c } });
  assert.equal(w.calls.length, 2);
  assert.equal(w.calls[1].url, '/configuration/access');
  assert.equal(w.calls[1].ctx.swap, 'outerHTML');

  g.write(c, 'remove', 'KP');
  g.onAfterSwap(swapped(c, { op: 'remove', value: 'KP' }));
  g.onAfterRequest({ detail: { elt: c } });
  g.onClose({ target: w.dialog });
  assert.equal(w.calls.length, 4);
  assert.equal(w.calls[3].url, '/configuration/access');
  g.onClose({ target: w.dialog });
  assert.equal(w.calls.length, 4);
});
