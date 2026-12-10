'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const u = require('./update_dialog.js');

const SAMPLE = [
  { id: 'neo', label: 'neo', is_plugin: false, rev: 'aaaaaaa', date: '2026-12-01' },
  { id: 'nixpkgs', label: 'nixpkgs', is_plugin: false, rev: 'bbbbbbb', date: '2026-12-02' },
  { id: 'plugin-alpha', label: 'alpha', is_plugin: true, rev: 'ccccccc', date: null },
];

test('buildPayload sends all_inputs when all are checked or no inputs exist', () => {
  assert.deepEqual(
    u.buildPayload(SAMPLE, ['neo', 'nixpkgs', 'plugin-alpha'], false),
    { all_inputs: true, inputs: [], activate: false }
  );
  assert.deepEqual(
    u.buildPayload(SAMPLE, ['neo', 'nixpkgs', 'plugin-alpha'], true),
    { all_inputs: true, inputs: [], activate: true }
  );
  assert.deepEqual(
    u.buildPayload([], [], false),
    { all_inputs: true, inputs: [], activate: false }
  );
  assert.deepEqual(
    u.buildPayload([], [], true),
    { all_inputs: true, inputs: [], activate: true }
  );
});

test('buildPayload sends explicit list when a subset is checked, and null when none', () => {
  assert.deepEqual(
    u.buildPayload(SAMPLE, ['neo', 'plugin-alpha'], false),
    { all_inputs: false, inputs: ['neo', 'plugin-alpha'], activate: false }
  );
  assert.deepEqual(
    u.buildPayload(SAMPLE, ['plugin-alpha'], true),
    { all_inputs: false, inputs: ['plugin-alpha'], activate: true }
  );
  assert.equal(u.buildPayload(SAMPLE, [], false), null);
  assert.equal(u.buildPayload(SAMPLE, [], true), null);
});

test('submitLabel and modalTitle follow activate option with update-only default', () => {
  assert.equal(u.submitLabel(false), 'Update');
  assert.equal(u.submitLabel(true), 'Update & Activate');
  assert.equal(u.modalTitle(false), 'Update');
  assert.equal(u.modalTitle(true), 'Update & Activate');
});

test('toggleAllAction switches between none and all', () => {
  assert.equal(u.toggleAllAction(3, 3), 'none');
  assert.equal(u.toggleAllAction(3, 2), 'all');
  assert.equal(u.toggleAllAction(3, 0), 'all');
  assert.equal(u.toggleAllAction(0, 0), 'all');
});

test('templateSkipped warns only when neo exists and is unchecked while other inputs are selected', () => {
  assert.equal(u.templateSkipped(SAMPLE, ['neo', 'nixpkgs', 'plugin-alpha']), false);
  assert.equal(u.templateSkipped(SAMPLE, ['neo']), false);
  assert.equal(u.templateSkipped(SAMPLE, ['nixpkgs']), true);
  assert.equal(u.templateSkipped(SAMPLE, ['plugin-alpha']), true);
  assert.equal(u.templateSkipped(SAMPLE, []), false);
  assert.equal(u.templateSkipped([{ id: 'nixpkgs' }], ['nixpkgs']), false);
});

test('formatMeta joins date and rev cleanly', () => {
  assert.equal(u.formatMeta({ date: '2026-12-01', rev: 'abc1234' }), '2026-12-01 · abc1234');
  assert.equal(u.formatMeta({ date: null, rev: 'abc1234' }), 'abc1234');
  assert.equal(u.formatMeta({ date: '2026-12-01', rev: null }), '2026-12-01');
  assert.equal(u.formatMeta({}), '');
});
