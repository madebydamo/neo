// Flake update dialog: lets the operator choose which current flake inputs to update
// and optionally activate the updated configuration in one step.
(function (root, factory) {
  var api = factory((root && root.NeoUtil) || require('./neo_util.js'));
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root && root.document) {
    root.NeoUpdateDialog = api;
    api.autostart(root);
  }
})(typeof window !== 'undefined' ? window : null, function (NeoUtil) {
  'use strict';

  /**
   * Build the POST /flake/update JSON payload.
   * Returns null when inputs were listed and none are checked.
   * When every listed input is checked (or none were locked yet), sends all_inputs: true
   * so newly-added plugins in settings.toml are included too.
   */
  function buildPayload(allInputs, selectedIds, activate) {
    var list = Array.isArray(allInputs) ? allInputs : [];
    var picked = Array.isArray(selectedIds) ? selectedIds.filter(Boolean) : [];
    var act = !!activate;
    if (list.length === 0) {
      return { all_inputs: true, inputs: [], activate: act };
    }
    if (picked.length === 0) {
      return null;
    }
    if (picked.length >= list.length) {
      return { all_inputs: true, inputs: [], activate: act };
    }
    return { all_inputs: false, inputs: picked, activate: act };
  }

  function submitLabel(activate) {
    return activate ? 'Update & Activate' : 'Update';
  }

  function modalTitle(activate) {
    return activate ? 'Update & Activate' : 'Update';
  }

  function toggleAllAction(total, selected) {
    return total > 0 && selected >= total ? 'none' : 'all';
  }

  function templateSkipped(allInputs, selectedIds) {
    var list = Array.isArray(allInputs) ? allInputs : [];
    var picked = Array.isArray(selectedIds) ? selectedIds : [];
    if (picked.length === 0) return false;
    var hasNeo = list.some(function (inp) {
      return inp && inp.id === 'neo';
    });
    return hasNeo && picked.indexOf('neo') === -1;
  }

  function formatMeta(inp) {
    if (!inp) return '';
    var parts = [];
    if (inp.date) parts.push(inp.date);
    if (inp.rev) parts.push(inp.rev);
    return parts.join(' · ');
  }

  /** Respect NeoLocks so disabled state changes never override an active lock. */
  function setButtonDisabled(btn, disabled) {
    if (!btn) return;
    if (btn.hasAttribute('data-neo-locked')) {
      btn.setAttribute('data-neo-was-disabled', disabled ? '1' : '0');
      btn.disabled = true;
    } else {
      btn.disabled = !!disabled;
    }
  }

  function autostart(win) {
    var doc = win.document;
    var loadedInputs = [];
    var loadSeq = 0;
    var loading = false;
    var submitting = false;
    var loadError = false;

    function elements() {
      return {
        dlg: doc.getElementById('update-dialog'),
        form: doc.getElementById('update-dialog-form'),
        body: doc.getElementById('update-dialog-body'),
        activate: doc.getElementById('update-dialog-activate'),
        submit: doc.getElementById('update-dialog-submit'),
      };
    }

    function selectedInputIds(body) {
      if (!body) return [];
      var boxes = body.querySelectorAll('input[data-update-input]');
      var out = [];
      for (var i = 0; i < boxes.length; i++) {
        if (boxes[i].checked) out.push(boxes[i].getAttribute('data-update-input'));
      }
      return out;
    }

    function syncState() {
      var els = elements();
      var activate = !!(els.activate && els.activate.checked);
      var picked = selectedInputIds(els.body);
      var payload = buildPayload(loadedInputs, picked, activate);

      if (els.body) {
        var countEl = els.body.querySelector('[data-el="update-count"]');
        if (countEl) countEl.textContent = picked.length + '/' + loadedInputs.length;
        var toggleBtn = els.body.querySelector('[data-act="update-toggle-all"]');
        if (toggleBtn) {
          var action = toggleAllAction(loadedInputs.length, picked.length);
          toggleBtn.dataset.action = action;
          toggleBtn.textContent = action === 'none' ? 'Select none' : 'Select all';
        }
        var hintEl = els.body.querySelector('[data-el="update-hint"]');
        if (hintEl) {
          if (loadedInputs.length > 0 && picked.length === 0) {
            hintEl.textContent = 'Select at least one input to update.';
            hintEl.className = 'text-xs text-warning mt-2';
          } else if (templateSkipped(loadedInputs, picked)) {
            hintEl.textContent = "Template files won't be refreshed while neo is unchecked.";
            hintEl.className = 'text-xs text-base-content/60 mt-2';
          } else {
            hintEl.textContent = '';
            hintEl.className = 'hidden';
          }
        }
      }

      if (els.submit) {
        els.submit.textContent = submitting ? 'Starting…' : submitLabel(activate);
        setButtonDisabled(els.submit, loading || submitting || loadError || payload === null);
      }
    }

    function renderInputs(body, inputs) {
      var h = NeoUtil.h;
      body.innerHTML = '';
      if (!inputs.length) {
        body.appendChild(
          h(
            'div',
            { class: 'rounded-box bg-base-200/60 border border-base-300 px-3 py-2.5 text-xs text-base-content/70' },
            doc.createTextNode('No locked inputs found yet — all flake inputs will be updated.')
          )
        );
        return;
      }

      var header = h(
        'div',
        { class: 'flex items-center justify-between gap-2 mb-1.5' },
        h(
          'span',
          { class: 'text-xs font-medium text-base-content/70' },
          doc.createTextNode('Flake inputs '),
          h('span', { class: 'tabular-nums opacity-70', attrs: { 'data-el': 'update-count' } })
        ),
        h('button', {
          type: 'button',
          class: 'btn btn-ghost btn-xs text-xs font-normal',
          attrs: { 'data-act': 'update-toggle-all' },
          on: {
            click: function () {
              var boxes = body.querySelectorAll('input[data-update-input]');
              var check = this.dataset.action !== 'none';
              for (var i = 0; i < boxes.length; i++) boxes[i].checked = check;
              syncState();
            },
          },
        })
      );

      var list = h('div', {
        class: 'rounded-box border border-base-300 divide-y divide-base-300/70 max-h-60 overflow-y-auto',
      });

      inputs.forEach(function (inp) {
        var meta = formatMeta(inp);
        var cb = h('input', {
          type: 'checkbox',
          class: 'checkbox checkbox-sm checkbox-primary shrink-0',
          checked: true,
          attrs: { 'data-update-input': inp.id },
          on: { change: syncState },
        });
        var titleRow = h(
          'span',
          { class: 'min-w-0 flex-1 flex items-center gap-1.5' },
          h('span', {
            class: 'text-sm font-mono font-medium truncate',
            text: inp.label || inp.id,
            title: inp.id,
          }),
          inp.is_plugin ? h('span', { class: 'badge badge-xs badge-ghost shrink-0', text: 'plugin' }) : null
        );
        var metaEl = meta
          ? h('span', {
              class: 'text-[11px] font-mono text-base-content/50 shrink-0 tabular-nums',
              text: meta,
            })
          : null;
        list.appendChild(
          h(
            'label',
            {
              class:
                'flex items-center gap-2.5 px-3 py-2 cursor-pointer hover:bg-base-200/50 transition-colors select-none',
            },
            cb,
            titleRow,
            metaEl
          )
        );
      });

      var hint = h('p', { class: 'hidden', attrs: { 'data-el': 'update-hint' } });
      body.appendChild(header);
      body.appendChild(list);
      body.appendChild(hint);
    }

    function openDialog() {
      var els = elements();
      if (!els.dlg || !els.body) return;
      var seq = ++loadSeq;
      loadedInputs = [];
      loading = true;
      submitting = false;
      loadError = false;
      if (els.activate) els.activate.checked = false;
      els.body.innerHTML =
        '<div class="flex items-center justify-center gap-2 py-6 text-sm text-base-content/55">' +
        '<span class="loading loading-spinner loading-sm"></span>Loading flake inputs…</div>';
      syncState();
      if (!els.dlg.open) els.dlg.showModal();

      win
        .fetch('/flake/inputs', { credentials: 'same-origin' })
        .then(function (res) {
          return NeoUtil.readJson(res, 'Could not load flake inputs');
        })
        .then(function (data) {
          if (seq !== loadSeq) return;
          loadedInputs = Array.isArray(data && data.inputs) ? data.inputs : [];
          loading = false;
          renderInputs(els.body, loadedInputs);
          syncState();
        })
        .catch(function (err) {
          if (seq !== loadSeq) return;
          loading = false;
          loadError = true;
          els.body.innerHTML = '';
          els.body.appendChild(
            NeoUtil.h('div', {
              class: 'alert alert-error alert-soft text-sm',
              text: (err && err.message) || 'Could not load flake inputs.',
            })
          );
          syncState();
        });
    }

    function handleSubmit(ev) {
      ev.preventDefault();
      if (loading || submitting || loadError) return;
      var els = elements();
      var activate = !!(els.activate && els.activate.checked);
      var payload = buildPayload(loadedInputs, selectedInputIds(els.body), activate);
      if (!payload) return;

      submitting = true;
      syncState();

      NeoUtil.postJson('/flake/update', payload)
        .then(function (res) {
          var locks = win.NeoLocks;
          var checkLocked = locks && locks.handleFetch ? locks.handleFetch(res) : Promise.resolve(false);
          return checkLocked.then(function (locked) {
            if (locked) return null;
            return res.text().then(function (text) {
              if (!res.ok) throw new Error(text || 'Update failed (' + res.status + ').');
              return text;
            });
          });
        })
        .then(function (html) {
          submitting = false;
          if (html == null) {
            syncState();
            return;
          }
          if (els.dlg && els.dlg.open) els.dlg.close();
          if (win.NeoOpMonitor && win.NeoOpMonitor.openChanges) {
            win.NeoOpMonitor.openChanges(modalTitle(payload.activate), html);
          }
        })
        .catch(function (err) {
          submitting = false;
          syncState();
          NeoUtil.toast((err && err.message) || 'Update failed', 'error');
        });
    }

    NeoUtil.onReady(doc, function () {
      var els = elements();
      if (!els.dlg) return;
      doc.addEventListener('click', function (e) {
        if (e.target && e.target.closest && e.target.closest('[data-neo-update-open]')) {
          openDialog();
        }
      });
      var cancel = els.dlg.querySelector('[data-neo-update-cancel]');
      if (cancel) {
        cancel.addEventListener('click', function () {
          els.dlg.close();
        });
      }
      if (els.activate) els.activate.addEventListener('change', syncState);
      if (els.form) els.form.addEventListener('submit', handleSubmit);
      els.dlg.addEventListener('close', function () {
        loadSeq++;
        loading = false;
        submitting = false;
        loadError = false;
      });
    });
  }

  return {
    buildPayload: buildPayload,
    submitLabel: submitLabel,
    modalTitle: modalTitle,
    toggleAllAction: toggleAllAction,
    templateSkipped: templateSkipped,
    formatMeta: formatMeta,
    autostart: autostart,
  };
});
