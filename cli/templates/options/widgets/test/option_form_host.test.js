'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const { makeForm, installGlobals } = require('./harness.js');

const optionFormPath = path.join(__dirname, '../../../../static/option_form.js');
const configurationPath = path.join(__dirname, '../../../configuration.html.hbs');
const widgetsDir = path.join(__dirname, '..');

function loadWidgets() {
  const files = [
    'registry.js',
    'exclusive_list_pair.js',
    'host_devices.js',
    'plugin_list.js',
    'primary_item_list.js',
    'provider_auth.js',
    'proxy_route_list.js',
  ];
  for (const f of files) {
    const p = path.join(widgetsDir, f);
    delete require.cache[require.resolve(p)];
    require(p);
  }
}

function loadOptionForm() {
  loadWidgets();
  globalThis.NeoOptionFormCore = require('../../../../static/option_form_core.js');
  const src = fs.readFileSync(optionFormPath, 'utf8');
  vm.runInThisContext(src, { filename: 'option_form.js' });
}

test('option_form.js no longer defines widget methods', () => {
  const src = fs.readFileSync(optionFormPath, 'utf8');
  for (const needle of [
    'elpModes(',
    'elpPrepareSave(',
    'paCatalog(',
    'paPrepareSave(',
    'pilSetPrimary(',
    'pluginInventory(',
    'addPluginUrl(',
    'initExclusiveListPair(',
    'initPluginList(',
    'initProviderAuth(',
  ]) {
    assert.equal(src.includes(needle), false, `option_form.js still contains ${needle}`);
  }
  assert.equal(src.includes('function neoWidget'), true);
  assert.equal(src.includes('NeoWidgets.mixins()'), true);
});

test('configuration.html.hbs loads registry then each widget then option_form_core.js and option_form.js', () => {
  const html = fs.readFileSync(configurationPath, 'utf8');
  const scripts = [
    '/static/widgets/registry.js',
    '/static/widgets/exclusive_list_pair.js',
    '/static/widgets/plugin_list.js',
    '/static/widgets/primary_item_list.js',
    '/static/widgets/provider_auth.js',
    '/static/widgets/proxy_route_list.js',
    '/static/option_form_core.js',
    '/static/option_form.js',
  ];
  let last = -1;
  for (const src of scripts) {
    const i = html.indexOf(src);
    assert.ok(i >= 0, `missing script ${src}`);
    assert.ok(i > last, `${src} must load after the previous widget script`);
    last = i;
  }
});

test('optionForm mixes registered widget methods onto the host', () => {
  installGlobals({});
  loadOptionForm();
  const form = optionForm();
  assert.equal(typeof form.elpModes, 'function');
  assert.equal(typeof form.setElpMode, 'function');
  assert.equal(typeof form.pilSetPrimary, 'function');
  assert.equal(typeof form.addPluginUrl, 'function');
  assert.equal(typeof form.pluginLabel, 'function');
  assert.equal(typeof form.paHint, 'function');
  assert.equal(typeof form.paPrepareSave, 'function');
});

