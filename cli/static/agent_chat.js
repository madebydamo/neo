// agent_chat.js — the assistant chat drawer (Hermes via /agent/*).
//
// NeoAgent.open(context, { title, starter }) opens the drawer for a context
// ("general", "service:<name>", "guide:<id>"), resumes that chat and, for a
// new chat with a starter, sends it. Turns stream Hermes' session SSE events
// (assistant.delta, tool.*, approval.request, assistant.completed, …).
// Assistant replies are rendered server-side (/agent/render, same Markdown and
// neo links as guides); /proposals/<id> links in a reply become the proposal
// card (Save / Save & apply / Reject).
//
// This file sends turns, opens chats and wires the drawer. The rest lives in
// the drawer namespace NeoAgentChat, loaded before it: agent_chat_log.js
// (state, message log, view), agent_chat_turn.js (a turn's timeline),
// agent_chat_approvals.js (approval cards), agent_chat_status.js (phase,
// status line, header, reload, polling), agent_chat_history.js (past chats).
(function (root) {
  'use strict';

  var core = root.NeoAgentCore;
  var h = root.NeoUtil.h;
  var A = root.NeoAgentChat;
  var state = A.state;
  var parseSavedRun = core.parseSavedRun;
  var parseSse = core.parseSse;
  var toolLabel = core.toolLabel;
  var toolCallsFromMessages = core.toolCallsFromMessages;

  function send(text) {
    text = (text || '').trim();
    if (!text || A.busy() || !state.session) return;
    if (state.view !== 'chat') A.showView('chat');
    A.userBubble(text);
    state.empty = false;
    var turn = new A.Turn(A.el('neo-agent-log'));
    var waiting = turn.append(h('div', {
      class: 'neo-agent-msg neo-agent-msg--note',
      innerHTML: '<span class="loading loading-dots loading-xs"></span>',
    }));
    var finalText = '';
    var outcome = null;
    var failure = null;
    var first = state.first;
    state.first = false;
    state.mode = 'stream';
    state.run = null;
    state.started = Date.now();
    A.setPhase('connecting', '');

    function handle(ev) {
      var d = ev.data || {};
      if (waiting && ev.event !== 'run.started' && ev.event !== 'message.started') {
        waiting.remove();
        waiting = null;
      }
      switch (ev.event) {
        case 'run.started':
          if (d.run_id) state.run = d.run_id;
          if (state.phase === 'connecting') A.setPhase('working', 'Thinking');
          else {
            A.persist();
            A.paintControls();
          }
          break;
        case 'assistant.delta':
          if (d.delta) turn.text(d.delta);
          A.setActivity('Writing the reply');
          break;
        case 'assistant.commentary':
          if (!d.already_streamed && d.text) {
            turn.text(d.text);
            turn.seg = null; // the next text starts a new paragraph
          }
          break;
        case 'tool.started':
          turn.toolStarted(d);
          A.setActivity(toolLabel(d.tool_name));
          break;
        case 'tool.completed':
        case 'tool.failed':
          turn.toolDone(d, ev.event === 'tool.failed');
          var open = turn.running();
          A.setActivity(open.length ? toolLabel(open[open.length - 1].name) : 'Thinking');
          break;
        case 'run.completed':
        case 'run.failed':
        case 'run.cancelled':
        case 'run.interrupted':
          // The turn transcript carries each tool call's output.
          if (Array.isArray(d.messages)) core.matchToolResults(turn.lines, toolCallsFromMessages(d.messages));
          outcome = ev.event.slice(4);
          if (d.error) failure = typeof d.error === 'string' ? d.error : d.error.message || null;
          break;
        case 'approval.request':
          turn.seg = null;
          d.run_id = d.run_id || state.run;
          A.approvalCard(d);
          break;
        case 'approval.settled':
          var a = A.findApproval(d.request_id || d.prompt_id);
          if (a && !a.sending) a.end('This request already ended (it timed out or was answered).', 'text-base-content/60');
          break;
        case 'assistant.completed':
          finalText = d.content || '';
          break;
        case 'error':
          A.note(d.message || 'Something went wrong.', 'neo-agent-error');
          turn.seg = null;
          break;
        default:
          break;
      }
    }

    A.post('/agent/chat', { session_id: state.session, message: text, context: state.context, first: first })
      .then(function (resp) {
        if (!resp.ok || !resp.body) throw new Error('The assistant did not answer (' + resp.status + ').');
        var reader = resp.body.getReader();
        var dec = new TextDecoder();
        var buf = '';
        function pump() {
          return reader.read().then(function (r) {
            if (r.done) return;
            buf += dec.decode(r.value, { stream: true });
            var parsed = parseSse(buf);
            buf = parsed.rest;
            parsed.events.forEach(handle);
            return pump();
          });
        }
        return pump();
      })
      .catch(function (e) {
        A.note(e.message || String(e), 'neo-agent-error');
      })
      .then(function () {
        if (waiting) waiting.remove();
        if (!outcome && state.run) {
          // The stream ended before the turn did (connection lost, neo-web
          // restarted): the turn goes on in Hermes, so follow it by polling.
          state.mode = 'poll';
          A.showLiveRow();
          A.setPhase(state.phase === 'stopping' ? 'stopping' : 'working');
          A.schedulePoll(0);
          return;
        }
        // Refused before the turn began: the chat may not exist yet in Hermes.
        if (!state.run && !outcome && first) state.first = true;
        state.run = null;
        state.mode = null;
        A.stopPoll();
        A.endApprovals('The reply ended before this was answered.');
        A.setPhase('idle');
        return turn.finish(finalText).then(function () {
          if (outcome) A.outcomeNote(outcome, failure);
          A.markUnread();
        });
      });
  }

  // ---- chats: new, reopen ------------------------------------------------------

  /** Earlier messages of a chat (from /agent/open) into the log. */
  function replay(msgs) {
    var log = A.el('neo-agent-log');
    var chain = Promise.resolve();
    msgs.forEach(function (m) {
      if (m.role === 'user') A.userBubble(m.content);
      else if (m.role === 'tools') new A.Turn(log).replayTools(m.calls || []);
      else {
        var b = A.bubble('assistant', null, m.content);
        chain = chain.then(function () {
          return A.renderInto(b, m.content);
        });
      }
    });
    return chain;
  }

  /** A new chat for `context`: only an id until the first message is sent. */
  function startNew(context, opts) {
    opts = opts || {};
    ++state.seq;
    state.context = context || 'general';
    state.starter = opts.starter || null;
    state.hint = opts.hint || null;
    state.defaultTitle = opts.title || 'Assistant';
    state.session = null;
    state.loaded = true;
    state.first = true;
    state.empty = true;
    A.setTitle(state.defaultTitle);
    A.showView('chat');
    return openSession({ context: state.context }, 'Connecting to the assistant…', function (j) {
      state.session = j.session_id;
      if (opts.starter) send(opts.starter);
      else A.note(opts.hint || 'Ask anything about your homeserver.');
      A.focusInput();
    });
  }

  /** Reopen a chat: its latest messages, plus the live turn when one runs. */
  function loadChat(id, opts) {
    opts = opts || {};
    ++state.seq;
    state.session = id;
    // Not "loaded" until the messages are in: a poll meanwhile must not put
    // approval cards above the history (they are added below once it is).
    state.loaded = false;
    if (!opts.keepView) A.showView('chat');
    if (opts.title) A.setTitle(opts.title);
    return openSession({ session_id: id }, 'Loading the chat…', function (j) {
      state.loaded = true;
      if (j.context) state.context = j.context;
      var msgs = j.messages || [];
      state.first = msgs.length === 0;
      state.empty = msgs.length === 0;
      if (j.truncated) A.note('Earlier messages are not shown.', 'neo-agent-end');
      var rendered = replay(msgs);
      if (!msgs.length && !A.busy()) A.note('This chat has no messages yet.');
      if (A.busy() && state.mode === 'poll') {
        A.showLiveRow();
        ((state.lastRun && state.lastRun.approvals) || []).forEach(function (a) {
          a.run_id = state.run;
          A.approvalCard(a);
        });
      }
      A.persist();
      if (!opts.keepView) A.focusInput();
      return rendered;
    });
  }

  /**
   * Clear the log and POST /agent/open; onOpen(reply) runs unless another
   * chat was opened meanwhile (state.seq), errors replace the loading note.
   */
  function openSession(body, waiting, onOpen) {
    var seq = state.seq;
    A.clearLog();
    var loading = A.spinnerNote(waiting);
    A.loadRefs().catch(function () {});
    return A.post('/agent/open', body)
      .then(A.jsonOrThrow)
      .then(function (j) {
        if (seq !== state.seq) return;
        loading.remove();
        return onOpen(j);
      })
      .catch(function (e) {
        if (seq === state.seq) A.failNote(loading, e);
      });
  }

  // ---- drawer --------------------------------------------------------------

  /**
   * Open the drawer. A running turn (or a reply that came in while the drawer
   * was closed) stays in front; otherwise every open starts a new chat for
   * `context` (reusing an empty one), and past chats are one click away.
   */
  function open(context, opts) {
    opts = opts || {};
    var drawer = A.el('neo-agent');
    if (!drawer) return;
    drawer.classList.remove('hidden');
    document.body.classList.add('neo-agent-open');
    state.isOpen = true;
    context = context || 'general';
    var unread = state.unread;
    state.unread = false;
    A.persist();
    A.paintHeader();
    if (A.busy() || (unread && state.session && !opts.starter)) {
      A.showView('chat');
      if (state.session && !state.loaded) loadChat(state.session, { title: state.title });
      else if (A.busy() && context !== state.context) {
        A.note('The assistant is still answering here. Stop it or wait to start another chat.');
      }
      A.focusInput();
      return;
    }
    if (state.session && state.loaded && state.empty && state.context === context && !opts.starter) {
      if (opts.title) A.setTitle(opts.title);
      A.showView('chat');
      A.focusInput();
      return;
    }
    startNew(context, opts);
  }

  function close() {
    // Only hides the drawer: a running turn keeps streaming.
    var drawer = A.el('neo-agent');
    if (drawer) drawer.classList.add('hidden');
    document.body.classList.remove('neo-agent-open');
    state.isOpen = false;
    A.paintHeader();
  }


  function stop() {
    if (!state.run || state.phase === 'stopping') return;
    var before = state.phase;
    A.setPhase('stopping');
    A.post('/agent/stop', { run_id: state.run })
      .then(function (r) {
        if (!r.ok) throw new Error('stop refused');
      })
      .catch(function () {
        if (state.phase === 'stopping') A.setPhase(before);
        A.note('Could not stop the assistant. Try again.', 'neo-agent-error');
      });
  }

  /** After a reload: follow a turn that was running, or keep the unread mark. */
  function restore() {
    var saved = parseSavedRun(A.storeGet(A.STORE_RUN));
    if (saved && saved.run_id) {
      state.session = saved.session_id;
      state.context = saved.context;
      state.run = saved.run_id;
      state.started = saved.started || Date.now();
      state.mode = 'poll';
      state.loaded = false;
      state.empty = false;
      A.setTitle(saved.title);
      A.setPhase('working');
      return;
    }
    var unread = parseSavedRun(A.storeGet(A.STORE_UNREAD));
    if (unread) {
      state.session = unread.session_id;
      state.context = unread.context;
      state.loaded = false;
      state.empty = false;
      state.unread = true;
      A.setTitle(unread.title);
    }
    A.paintHeader();
  }

  root.NeoUtil.onReady(document, function () {
    var form = A.el('neo-agent-form');
    if (!form) return;
    var input = A.el('neo-agent-input');
    var picker = root.NeoAgentRefs.picker(input, A.el('neo-agent-refs'), A.loadRefs);
    form.addEventListener('submit', function (e) {
      e.preventDefault();
      picker.close();
      if (A.busy()) return; // keep the draft until the reply is done
      var t = input.value;
      input.value = '';
      send(t);
    });
    input.addEventListener('keydown', function (e) {
      if (picker.key(e)) return;
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        form.requestSubmit();
      }
    });
    // The drawer's own buttons: data-neo-agent-action="<NeoAgent method>".
    A.el('neo-agent').addEventListener('click', function (e) {
      var b = e.target.closest && e.target.closest('[data-neo-agent-action]');
      var fn = b && DRAWER_ACTIONS[b.getAttribute('data-neo-agent-action')];
      if (fn) fn();
    });
    // Buttons anywhere (also in swapped content): data-neo-agent="<context>".
    document.body.addEventListener('click', function (e) {
      var b = e.target.closest && e.target.closest('[data-neo-agent]');
      if (!b) return;
      e.preventDefault();
      open(b.getAttribute('data-neo-agent'), {
        title: b.getAttribute('data-neo-agent-title') || undefined,
        starter: b.getAttribute('data-neo-agent-starter') || undefined,
        hint: b.getAttribute('data-neo-agent-hint') || undefined,
      });
    });
    restore();
  });

  // A saved proposal changes settings.toml under an open settings form: reload
  // that pane so a later form Save does not write the old values back.
  document.addEventListener('htmx:afterSwap', function () {
    var pane = document.getElementById('options-pane');
    if (!pane || pane.getAttribute('data-is-core') === 'true') return;
    var svc = pane.getAttribute('data-service');
    var cards = document.querySelectorAll(
      '#neo-agent [data-proposal][data-status="saved"]:not([data-reloaded]), #neo-agent [data-proposal][data-status="applied"]:not([data-reloaded])'
    );
    var hit = false;
    cards.forEach(function (c) {
      c.setAttribute('data-reloaded', '1');
      if ((c.getAttribute('data-services') || '').split(/\s+/).indexOf(svc) >= 0) hit = true;
    });
    if (hit) window.NeoUtil.reloadPane();
  });

  function newChat() {
    if (A.busy()) return;
    startNew(state.context, {
      title: state.defaultTitle || state.title,
      starter: state.starter || undefined,
      hint: state.hint || undefined,
    });
  }

  var DRAWER_ACTIONS = { history: A.toggleHistory, new: newChat, close: close, stop: stop };

  A.startNew = startNew;
  A.loadChat = loadChat;

  root.NeoAgent = {
    open: open,
    close: close,
    stop: stop,
    history: A.toggleHistory,
    newChat: newChat,
  };
})(typeof window !== 'undefined' ? window : globalThis);
