'use strict';
require('./registry.js');
const widget = require('./host_devices.js');
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { makeForm } = require('./test/harness.js');

const DEVICES = [
  {
    path: '/dev/serial/by-id/usb-ITead_Sonoff_Zigbee_abc-if00-port0',
    label: 'ITead Sonoff Zigbee',
    kind: 'serial',
    target: '/dev/ttyUSB0',
  },
  { path: '/dev/dri/renderD128', label: 'Graphics card (video encoding)', kind: 'gpu', target: '/dev/dri/renderD128' },
];

function okJson(body) {
  return { ok: true, status: 200, json: async () => body };
}

function devicesOption(current) {
  return {
    name: 'devices',
    type: { kind: 'listOf', elem: { kind: 'str' } },
    default: [],
    current: current || [],
    ui: { widget: 'hostDevices' },
  };
}

async function loadedForm(current, fetchImpl) {
  const form = makeForm({
    options: [devicesOption(current)],
    fetch: fetchImpl || (async () => okJson({ devices: DEVICES })),
  });
  Object.assign(form, widget.state());
  await form.hdLoad('devices');
  return form;
}

test('hdLoad fills the detected devices and hdRows marks the selected one', async () => {
  const form = await loadedForm([DEVICES[0].path]);
  const rows = form.hdRows('devices');
  assert.deepEqual(rows.map((r) => [r.path, r.selected, r.missing]), [
    [DEVICES[0].path, true, false],
    [DEVICES[1].path, false, false],
  ]);
  assert.equal(form.hdStatus('devices'), 'Tick the devices this app may use.');
});

test('a selected device that is not plugged in stays listed as missing', async () => {
  const form = await loadedForm(['/dev/serial/by-id/usb-Gone-if00']);
  const missing = form.hdRows('devices').find((r) => r.path === '/dev/serial/by-id/usb-Gone-if00');
  assert.equal(missing.selected, true);
  assert.equal(missing.missing, true);
});

test('a bare port that has a by-id name is labelled, not missing', async () => {
  const form = await loadedForm(['/dev/ttyUSB0']);
  const row = form.hdRows('devices').find((r) => r.path === '/dev/ttyUSB0');
  assert.equal(row.missing, false);
  assert.equal(row.label, 'ITead Sonoff Zigbee');
});

test('hdToggle adds and removes paths', async () => {
  const form = await loadedForm([]);
  form.hdToggle('devices', DEVICES[1].path, true);
  form.hdToggle('devices', DEVICES[0].path, true);
  assert.deepEqual(form.values.devices, [DEVICES[1].path, DEVICES[0].path]);
  form.hdToggle('devices', DEVICES[1].path, false);
  assert.deepEqual(form.values.devices, [DEVICES[0].path]);
});

test('hdAddManual adds a typed path once and clears the input', async () => {
  const form = await loadedForm([]);
  form.hostDevicesManual = { devices: ' /dev/ttyS1 ' };
  form.hdAddManual('devices');
  form.hostDevicesManual = { devices: '/dev/ttyS1' };
  form.hdAddManual('devices');
  assert.deepEqual(form.values.devices, ['/dev/ttyS1']);
  assert.equal(form.hostDevicesManual.devices, '');
});

test('validate refuses entries that are not device paths', async () => {
  const form = await loadedForm(['/dev/ttyS1', 'ttyUSB0', '/dev/a:b']);
  const errs = widget.validate.call(form, 'devices');
  assert.equal(errs.length, 2);
  assert.match(errs[0], /ttyUSB0/);
});

test('a failed request shows its error and an empty server says so', async () => {
  const failed = await loadedForm([], async () => ({ ok: false, status: 500, json: async () => ({ error: 'boom' }) }));
  assert.equal(failed.hdStatus('devices'), 'boom');
  const empty = await loadedForm([], async () => okJson({ devices: [] }));
  assert.match(empty.hdStatus('devices'), /No USB sticks/);
});