test('save() posts exclusiveListPair payload from widget.prepareSave', async () => {
  const posts = [];
  const document = installGlobals({
    fetch: async (url, init) => {
      posts.push({ url, body: JSON.parse(init.body) });
      return { ok: true, json: async () => ({}), text: async () => '' };
    },
  });
  document.set('options-pane', {
    dataset: { service: 'tinyauth', saveEndpoint: '/save/tinyauth' },
  });
  loadOptionForm();
  const form = optionForm();
  form.serviceName = 'tinyauth';
  form.optionsByName = {
    users: { type: { kind: 'listOf', elem: { kind: 'str' } } },
    access: {
      name: 'access',
      type: {
        kind: 'attrsOf',
        elem: {
          kind: 'submodule',
          fields: [
            { name: 'allow', type: { kind: 'listOf', elem: { kind: 'str' }, values: ['immich'] } },
            { name: 'block', type: { kind: 'listOf', elem: { kind: 'str' }, values: ['immich'] } },
          ],
        },
      },
      ui: {
        widget: 'exclusiveListPair',
        keysFrom: { option: 'users', extract: 'beforeColon' },
        modes: [
          { id: 'open', label: 'All apps', active: [] },
          { id: 'allow', label: 'Allow list', active: ['allow'] },
          { id: 'block', label: 'Block list', active: ['block'] },
        ],
        save: { pruneEmptyEntries: true, omitIfEmpty: true },
      },
    },
  };
  form.values.users = ['alice:HASH', 'bob:HASH'];
  form.values.access = {
    alice: { allow: ['immich'], block: [] },
    bob: { allow: [], block: [] },
  };
  form.defaults.access = {};
  form.originals.access = form.cloneValue(form.values.access);
  form.initWidgets();

  await form.save();
  assert.equal(posts.length, 1);
  assert.equal(posts[0].url, '/save/tinyauth');
  assert.deepEqual(posts[0].body.access, { alice: { allow: ['immich'], block: [] } });
  assert.equal('bob' in (posts[0].body.access || {}), false);
});

test('save() includes empty pluginList when every plugin was removed', async () => {
  const posts = [];
  const document = installGlobals({
    fetch: async (url, init) => {
      posts.push({ url, body: JSON.parse(init.body) });
      return { ok: true, json: async () => ({}), text: async () => '' };
    },
  });
  document.set('options-pane', {
    dataset: { service: 'core', saveEndpoint: '/save-core/x' },
  });
  loadOptionForm();
  const form = optionForm();
  form.serviceName = 'core';
  form.isCore = true;
  form.optionsByName = {
    plugins: {
      name: 'plugins',
      type: { kind: 'attrsOf', elem: { kind: 'submodule' } },
      ui: { widget: 'pluginList' },
    },
  };
  form.values.plugins = {};
  form.defaults.plugins = {};
  form.originals.plugins = { old: { url: 'github:madebydamo/old', prefix: '' } };
  await form.save();
  assert.equal(posts.length, 1);
  assert.deepEqual(posts[0].body.plugins, {});
});

test('initForm does not report dirty after providerAuth canonicalizes Nix nulls', () => {
  const seed = [{
    name: 'llm',
    type: {
      kind: 'submodule',
      fields: [
        { name: 'provider', type: { kind: 'nullOr', elem: { kind: 'enum', values: ['xai'] } }, default: null },
        { name: 'apiKey', type: { kind: 'nullOr', elem: { kind: 'str' } }, default: null },
        { name: 'model', type: { kind: 'nullOr', elem: { kind: 'str' } }, default: 'grok-build-latest' },
        { name: 'baseUrl', type: { kind: 'nullOr', elem: { kind: 'str' } }, default: null },
      ],
    },
    default: { provider: null, apiKey: null, model: 'grok-build-latest', baseUrl: null },
    current: { provider: 'xai', apiKey: 'secret', model: 'grok-build-latest', baseUrl: null },
    ui: {
      widget: 'providerAuth',
      catalog: [
        { id: 'xai', label: 'xAI', hasApiKey: true, hasOauth: true, oauthFlow: 'device_code', models: ['grok-4'] },
      ],
    },
  }];
  const document = installGlobals({
    fetch: async () => ({
      ok: true,
      status: 200,
      json: async () => ({ ok: true, status: { logged_in: false } }),
    }),
  });
  document.set('options-seed', { textContent: JSON.stringify(seed) });
  document.set('options-pane', {
    dataset: { service: 'hermes', saveEndpoint: '/save/hermes' },
  });
  loadOptionForm();
  const form = optionForm();
  form.initForm();
  assert.equal(form.values.llm.baseUrl, '');
  assert.equal(form.isAtOriginal('llm'), true);
});

