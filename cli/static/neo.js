(function (root, factory) {
  var api = factory((root && root.NeoUtil) || require('./neo_util.js'));
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root && root.document) {
    root.NeoNav = api;
    api.autostart(root);
  }
})(typeof window !== 'undefined' ? window : null, function (NeoUtil) {
  'use strict';

  const MOBILE_NAV_MQ = '(max-width: 767px)';
  const CONFIG_KEY = '__config';

  function keyFor(sub) {
    return sub === 'neo' ? CONFIG_KEY : sub;
  }

  function configTargetUrl(subdomain, domain) {
    const sub = subdomain || 'neo';
    if (domain) {
      return `https://${sub}.${domain}/configuration`;
    }
    return '/configuration';
  }

  function serviceRootUrl(subdomain, domain) {
    if (!subdomain || !domain) return null;
    return `https://${subdomain}.${domain}/`;
  }

  /** A click the browser should handle itself (new tab / window / download). */
  function isModifiedClick(e) {
    return !!(e.shiftKey || e.ctrlKey || e.metaKey || e.altKey || e.button > 0);
  }

  /** Same-origin location (rarely readable), then the URL the iframe reported, then its src. */
  function iframeDisplayUrl(iframe, known) {
    if (!iframe) return '';
    try {
      const loc = iframe.contentWindow?.location?.href;
      if (loc && !loc.startsWith('about:')) return loc;
    } catch (_) { }
    if (known) return known;
    const src = iframe.src || '';
    return src.startsWith('about:') ? '' : src;
  }

  /**
   * The href a `neo-iframe-location` message reports, or null when the message
   * is not one or its origin is not the one we navigated the iframe to (`src`,
   * resolved against `base`).
   */
  function reportedLocation(data, origin, src, base) {
    if (!data || data.source !== 'neo-iframe-location' || typeof data.href !== 'string') return null;
    let expectedOrigin = '';
    try { expectedOrigin = new URL(src, base).origin; } catch (_) { /* ignore */ }
    if (!expectedOrigin || origin !== expectedOrigin) return null;
    return data.href;
  }

  function autostart(win) {
    const document = win.document;
    let currentBlockedUrl = '';
    let currentKey = null;
    const serviceIframes = {};
    const iframeKnownUrl = {};

    NeoUtil.markStandalone();

    function isMobileNav() {
      return win.matchMedia(MOBILE_NAV_MQ).matches;
    }

    function openSidebar() {
      const sidebar = document.getElementById('sidebar');
      const backdrop = document.getElementById('sidebar-backdrop');
      const toggle = document.getElementById('sidebar-toggle');
      if (!sidebar) return;
      sidebar.dataset.open = 'true';
      sidebar.classList.remove('-translate-x-full');
      sidebar.classList.add('translate-x-0');
      if (backdrop) backdrop.classList.remove('hidden');
      if (toggle) toggle.setAttribute('aria-expanded', 'true');
    }

    function closeSidebar() {
      const sidebar = document.getElementById('sidebar');
      const backdrop = document.getElementById('sidebar-backdrop');
      const toggle = document.getElementById('sidebar-toggle');
      if (!sidebar) return;
      sidebar.dataset.open = 'false';
      sidebar.classList.add('-translate-x-full');
      sidebar.classList.remove('translate-x-0');
      if (backdrop) backdrop.classList.add('hidden');
      if (toggle) toggle.setAttribute('aria-expanded', 'false');
    }

    function toggleSidebar() {
      const sidebar = document.getElementById('sidebar');
      if (sidebar && sidebar.dataset.open === 'true') closeSidebar();
      else openSidebar();
    }

    win.matchMedia(MOBILE_NAV_MQ).addEventListener('change', (e) => {
      if (!e.matches) closeSidebar();
    });

    function getViewerHost() {
      return document.getElementById('viewer-host');
    }

    function displayUrl(key) {
      return iframeDisplayUrl(serviceIframes[key], key && iframeKnownUrl[key]);
    }

    function setTopBarUrl(url) {
      const urlEl = document.getElementById('current-url');
      if (!urlEl) return;
      urlEl.value = url || '';
      const pill = urlEl.closest('.neo-url-pill');
      if (pill) pill.classList.toggle('is-empty', !url);
    }

    // Opt-in contract: an embedded page may postMessage({ source: 'neo-iframe-location', href }).
    // Trusted only from one of our iframes (e.source) and the origin we navigated it to.
    win.addEventListener('message', (e) => {
      const data = e && e.data;
      if (!data || data.source !== 'neo-iframe-location') return;
      for (const key in serviceIframes) {
        const iframe = serviceIframes[key];
        if (!iframe || iframe.contentWindow !== e.source) continue;
        const href = reportedLocation(data, e.origin, iframe.src, win.location.href);
        if (href == null) return;
        iframeKnownUrl[key] = href;
        if (currentKey === key) setTopBarUrl(href);
        return;
      }
    });

    function updateWarmIndicators() {
      document.querySelectorAll('.svc-btn').forEach(btn => {
        const sub = btn.dataset.sub;
        if (!sub) return;
        btn.classList.toggle('warm', !!serviceIframes[keyFor(sub)]);
        refreshSidebarHref(btn);
      });
    }

    function setActive(btn) {
      const sub = btn?.dataset.sub;
      document.querySelectorAll('.svc-btn').forEach(b => {
        const on = !!sub && b.dataset.sub === sub;
        b.classList.toggle('active', on);
        b.classList.toggle('text-primary-content', on);
      });
      if (btn?.dataset.name) {
        document.dispatchEvent(new CustomEvent('neo:service-opened', { detail: { name: btn.dataset.name } }));
      }
    }

    /** view: 'welcome', 'blocked' (the embedding-blocked notice) or 'viewer' (the iframes). */
    function setView(view) {
      const welcome = document.getElementById('welcome');
      const blocked = document.getElementById('embedding-blocked');
      const host = getViewerHost();
      if (welcome) welcome.style.display = view === 'welcome' ? '' : 'none';
      if (blocked) blocked.style.display = view === 'blocked' ? 'flex' : 'none';
      if (host) host.style.visibility = view === 'viewer' ? 'visible' : 'hidden';
    }

    function hardEvictService(key) {
      key = keyFor(key);
      const iframe = serviceIframes[key];
      if (iframe && iframe.parentNode) {
        iframe.parentNode.removeChild(iframe);
      }
      delete serviceIframes[key];
      delete iframeKnownUrl[key];
      updateWarmIndicators();

      if (currentKey === key) {
        currentKey = null;
        setView('welcome');
        setTopBarUrl('');
      }
    }

    function hardResetCurrent() {
      if (!currentKey) return;
      const key = currentKey;

      hardEvictService(key);
      setTimeout(() => {
        const sub = key === CONFIG_KEY ? 'neo' : key;
        const btn = document.querySelector(`.svc-btn[data-sub="${sub}"]`);
        loadService(sub, btn?.dataset.domain || '', btn);
      }, 10);
    }

    function getOrCreateIframe(key, targetUrl) {
      if (serviceIframes[key]) {
        return serviceIframes[key];
      }

      const host = getViewerHost();
      if (!host) return null;

      const iframe = document.createElement('iframe');
      iframe.id = `iframe-${key.replace(/[^a-z0-9_-]/gi, '')}`;
      iframe.className = 'absolute inset-0 w-full h-full border-0 bg-white';
      // allow-downloads: settings.toml (and other in-app downloads) are blocked in
      // sandboxed iframes otherwise — the click either no-ops or navigates the frame.
      iframe.sandbox =
        'allow-same-origin allow-scripts allow-forms allow-popups allow-modals allow-downloads';
      iframe.style.display = 'none';

      iframe.src = targetUrl;
      iframeKnownUrl[key] = targetUrl;

      host.appendChild(iframe);
      serviceIframes[key] = iframe;
      updateWarmIndicators();

      iframe.onload = () => {
        if (currentKey === key) {
          const loc = displayUrl(key);
          if (loc) setTopBarUrl(loc);
        }
      };

      return iframe;
    }

    function showOnly(key) {
      Object.values(serviceIframes).forEach(f => {
        if (f) f.style.display = 'none';
      });
      setView('viewer');

      if (key && serviceIframes[key]) {
        serviceIframes[key].style.display = '';
        currentKey = key;

        const loc = displayUrl(key);
        if (loc) setTopBarUrl(loc);
      } else {
        currentKey = null;
      }

      updateWarmIndicators();
    }

    function openTabUrlFor(subOrKey, domain) {
      const key = keyFor(subOrKey);
      if (serviceIframes[key]) {
        const loc = displayUrl(key);
        if (loc) return loc;
      }
      if (subOrKey === 'neo') return configTargetUrl(subOrKey, domain);
      return serviceRootUrl(subOrKey, domain);
    }

    // Sidebar items are real links so modified clicks stay with the browser (Safari
    // ignores window.open() from them); keep the href on the warm iframe's URL.
    function refreshSidebarHref(btn) {
      if (!btn) return;
      const url = openTabUrlFor(btn.dataset.sub, btn.dataset.domain);
      if (url) btn.setAttribute('href', url);
      else btn.removeAttribute('href');
    }

    function handleSidebarClick(e, btn) {
      if (isModifiedClick(e)) {
        refreshSidebarHref(btn);
        return;
      }
      e.preventDefault();

      loadService(btn.dataset.sub, btn.dataset.domain, btn);
      if (isMobileNav()) closeSidebar();
    }

    function loadService(subdomain, domain, btn) {
      const key = subdomain;
      const isNeo = subdomain === 'neo' || (btn?.dataset.name || '').toLowerCase() === 'neo';
      domain = domain || btn?.dataset.domain || '';

      if (!subdomain || (!isNeo && !domain)) {
        NeoUtil.alert('Missing domain or subdomain configuration');
        return;
      }

      currentBlockedUrl = '';

      if (isNeo) {
        loadConfig(btn, subdomain, domain);
        return;
      }

      const targetUrl = serviceRootUrl(subdomain, domain);

      if (btn?.dataset.iframeCompatible === 'false') {
        showEmbeddingBlocked(targetUrl, btn, key);
        return;
      }

      const iframe = getOrCreateIframe(key, targetUrl);
      if (!iframe) return;

      showOnly(key);

      setTopBarUrl(displayUrl(key) || targetUrl);

      setActive(btn);
    }

    function loadConfig(btn, subdomain, domain) {
      currentBlockedUrl = '';
      subdomain = subdomain || btn?.dataset.sub || 'neo';
      domain = domain || btn?.dataset.domain || '';

      const key = CONFIG_KEY;
      const targetUrl = configTargetUrl(subdomain, domain);

      const existing = serviceIframes[key];
      if (existing && subdomain && domain) {
        const expected = `https://${subdomain}.${domain}`;
        const src = existing.src || '';
        if (src && !src.startsWith(expected)) {
          hardEvictService(key);
        }
      }

      const iframe = getOrCreateIframe(key, targetUrl);
      if (!iframe) return;

      showOnly(key);

      setTopBarUrl(displayUrl(key) || targetUrl);

      setActive(btn);
    }

    function showEmbeddingBlocked(url, btn, key) {
      setView('blocked');
      document.getElementById('blocked-url').textContent = url;
      currentBlockedUrl = url;

      if (key) {
        currentKey = key;
      }

      setTopBarUrl(url);

      setActive(btn);
      updateWarmIndicators();
    }

    function reloadFrame() {
      if (!currentKey) return;

      const iframe = serviceIframes[currentKey];
      if (iframe && iframe.src && !iframe.src.startsWith('about:')) {
        const currentSrc = iframe.src;
        iframe.src = currentSrc;
        iframeKnownUrl[currentKey] = currentSrc;
        setTopBarUrl(currentSrc);
      }
    }

    function openInNewTab() {
      if (currentKey && serviceIframes[currentKey]) {
        const url = displayUrl(currentKey);
        if (url) {
          win.open(url, '_blank');
          return;
        }
      }
      if (currentBlockedUrl) {
        win.open(currentBlockedUrl, '_blank');
      }
    }

    const ACTIONS = {
      'close-sidebar': closeSidebar,
      'toggle-sidebar': toggleSidebar,
      'reload': reloadFrame,
      'hard-reset': hardResetCurrent,
      'open-tab': openInNewTab,
      'open-blocked': openInNewTab,
    };

    document.addEventListener('click', (e) => {
      const target = e.target;
      if (!target || !target.closest) return;
      const action = target.closest('[data-neo-nav]');
      if (action && ACTIONS[action.dataset.neoNav]) {
        ACTIONS[action.dataset.neoNav]();
        return;
      }
      const btn = target.closest('.svc-btn');
      if (btn && btn.dataset.sub) handleSidebarClick(e, btn);
    });

    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && isMobileNav()) {
        closeSidebar();
        return;
      }
      if (e.key === '/' && document.activeElement.tagName === 'BODY') {
        e.preventDefault();
        if (isMobileNav()) openSidebar();
        const search = document.getElementById('sidebar-search');
        if (search && search.offsetParent !== null) {
          search.focus();
          return;
        }
        const first = document.querySelector('.svc-btn');
        if (first) first.click();
      }
    });

    const sidebar = document.getElementById('sidebar');
    if (sidebar) {
      sidebar.addEventListener('contextmenu', (e) => {
        const btn = e.target.closest('.svc-btn');
        if (!btn) return;
        // macOS ctrl+click is a right click: show the link menu (Open in New Tab).
        if (e.ctrlKey) return;

        const key = btn.dataset.sub && keyFor(btn.dataset.sub);
        if (key && serviceIframes[key]) {
          e.preventDefault();
          hardEvictService(key);
        }
      });
      sidebar.addEventListener('pointerdown', (e) => {
        refreshSidebarHref(e.target.closest('.svc-btn'));
      });
    }

    updateWarmIndicators();

    document.body.addEventListener('htmx:afterSwap', function (evt) {
      if (evt.detail && evt.detail.target && evt.detail.target.id === 'nav-services') {
        updateWarmIndicators();
      }
    });

    const urlEl = document.getElementById('current-url');
    if (urlEl) {
      const selectAll = () => {
        try { urlEl.select(); } catch (_) {}
      };
      urlEl.addEventListener('focus', selectAll);
      urlEl.addEventListener('click', selectAll);
    }
  }

  return {
    keyFor: keyFor,
    configTargetUrl: configTargetUrl,
    serviceRootUrl: serviceRootUrl,
    isModifiedClick: isModifiedClick,
    iframeDisplayUrl: iframeDisplayUrl,
    reportedLocation: reportedLocation,
    autostart: autostart,
  };
});
