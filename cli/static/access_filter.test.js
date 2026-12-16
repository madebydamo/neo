'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const {
  tagsMatch,
  applyFilter,
  reachedFrom,
  geoInputKey,
  findGeoInput,
  openGeoKey,
  openGeoDialog,
  accessFilter,
} = require('./access_filter.js');

test('"all" and an empty filter match every row', () => {
  assert.equal(tagsMatch('', 'all'), true);
  assert.equal(tagsMatch('internet', ''), true);
});

test('a filter matches whole tags only', () => {
  assert.equal(tagsMatch('internet nologin internet-nologin', 'internet-nologin'), true);
  assert.equal(tagsMatch('internet nologin', 'internet-nologin'), false);
  assert.equal(tagsMatch('internet-nologin', 'internet'), false);
});

function fakeRow(tags, section, mode) {
  const classes = new Set();
  return {
    hidden: false,
    classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)), has: (c) => classes.has(c) },
    getAttribute: (n) =>
      ({ 'data-neo-tags': tags, 'data-neo-section': section, 'data-neo-filter-mode': mode || null })[n] ?? null,
  };
}

test('apps hide, ports dim, and empty notes show per section', () => {
  const app = fakeRow('internet', 'apps');
  const appOk = fakeRow('internet nologin internet-nologin', 'apps');
  const port = fakeRow('internet skipsfw', 'ports', 'dim');
  const note = { hidden: false, getAttribute: () => 'ports' };
  const el = {
    querySelectorAll: (sel) => (sel === '[data-neo-tags]' ? [app, appOk, port] : [note]),
  };
  const found = applyFilter(el, 'internet-nologin');
  assert.deepEqual(found, { apps: 1 });
  assert.equal(app.hidden, true);
  assert.equal(appOk.hidden, false);
  assert.equal(port.hidden, false);
  assert.equal(port.classList.has('opacity-15'), true);
  assert.equal(note.hidden, false);
  applyFilter(el, 'all');
  assert.equal(app.hidden, false);
  assert.equal(port.classList.has('opacity-15'), false);
  assert.equal(note.hidden, true);
});

test('a node is reached from the picked place, or from anywhere when none is picked', () => {
  assert.equal(reachedFrom('local netbird', null), true);
  assert.equal(reachedFrom('local netbird', 'netbird'), true);
  assert.equal(reachedFrom('local netbird', 'web'), false);
  assert.equal(reachedFrom('', 'web'), false);
});

test('a geo form names the control to focus, and the new page finds it again', () => {
  const input = { getAttribute: (n) => (n === 'data-neo-geo-input' ? 'access.defaultGeo.countryWhitelist' : null) };
  const ctl = { getAttribute: (n) => (n === 'data-neo-geo-focus' ? 'access.defaultGeo.countryWhitelist' : null) };
  const form = { querySelector: (sel) => (sel === '[data-neo-geo-focus]' ? ctl : null) };
  assert.equal(geoInputKey(form), 'access.defaultGeo.countryWhitelist');
  assert.equal(geoInputKey({ querySelector: () => null }), null);
  assert.equal(geoInputKey(null), null);
  const other = { getAttribute: () => 'services.immich.geo.countryWhitelist' };
  const page = { querySelectorAll: () => [other, input] };
  assert.equal(findGeoInput(page, 'access.defaultGeo.countryWhitelist'), input);
  assert.equal(findGeoInput(page, 'services.gitea.geo.ipWhitelist'), null);
  assert.equal(findGeoInput(page, null), null);
});

function fakeDialog(key, open) {
  const d = {
    open: !!open,
    shown: 0,
    getAttribute: (n) => (n === 'data-neo-geo-dialog' ? key : null),
    showModal() {
      d.open = true;
      d.shown += 1;
    },
  };
  return d;
}

function fakePage(dialogs) {
  return {
    querySelectorAll: (sel) => (sel === 'dialog[data-neo-geo-dialog]' ? dialogs : []),
    querySelector: (sel) =>
      sel === 'dialog[data-neo-geo-dialog][open]' ? dialogs.find((d) => d.open) || null : null,
  };
}

test('a chip opens its own geo dialog as a modal, once', () => {
  const def = fakeDialog('default');
  const immich = fakeDialog('app-immich');
  const page = fakePage([def, immich]);
  assert.equal(openGeoKey(page), null);
  assert.equal(openGeoDialog(page, 'app-immich'), true);
  assert.equal(immich.open, true);
  assert.equal(def.open, false);
  assert.equal(openGeoKey(page), 'app-immich');
  openGeoDialog(page, 'app-immich');
  assert.equal(immich.shown, 1);
  assert.equal(openGeoDialog(page, 'app-gitea'), false);
  assert.equal(openGeoDialog(page, null), false);
  assert.equal(openGeoKey(null), null);
});

test('the component opens a dialog by key and ignores a close from a removed page', () => {
  const immich = fakeDialog('app-immich');
  const c = accessFilter();
  c.$root = Object.assign(fakePage([immich]), { isConnected: true });
  c.openGeo('app-immich');
  assert.equal(immich.open, true);
  let focused = 0;
  const chip = { getAttribute: () => 'app-immich', focus: () => (focused += 1) };
  c.$root.querySelectorAll = (sel) => (sel === '[data-neo-geo-open]' ? [chip] : [immich]);
  c.geoClosed({ target: Object.assign(immich, { isConnected: false }) });
  assert.equal(focused, 0);
  c.geoClosed({ target: Object.assign(immich, { isConnected: true }) });
  assert.equal(focused, 1);
});