test('makeForm collectSave still matches optionForm widget dispatch', () => {
  loadWidgets();
  const options = [{
    name: 'telegramAllowedUserId',
    type: { kind: 'listOf', elem: { kind: 'int' } },
    default: [],
    current: [1, 2],
    ui: { widget: 'primaryItemList', entryLabel: 'Home channel' },
  }];
  const isolated = makeForm({ options });
  isolated.initWidgets();
  isolated.pilSetPrimary('telegramAllowedUserId', 1);
  assert.deepEqual(isolated.values.telegramAllowedUserId, [2, 1]);
  assert.deepEqual(isolated.collectSave().telegramAllowedUserId, [2, 1]);
});

function proxyRouteForm(posts, current) {
  const document = installGlobals({
    fetch: async (url, init) => {
      posts.push({ url, body: JSON.parse(init.body) });
      return { ok: true, json: async () => ({}), text: async () => '' };
    },
  });
  document.set('options-pane', {
    dataset: { service: 'swag', saveEndpoint: '/save/swag' },
  });
  loadOptionForm();
  const form = optionForm();
  form.serviceName = 'swag';
  form.optionsByName = {
    proxyPass: {
      name: 'proxyPass',
      type: { kind: 'attrsOf', elem: { kind: 'str' } },
      ui: { widget: 'proxyRouteList' },
    },
  };
  form.values.proxyPass = form.cloneValue(current);
  form.defaults.proxyPass = {};
  form.originals.proxyPass = form.cloneValue(current);
  form.initWidgets();
  return form;
}

test('save() is blocked while a proxyRouteList row is invalid', async () => {
  const posts = [];
  const form = proxyRouteForm(posts, {});
  const id = form.prlAdd('proxyPass');
  form.prlSet('proxyPass', id, 'domain', 'https://octo.example.com');
  form.prlSet('proxyPass', id, 'upstream', 'http://192.168.1.2:8123');
  assert.equal(form.widgetValidationErrors().length, 1);
  await form.save();
  assert.equal(posts.length, 0);
  assert.equal(form.saveFlash, 'err');
  assert.match(form.saveError, /hostname/);

  form.prlSet('proxyPass', id, 'domain', 'octo.example.com');
  await form.save();
  assert.equal(posts.length, 1);
  assert.deepEqual(posts[0].body.proxyPass, { 'octo.example.com': 'http://192.168.1.2:8123' });
});

test('save() omits proxyRouteList when every route was removed', async () => {
  const posts = [];
  const form = proxyRouteForm(posts, { 'a.example.com': 'http://10.0.0.2:80' });
  form.prlRemove('proxyPass', form.prlRows('proxyPass')[0].id);
  await form.save();
  assert.equal(posts.length, 1);
  assert.equal('proxyPass' in posts[0].body, false);
});

test('new attrsOf submodule entries keep nullOr fields null', () => {
  installGlobals({});
  loadOptionForm();
  const form = optionForm();
  const elem = {
    kind: 'submodule',
    fields: [
      { name: 'type', type: { kind: 'enum', values: ['files', 'postgres'] }, default: null },
      { name: 'maxRows', type: { kind: 'nullOr', elem: { kind: 'int', min: 1 } }, default: null },
      { name: 'postgres.host', type: { kind: 'nullOr', elem: { kind: 'str' } }, default: null },
      { name: 'grants', type: { kind: 'listOf', elem: { kind: 'str' } }, default: [] },
    ],
  };
  assert.deepEqual(form.defaultForType(elem), {
    type: 'files',
    maxRows: null,
    'postgres.host': null,
    grants: [],
  });
});

test('visibleWhen supports bool and opt=value rules, top level and per attrsOf entry', () => {
  installGlobals({});
  loadOptionForm();
  const form = optionForm();
  form.optionsByName = {
    'auth.enabled': {},
    'auth.publicPaths': { visibleWhen: 'auth.enabled' },
    'mode': {},
    'tenant': { visibleWhen: 'mode=entra' },
  };
  form.values = { 'auth.enabled': false, mode: 'generic', oauth: { a: { type: 'entra' }, b: {} } };
  assert.equal(form.isFieldVisible('auth.publicPaths'), false);
  assert.equal(form.isFieldVisible('tenant'), false);
  form.values['auth.enabled'] = true;
  form.values.mode = 'entra';
  assert.equal(form.isFieldVisible('auth.publicPaths'), true);
  assert.equal(form.isFieldVisible('tenant'), true);
  assert.equal(form.isEntryFieldVisible('oauth', 'a', 'type=entra'), true);
  assert.equal(form.isEntryFieldVisible('oauth', 'a', 'type=generic'), false);
  assert.equal(form.isEntryFieldVisible('oauth', 'b', 'type=generic'), true);
  assert.equal(form.isEntryFieldVisible('oauth', 'a', ''), true);
});

