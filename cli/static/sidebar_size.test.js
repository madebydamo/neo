'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const { model, RAIL_PX, MIN_WIDE_PX, MAX_WIDE_PX } = require('./sidebar_size.js');

const S = (extra) => Object.assign({ mode: 'rail', width: 232, phone: 'wide', taglines: false, recent: false }, extra);

test('normalize: nothing stored is the rail on computers, wide on phones, options off', () => {
  assert.deepEqual(model.normalize(null), S());
  assert.deepEqual(model.normalize('junk'), S());
});

test('normalize: clamps the wide width and keeps only true options', () => {
  assert.equal(model.normalize({ mode: 'wide', width: 9999 }).width, MAX_WIDE_PX);
  assert.equal(model.normalize({ mode: 'wide', width: 10 }).width, MIN_WIDE_PX);
  assert.equal(model.normalize({ mode: 'wide', width: 'x' }).width, 232);
  assert.equal(model.normalize({ taglines: 'yes' }).taglines, false);
  assert.equal(model.normalize({ recent: true }).recent, true);
  assert.equal(model.normalize({ phone: 'rail' }).phone, 'rail');
});

test('fromDrag: snaps to the rail below the midpoint and keeps the wide width', () => {
  const s = S({ mode: 'wide', width: 300, taglines: true });
  assert.deepEqual(model.fromDrag(s, 100), S({ mode: 'rail', width: 300, taglines: true }));
  assert.deepEqual(model.fromDrag(s, 130), S({ mode: 'wide', width: MIN_WIDE_PX, taglines: true }));
  assert.equal(model.fromDrag(s, 250.4).width, 250);
  assert.equal(model.fromDrag(s, 2000).width, MAX_WIDE_PX);
});

test('toggle: switches the computer or the phone mode only', () => {
  assert.deepEqual(model.toggle(S({ width: 280 })), S({ mode: 'wide', width: 280 }));
  assert.deepEqual(model.toggle(S({ mode: 'wide' })), S());
  assert.deepEqual(model.toggle(S(), true), S({ phone: 'rail' }));
});

test('toggleOption: flips one known option', () => {
  assert.equal(model.toggleOption(S(), 'taglines').taglines, true);
  assert.equal(model.toggleOption(S({ recent: true }), 'recent').recent, false);
  assert.deepEqual(model.toggleOption(S(), 'bogus'), S());
});

test('step: arrow keys grow, shrink and snap at the ends', () => {
  assert.deepEqual(model.step(S({ width: 300 }), 1), S({ mode: 'wide', width: MIN_WIDE_PX }));
  assert.deepEqual(model.step(S({ width: 300 }), -1), S({ width: 300 }));
  assert.deepEqual(model.step(S({ mode: 'wide', width: 200 }), 1), S({ mode: 'wide', width: 216 }));
  assert.deepEqual(model.step(S({ mode: 'wide', width: MIN_WIDE_PX }), -1), S({ width: MIN_WIDE_PX }));
  assert.equal(model.step(S({ mode: 'wide', width: MAX_WIDE_PX }), 1).width, MAX_WIDE_PX);
  assert.ok(RAIL_PX < MIN_WIDE_PX);
});
