'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const { tagsMatch, applyFilter, reachedFrom, geoInputKey, findGeoInput, accessFilter } = require('./access_filter.js');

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

test('an add form names its geo input, and the new page finds it again', () => {
  const input = { getAttribute: (n) => (n === 'data-neo-geo-input' ? 'access.defaultGeo.countryWhitelist' : null) };
  const form = { querySelector: (sel) => (sel === '[data-neo-geo-input]' ? input : null) };
  assert.equal(geoInputKey(form), 'access.defaultGeo.countryWhitelist');
  assert.equal(geoInputKey({ querySelector: () => null }), null);
  assert.equal(geoInputKey(null), null);
  const other = { getAttribute: () => 'services.immich.geo.countryWhitelist' };
  const page = { querySelectorAll: () => [other, input] };
  assert.equal(findGeoInput(page, 'access.defaultGeo.countryWhitelist'), input);
  assert.equal(findGeoInput(page, 'services.gitea.geo.ipWhitelist'), null);
  assert.equal(findGeoInput(page, null), null);
});

test('one geo editor is open at a time, and a second click closes it', () => {
  const c = accessFilter();
  assert.equal(c.geoShown('default'), false);
  c.toggleGeo('default');
  assert.equal(c.geoShown('default'), true);
  c.toggleGeo('app-immich');
  assert.equal(c.geoShown('default'), false);
  assert.equal(c.geoShown('app-immich'), true);
  c.toggleGeo('app-immich');
  assert.equal(c.geoOpen, null);
});