test('visibleWhen opt=a,b shows the field for any listed value', () => {
  installGlobals({});
  loadOptionForm();
  const form = optionForm();
  form.optionsByName = { format: {}, keep: { visibleWhen: 'format=zfs,encrypted' } };
  form.values = { format: 'files', oauth: { a: { type: 'b' } } };
  assert.equal(form.isFieldVisible('keep'), false);
  form.values.format = 'encrypted';
  assert.equal(form.isFieldVisible('keep'), true);
  form.values.format = 'zfs';
  assert.equal(form.isFieldVisible('keep'), true);
  assert.equal(form.isEntryFieldVisible('oauth', 'a', 'type=a,b'), true);
  assert.equal(form.isEntryFieldVisible('oauth', 'a', 'type=a,c'), false);
});

const entryOption = (kind) => ({
  name: 'rows',
  type: {
    kind,
    elem: {
      kind: 'submodule',
      fields: [
        { name: 'ports', type: { kind: 'listOf', elem: { kind: 'port', min: 80 } } },
        { name: 'labels', type: { kind: 'attrsOf', elem: { kind: 'str' } } },
        { name: 'apps', type: { kind: 'listOf', elem: { kind: 'str' } } },
      ],
    },
  },
});

test('fields inside an entry work the same for attrsOf keys and listOf indexes', () => {
  loadWidgets();
  for (const [kind, key, current] of [
    ['attrsOf', 'a', { a: { ports: [], labels: {}, apps: [] } }],
    ['listOf', 0, [{ ports: [], labels: {}, apps: [] }]],
  ]) {
    const form = makeForm({ options: [{ ...entryOption(kind), current }] });
    const before = form.values.rows;
    const entry = () => form.values.rows[key];

    form.addNestedListItem('rows', key, 'ports');
    assert.deepEqual(entry().ports, [80]);
    assert.notEqual(form.values.rows, before, 'outer value replaced so Alpine re-renders');
    assert.equal(Array.isArray(form.values.rows), kind === 'listOf');
    form.removeNestedListItem('rows', key, 'ports', 0);
    assert.deepEqual(entry().ports, []);

    const input = { value: ' k ' };
    form.addNestedAttrItem('rows', key, 'labels', input);
    assert.deepEqual(entry().labels, { k: '' });
    assert.equal(input.value, '');
    form.removeNestedAttrItem('rows', key, 'labels', 'k');
    assert.deepEqual(entry().labels, {});

    form.toggleNestedListChoice('rows', key, 'apps', 'x', true);
    assert.deepEqual(entry().apps, ['x']);
    assert.equal(Array.isArray(form.values.rows), kind === 'listOf');
    form.toggleNestedListChoice('rows', key, 'apps', 'x', false);
    assert.deepEqual(entry().apps, []);
  }
});

test('a list entry past the end is padded; a missing attrs entry is left alone', () => {
  loadWidgets();
  const list = makeForm({ options: [{ ...entryOption('listOf'), current: [] }] });
  list.addNestedListItem('rows', 1, 'ports');
  assert.equal(list.values.rows.length, 2);
  assert.deepEqual(list.values.rows[1].ports, [80]);

  const attrs = makeForm({ options: [{ ...entryOption('attrsOf'), current: {} }] });
  attrs.addNestedListItem('rows', 'nope', 'ports');
  assert.deepEqual(attrs.values.rows, {});
});

