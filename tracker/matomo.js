// Compatibilité des sites qui chargent matomo.js. Mesure anonyme, sans cookie de suivi.
(function (w, d) {
  'use strict';
  var queue = w._paq = w._paq || [];
  if (queue.synalyseReady) return;
  queue.synalyseReady = true;

  var collector = new URL('matomo.php', d.currentScript.src);
  var enabled = true;
  var siteId, customUrl, title, linkTracking;

  function optedOut() {
    try {
      if (w.localStorage.getItem('synalyse_optout') === '1') return true;
    } catch (_) {}
    try {
      return /(?:^|;\s*)(?:mtm_consent_removed|matomo_ignore)=[^;]+/.test(d.cookie);
    } catch (_) {
      return false;
    }
  }

  function send(action) {
    if (!enabled || !siteId || optedOut() || navigator.globalPrivacyControl || navigator.doNotTrack === '1') return;
    var hit = new URLSearchParams({ idsite: siteId, rec: '1', url: customUrl || w.location.href,
      urlref: d.referrer, action_name: title || d.title, res: w.screen.width + 'x' + w.screen.height,
      lang: navigator.language || '' });
    Object.keys(action).forEach(function (key) { hit.set(key, action[key]); });
    if (navigator.sendBeacon && navigator.sendBeacon(collector.href, hit.toString() + '&send_image=0')) return;
    hit.set('rand', String(Math.random()));
    var pixel = new Image(1, 1);
    pixel.referrerPolicy = 'no-referrer';
    pixel.src = collector.href + '?' + hit.toString();
  }

  function trackLink(target, type) {
    try {
      var url = new URL(target, w.location.href);
      if (url.protocol !== 'https:' && url.protocol !== 'http:') return;
      // Le pont ne conserve que l’hôte pour les liens et téléchargements.
      var action = {};
      action[type === 'download' ? 'download' : 'link'] = url.origin;
      send(action);
    } catch (_) {}
  }

  function enableLinkTracking() {
    if (linkTracking) return;
    linkTracking = true;
    function onLink(event) {
      if (event.type === 'auxclick' && event.button !== 1) return;
      var target = event.target instanceof Element && event.target.closest('a[href]');
      if (!target || target.closest('.matomo_ignore, .piwik_ignore')) return;
      if (target.hasAttribute('download') || /\.(?:pdf|zip|csv|docx?|xlsx?|pptx?|od[ts]|epub)$/i.test(target.pathname)) {
        trackLink(target.href, 'download');
      } else if (target.hostname && target.hostname !== w.location.hostname) {
        trackLink(target.href, 'link');
      }
    }
    d.addEventListener('click', onLink, true);
    d.addEventListener('auxclick', onLink, true);
  }

  var commands = {
    setSiteId: function (id) { siteId = /^[1-9]\d*$/.test(String(id)) ? String(id) : null; },
    setTrackerUrl: function (address) {
      try { enabled = new URL(address, w.location.href).href === collector.href; }
      catch (_) { enabled = false; }
    },
    setCustomUrl: function (address) { customUrl = new URL(address, w.location.href).href; },
    setDocumentTitle: function (value) { title = value; },
    trackPageView: function (value) { send(value ? { action_name: value } : {}); },
    trackEvent: function (category, action, name, value) {
      if (!category || !action) return;
      var hit = { e_c: category, e_a: action };
      if (name !== undefined && name !== null) hit.e_n = name;
      if (value !== undefined && value !== null) hit.e_v = value;
      send(hit);
    },
    trackGoal: function (id, revenue) {
      var hit = { idgoal: id };
      if (revenue !== undefined && revenue !== null) hit.revenue = revenue;
      send(hit);
    },
    trackLink: trackLink,
    enableLinkTracking: enableLinkTracking
  };

  function run(command) {
    if (!Array.isArray(command) || !Object.hasOwn(commands, command[0])) return;
    commands[command[0]].apply(null, command.slice(1));
  }

  // Le snippet historique appelle parfois trackPageView avant setSiteId.
  // Seule la configuration du collecteur précède la file. Les pages et leurs titres restent dans l’ordre.
  var initial = queue.splice(0);
  function config(command) { return Array.isArray(command) && ['setTrackerUrl', 'setSiteId'].includes(command[0]); }
  initial.filter(config).forEach(run);
  queue.push = function () { Array.prototype.forEach.call(arguments, run); };
  initial.filter(function (command) { return !config(command); }).forEach(run);
})(window, document);
