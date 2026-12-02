'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const { model } = require('./sidebar_tools.js');

test('matches: every word must appear in some field, case-insensitive', () => {
  const f = ['immich', 'Your own Google Photos', 'photos'];
  assert.equal(model.matches('', f), true);
  assert.equal(model.matches('IMM', f), true);
  assert.equal(model.matches('google photos', f), true);
  assert.equal(model.matches('google music', f), false);
  assert.equal(model.matches('x', [null, undefined]), false);
});

test('pushRecent: newest first, no duplicates, capped', () => {
  assert.deepEqual(model.pushRecent(['a', 'b', 'c'], 'b', 8), ['b', 'a', 'c']);
  assert.deepEqual(model.pushRecent(null, 'a'), ['a']);
  assert.deepEqual(model.pushRecent(['b', 3, '', 'c'], 'a', 2), ['a', 'b']);
});

test('pickRecent: skips the open app and apps that are gone', () => {
  assert.deepEqual(model.pickRecent(['a', 'gone', 'b', 'c', 'd'], 'a', ['a', 'b', 'c', 'd'], 2), ['b', 'c']);
  assert.deepEqual(model.pickRecent('junk', null, ['a'], 3), []);
});