test('visibleWhen on an entry field works for list indexes too', () => {
  loadWidgets();
  const form = makeForm({ options: [{ ...entryOption('listOf'), current: [{ mode: 'a' }, { mode: 'b' }] }] });
  assert.equal(form.isEntryFieldVisible('rows', 0, 'mode=a'), true);
  assert.equal(form.isEntryFieldVisible('rows', 1, 'mode=a'), false);
  assert.equal(form.isEntryFieldVisible('rows', 1, ''), true);
});

test('save() leaves out attrsOf entry fields that equal their entry defaults', async () => {
  const posts = [];
  const document = installGlobals({
    fetch: async (url, init) => {
      posts.push({ url, body: JSON.parse(init.body) });
      return { ok: true, json: async () => ({}), text: async () => '' };
    },
  });
  document.set('options-pane', { dataset: { service: 'virtual-tester', saveEndpoint: '/save/virtual-tester' } });
  loadOptionForm();
  const form = optionForm();
  form.serviceName = 'virtual-tester';
  form.optionsByName = {
    testers: {
      name: 'testers',
      type: { kind: 'attrsOf', elem: { kind: 'submodule' } },
      // Each entry's own defaults (here: what each app ships).
      entryDefaults: {
        kpi: { enabled: true, schedule: '*-*-* 05:00:00', model: 'opus' },
        tmr: { enabled: true, schedule: '*-*-* 06:40:00', model: 'sonnet' },
      },
    },
  };
  form.values.testers = {
    kpi: { enabled: true, schedule: '*-*-* 04:00:00', model: 'opus' },
    tmr: { enabled: true, schedule: '*-*-* 06:40:00', model: 'sonnet' },
    extra: { enabled: false },
  };
  form.defaults.testers = {};
  form.originals.testers = {};
  await form.save();
  assert.equal(posts.length, 1);
  assert.deepEqual(posts[0].body.testers, {
    kpi: { schedule: '*-*-* 04:00:00' },
    tmr: {},
    extra: { enabled: false },
  });
});

test('save() omits an attrsOf whose entries all equal their entry defaults', async () => {
  const posts = [];
  const document = installGlobals({
    fetch: async (url, init) => {
      posts.push({ url, body: JSON.parse(init.body) });
      return { ok: true, json: async () => ({}), text: async () => '' };
    },
  });
  document.set('options-pane', { dataset: { service: 'virtual-tester', saveEndpoint: '/save/virtual-tester' } });
  loadOptionForm();
  const form = optionForm();
  form.serviceName = 'virtual-tester';
  form.optionsByName = {
    testers: {
      name: 'testers',
      type: { kind: 'attrsOf', elem: { kind: 'submodule' } },
      entryDefaults: { kpi: { schedule: '*-*-* 05:00:00' } },
    },
  };
  form.values.testers = { kpi: { schedule: '*-*-* 05:00:00' } };
  form.defaults.testers = { kpi: { schedule: '*-*-* 05:00:00' } };
  form.originals.testers = form.values.testers;
  await form.save();
  assert.equal(posts.length, 1);
  assert.equal('testers' in posts[0].body, false);
});

test('collectSave writes nested submodule fields of an entry as tables', () => {
  installGlobals({});
  loadOptionForm();
  const form = optionForm();
  const elem = {
    kind: 'submodule',
    fields: [
      { name: 'postgres.password', type: { kind: 'nullOr', elem: { kind: 'str' } }, secret: true },
    ],
  };
  form.optionsByName = { datapools: { name: 'datapools', type: { kind: 'attrsOf', elem } } };
  form.defaults = { datapools: {} };
  form.values = { datapools: { bank: { 'postgres.password': 'secret' } } };
  assert.deepEqual(form.collectSave(), { datapools: { bank: { postgres: { password: 'secret' } } } });

  form.optionsByName.datapools.entryDefaults = { bank: {} };
  assert.deepEqual(form.collectSave(), { datapools: { bank: { postgres: { password: 'secret' } } } });
});
