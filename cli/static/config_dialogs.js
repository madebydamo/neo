// Config page dialogs outside the panes: settings.toml download/upload, changes modal, unit logs, option helper.

(function () {
  function showFailure(msg) {
    var status = document.getElementById('settings-toml-status');
    if (status) status.innerHTML = '<div class="alert alert-error text-sm">' + msg + '</div>';
  }

  // A plain <a href="/settings/download"> would replace the page inside the navigator iframe.
  function downloadSettingsToml() {
    fetch('/settings/download')
      .then(function (res) {
        if (!res.ok) {
          throw new Error(res.status === 404 ? 'settings.toml not found' : 'Download failed');
        }
        return res.blob();
      })
      .then(function (blob) {
        var url = URL.createObjectURL(blob);
        var a = document.createElement('a');
        a.href = url;
        a.download = 'settings.toml';
        document.body.appendChild(a);
        a.click();
        document.body.removeChild(a);
        setTimeout(function () {
          URL.revokeObjectURL(url);
        }, 1000);
      })
      .catch(function (err) {
        neoToast('Download failed: ' + err, 'error');
        showFailure('Download failed');
      });
  }

  function confirmUpload(input) {
    var file = input.files && input.files[0];
    input.value = '';
    if (!file) return;
    NeoUtil.confirm(
      'Replace working-tree settings.toml with "' +
        file.name +
        '"? Review pending changes and apply to activate.',
      { okLabel: 'Replace' }
    ).then(function (ok) {
      if (ok) uploadSettingsToml(file);
    });
  }

  function uploadSettingsToml(file) {
    var status = document.getElementById('settings-toml-status');
    file
      .text()
      .then(function (text) {
        return fetch('/settings/upload', {
          method: 'POST',
          headers: { 'Content-Type': 'text/plain; charset=utf-8' },
          body: text,
        });
      })
      .then(function (res) {
        // 409: refused by an operation lock (toast, nothing to show in the card).
        if (res.status === 409 && window.NeoLocks) {
          return window.NeoLocks.handleFetch(res).then(function () {
            return null;
          });
        }
        return res.text();
      })
      .then(function (html) {
        if (html != null && status) status.innerHTML = html;
      })
      .catch(function (err) {
        neoToast('Upload failed: ' + err, 'error');
        showFailure('Upload failed');
      });
  }

  document.addEventListener('click', function (e) {
    if (e.target.closest && e.target.closest('[data-neo-settings-download]')) downloadSettingsToml();
  });
  document.addEventListener('change', function (e) {
    if (e.target.matches && e.target.matches('input[data-neo-settings-upload]')) confirmUpload(e.target);
  });

  document.addEventListener('click', function (e) {
    var b = e.target.closest && e.target.closest('[data-neo-changes-open]');
    if (!b || !document.getElementById('changes-modal')) return;
    NeoOpMonitor.openChanges(b.getAttribute('data-neo-changes-title') || '', undefined, b.getAttribute('data-neo-changes-time'));
    htmx.ajax('GET', b.getAttribute('data-neo-changes-open'), { target: '#changes-body', swap: 'innerHTML' });
  });

  var currentLogSource = null;
  var unitLogsPane = null;

  function setLogConn(state) {
    var el = document.getElementById('log-conn');
    if (!el) return;
    el.setAttribute('data-conn', state);
    el.textContent = NeoOpMonitor.connLabel(state);
  }

  function ensureUnitLogsPane() {
    if (unitLogsPane) return unitLogsPane;
    var host = document.getElementById('logs-output');
    var api = window.NeoOpMonitor && window.NeoOpMonitor.logPane;
    if (!host || !api) return null;
    host.innerHTML = api.markup({ clear: true });
    unitLogsPane = api.bind(host.querySelector('.neo-op-output'), window);
    return unitLogsPane;
  }

  function openUnitLogs(unit) {
    var dlg = document.getElementById('logs-dialog');
    var nameEl = document.getElementById('log-unit');
    var pane = ensureUnitLogsPane();
    if (!dlg || !nameEl || !pane) return;
    nameEl.textContent = unit;
    pane.clear();
    setLogConn('connecting');
    stopUnitLogs();
    dlg.showModal();
    pane.append('connecting live logs...\n');
    var es = new EventSource('/sse/logs/' + encodeURIComponent(unit));
    currentLogSource = es;
    es.onopen = function () { setLogConn('live'); };
    es.onmessage = function (e) {
      pane.append(e.data + '\n');
    };
    es.onerror = function () {
      setLogConn('reconnecting');
      pane.append('[live connection hiccup; may resume]\n');
    };
    dlg.dataset.unit = unit;
  }
  function stopUnitLogs() {
    if (!currentLogSource) return;
    var prev = currentLogSource;
    currentLogSource = null;
    prev.onopen = null;
    prev.onmessage = null;
    prev.onerror = null;
    try { prev.close(); } catch (e) {}
  }
  var ld = document.getElementById('logs-dialog');
  if (ld) {
    ld.addEventListener('close', stopUnitLogs);
  }
  document.addEventListener('click', function (e) {
    var b = e.target.closest && e.target.closest('[data-neo-unit-logs]');
    if (b) openUnitLogs(b.getAttribute('data-neo-unit-logs'));
  });

  var helperDialogOnApply = null;
  window.openHelperDialog = function (helper, onApply) {
    var dlg = document.getElementById('helper-dialog');
    var title = document.getElementById('helper-dialog-title');
    var desc = document.getElementById('helper-dialog-desc');
    var fields = document.getElementById('helper-dialog-fields');
    var form = document.getElementById('helper-dialog-form');
    if (!dlg || !fields || !form) return;
    helperDialogOnApply = onApply;
    if (title) title.textContent = helper.label || 'Helper';
    if (desc) {
      desc.textContent = helper.description || '';
      desc.style.display = helper.description ? '' : 'none';
    }
    fields.innerHTML = '';
    (helper.inputs || []).forEach(function (inp) {
      var h = NeoUtil.h;
      // Helpers may come from plugins: the label is text, never markup.
      var wrap = h('div', { class: 'flex flex-col w-full' },
        h('label', { class: 'label py-1' },
          h('span', { class: 'label-text text-sm', text: inp.label || inp.name },
            inp.required !== false && h('span', { class: 'text-error', text: ' *' }))));
      var el;
      if (inp.type === 'bool') {
        el = h('input', { type: 'checkbox', class: 'toggle toggle-primary toggle-sm', checked: !!inp.default });
      } else if (inp.type === 'enum' && inp.values && inp.values.length) {
        el = h('select', { class: 'select select-sm w-full font-mono' }, ...inp.values.map(function (v) {
          return h('option', { value: v, text: v });
        }));
      } else {
        el = h('input', {
          type: inp.type === 'password' ? 'password' : (inp.type === 'int' ? 'number' : 'text'),
          class: 'input input-sm w-full font-mono',
        });
        if (inp.placeholder) el.placeholder = inp.placeholder;
        if (inp.type === 'password') el.autocomplete = 'new-password';
        if (inp.default != null) el.value = String(inp.default);
      }
      el.name = inp.name;
      el.dataset.helperInput = inp.name;
      el.dataset.helperType = inp.type || 'str';
      el.required = inp.required !== false;
      wrap.appendChild(el);
      fields.appendChild(wrap);
    });
    form.onsubmit = function (ev) {
      ev.preventDefault();
      var inputs = {};
      var nodes = fields.querySelectorAll('[data-helper-input]');
      for (var i = 0; i < nodes.length; i++) {
        var node = nodes[i];
        var name = node.dataset.helperInput;
        var t = node.dataset.helperType || 'str';
        if (t === 'bool') {
          inputs[name] = !!node.checked;
        } else if (t === 'int') {
          inputs[name] = node.value === '' ? null : Number(node.value);
        } else {
          inputs[name] = node.value;
        }
      }
      var cb = helperDialogOnApply;
      dlg.close();
      if (typeof cb === 'function') cb(inputs);
      return false;
    };
    dlg.showModal();
    var first = fields.querySelector('input, select');
    if (first) setTimeout(function () { first.focus(); }, 50);
  };
  var hd = document.getElementById('helper-dialog');
  if (hd) {
    var cancel = hd.querySelector('[data-neo-helper-cancel]');
    if (cancel) cancel.addEventListener('click', function () { hd.close(); });
    // openHelperDialog sets the real handler; never navigate before that.
    var hform = document.getElementById('helper-dialog-form');
    if (hform) hform.addEventListener('submit', function (ev) { ev.preventDefault(); });
    hd.addEventListener('close', function () {
      helperDialogOnApply = null;
      var fields = document.getElementById('helper-dialog-fields');
      if (fields) fields.innerHTML = '';
    });
  }
})();
