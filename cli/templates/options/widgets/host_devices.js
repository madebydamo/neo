// hostDevices: listOf device paths, picked from the devices the server has now
// (GET /widget/host-devices) or typed by hand.
(function (root) {
  if (!root.NeoWidgets) {
    throw new Error('registry.js must load before host_devices.js');
  }

  function hdState(optionName) {
    return this.hostDevices[optionName] || { loading: false, error: '', items: [] };
  }

  function hdSet(form, optionName, patch) {
    form.hostDevices = {
      ...form.hostDevices,
      [optionName]: { ...hdState.call(form, optionName), ...patch },
    };
  }

  async function hdLoad(optionName) {
    hdSet(this, optionName, { loading: true, error: '' });
    try {
      const res = await fetch('/widget/host-devices', { headers: { Accept: 'application/json' } });
      const body = await window.NeoUtil.readJson(res, 'Could not list the devices');
      hdSet(this, optionName, { loading: false, items: Array.isArray(body.devices) ? body.devices : [] });
    } catch (e) {
      hdSet(this, optionName, { loading: false, error: (e && e.message) || String(e) });
    }
  }

  function hdRows(optionName) {
    const selected = (this.values[optionName] || []).filter((p) => typeof p === 'string');
    const items = hdState.call(this, optionName).items;
    const rows = items.map((d) => ({
      path: d.path,
      label: d.label,
      kind: d.kind,
      selected: selected.includes(d.path),
      missing: false,
    }));
    selected.forEach((p) => {
      if (items.some((d) => d.path === p)) return;
      const same = items.find((d) => d.target === p);
      rows.push({
        path: p,
        label: same ? same.label : 'Not found on the server now',
        kind: same ? same.kind : '',
        selected: true,
        missing: !same,
      });
    });
    return rows;
  }

  function hdToggle(optionName, path, on) {
    const list = this.ensureList(optionName).filter((p) => p !== path);
    if (on) list.push(path);
    this.values[optionName] = list;
  }

  function hdStatus(optionName) {
    const st = hdState.call(this, optionName);
    if (st.loading) return 'Looking for devices on the server…';
    if (st.error) return st.error;
    if (st.items.length === 0) {
      return 'No USB sticks or graphics cards found on the server. Plug the device in, then Refresh.';
    }
    return 'Tick the devices this app may use.';
  }

  function hdAddManual(optionName) {
    const raw = (this.hostDevicesManual[optionName] || '').trim();
    if (!raw) return;
    if (!(this.values[optionName] || []).includes(raw)) this.hdToggle(optionName, raw, true);
    this.hostDevicesManual = { ...this.hostDevicesManual, [optionName]: '' };
  }

  function hdValidate(optionName) {
    return (this.values[optionName] || [])
      .filter((p) => typeof p !== 'string' || !/^\/dev\/[^:,\s]+$/.test(p))
      .map((p) => `"${p}" is not a device path (/dev/…).`);
  }

  const widget = {
    name: 'hostDevices',
    state: () => ({ hostDevices: {}, hostDevicesManual: {} }),
    mixins: { hdState, hdLoad, hdRows, hdToggle, hdStatus, hdAddManual },
    init(optionName) {
      this.hdLoad(optionName);
    },
    validate: hdValidate,
  };
  root.NeoWidgets.register(widget.name, widget);
  if (typeof module === 'object' && module.exports) module.exports = widget;
})(typeof globalThis !== 'undefined' ? globalThis : this);
