// Compatibilité des sites qui chargent matomo.js. Mesure anonyme, sans cookie de suivi.
(function (w, d) {
  'use strict';
  var queue = w._paq = w._paq || [];
  if (queue.synalyseReady) return;
  queue.synalyseReady = true;

  var collector = new URL('matomo.php', d.currentScript.src);
  var enabled = true;
  var siteId, customUrl, referrer, title, linkTracking;
  // Accord attendu (`requireConsent`) : les mesures de la page patientent ici et ne partent qu'une fois donné.
  var waiting = false;
  var held = [];

  // ——— Refus du visiteur : le même bloc dans c.js, refus.js et matomo.js ———
  // Un cookie le porte à tout le domaine, sous-domaines compris. Il a le nom de celui de Matomo, dont les refus
  // restent valables. Le stockage local, propre à une adresse exacte, ne sert que si le cookie ne s'écrit pas ;
  // il passe aussi la nouvelle aux autres onglets.
  function cookies() {
    try { return d.cookie; } catch (e) { return ''; }
  }
  function opposed() {
    try { if (w.localStorage.getItem('synalyse_optout') === '1') return true; } catch (e) {}
    return /(?:^|;\s*)(?:mtm_consent_removed|matomo_ignore)=[^;]/.test(cookies());
  }
  function oppose(on, mark) {
    var refusal = 'mtm_consent_removed=' + Date.now() + (mark || '');
    var written = on ? [refusal + '; Max-Age=31536000'] : ['mtm_consent_removed=; Max-Age=0', 'matomo_ignore=; Max-Age=0'];
    // Du domaine le plus large au plus précis. Le navigateur écarte de lui-même un domaine trop large (« fr »).
    var labels = w.location.hostname.split('.');
    var domains = labels.map(function (_, i) { return '; Domain=' + labels.slice(i).join('.'); }).reverse().concat('');
    var kept = domains.some(function (domain) {
      try {
        written.forEach(function (cookie) { d.cookie = cookie + '; Path=/; SameSite=Lax' + domain; });
      } catch (e) {}
      return on && cookies().indexOf(refusal) >= 0;
    });
    try {
      w.localStorage.setItem('synalyse_optout', on ? '1' : '0');
      if (kept || !on) w.localStorage.removeItem('synalyse_optout');
    } catch (e) {}
    w.dispatchEvent(new Event('synalyse_optout'));
  }
  // ——— Fin du refus ———

  function send(action) {
    if (!enabled || !siteId) return;
    var hit = new URLSearchParams({ idsite: siteId, rec: '1', url: customUrl || w.location.href,
      urlref: referrer === undefined ? d.referrer : referrer, action_name: title || d.title,
      res: w.screen.width + 'x' + w.screen.height, lang: navigator.language || '' });
    Object.keys(action).forEach(function (key) { hit.set(key, action[key]); });
    if (waiting) held.push(hit); else post(hit);
  }

  function post(hit) {
    if (opposed() || navigator.globalPrivacyControl || navigator.doNotTrack === '1') return;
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

  // Des bandeaux redisent à chaque page l'accord du visiteur, ou qu'il manque. Le refus écrit faute d'accord porte
  // donc une marque, et l'accord ne lève que celui-là. Un refus donné par le visiteur, par la case ou optUserOut,
  // ne se retire que de même.
  function agree() {
    var refusals = cookies().match(/(?:mtm_consent_removed|matomo_ignore)=[^;]+/g) || [];
    if (refusals.length && refusals.every(function (refusal) { return /\.site$/.test(refusal); })) oppose(false);
    waiting = false;
    held.splice(0).forEach(post);
  }
  function remember(seconds) {
    try { d.cookie = 'mtm_consent=' + (seconds ? Date.now() : '') + '; Max-Age=' + seconds + '; Path=/; SameSite=Lax'; } catch (_) {}
  }
  function remembered() { return /(?:^|;\s*)mtm_consent=[^;]/.test(cookies()); }

  var commands = {
    setSiteId: function (id) { siteId = /^[1-9]\d*$/.test(String(id)) ? String(id) : null; },
    setTrackerUrl: function (address) {
      try { enabled = new URL(address, w.location.href).href === collector.href; }
      catch (_) { enabled = false; }
    },
    setCustomUrl: function (address) { customUrl = new URL(address, w.location.href).href; },
    setReferrerUrl: function (address) { referrer = String(address); },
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
    enableLinkTracking: enableLinkTracking,
    // Refus et accord, pour un bouton ou un bandeau fait avec les commandes de Matomo.
    optUserOut: function () { oppose(true); },
    forgetUserOptOut: function () { oppose(false); agree(); },
    isUserOptedOut: function () { return waiting || opposed(); },
    requireConsent: function () { waiting = !remembered(); },
    hasRememberedConsent: remembered,
    setConsentGiven: agree,
    rememberConsentGiven: function (hours) { remember(hours > 0 ? hours * 3600 : 31536000); agree(); },
    forgetConsentGiven: function () { remember(0); waiting = true; if (!opposed()) oppose(true, '.site'); }
  };

  function run(command) {
    if (!Array.isArray(command)) return;
    var name = command[0];
    // Une fonction confiée au traceur s'exécute avec lui : une case faite sur mesure y lit isUserOptedOut().
    var action = typeof name === 'function' ? name : Object.hasOwn(commands, name) && commands[name];
    try {
      if (action) action.apply(commands, command.slice(1));
    } catch (_) {} // Une commande fautive ne casse pas la page.
  }

  // Le snippet historique appelle parfois trackPageView avant setSiteId.
  // Seules la configuration du collecteur et l’attente d’un accord précèdent la file. Les pages et leurs titres
  // restent dans l’ordre.
  var initial = queue.splice(0);
  function config(command) { return Array.isArray(command) && ['setTrackerUrl', 'setSiteId', 'requireConsent'].includes(command[0]); }
  initial.filter(config).forEach(run);
  queue.push = function () { Array.prototype.forEach.call(arguments, run); };
  initial.filter(function (command) { return !config(command); }).forEach(run);
})(window, document);
