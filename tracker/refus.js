/*! Synalyse — formulaire de refus de la mesure. AGPL-3.0-or-later. https://github.com/GMS64260/synalyse */
// Une balise <script src="…/refus.js"> affiche la case à l'endroit où elle est posée. Le même script est
// servi à l'adresse du formulaire de Matomo, pour les pages de confidentialité qui l'ont déjà.
(function (w, d) {
  'use strict';
  var script = d.currentScript;
  var options = new URL(script.src).searchParams;
  var language = options.get('language');
  var english = /^en/i.test(language && language !== 'auto' ? language : d.documentElement.lang);

  // Le refus se lit et s'écrit comme dans c.js.
  function refusedByCookie() {
    try {
      return /(?:^|;\s*)(?:mtm_consent_removed|matomo_ignore)=[^;]/.test(d.cookie);
    } catch (_) {
      return false;
    }
  }
  function opposed() {
    try {
      if (w.localStorage.getItem('synalyse_optout') === '1') return true;
    } catch (_) {}
    return refusedByCookie();
  }
  function oppose(on) {
    try {
      if (on) w.localStorage.setItem('synalyse_optout', '1');
      else w.localStorage.removeItem('synalyse_optout');
    } catch (_) {}
    var end = '; Path=/; SameSite=Lax' + (w.location.protocol === 'https:' ? '; Secure' : '');
    var labels = w.location.hostname.split('.');
    var domains = labels.map(function (_, i) { return '; Domain=' + labels.slice(i).join('.'); }).reverse().concat('');
    try {
      domains.some(function (domain) {
        d.cookie = 'mtm_consent_removed=' + (on ? Date.now() + '; Max-Age=31536000' : '; Max-Age=0') + end + domain;
        if (!on) d.cookie = 'matomo_ignore=; Max-Age=0' + end + domain;
        return on && refusedByCookie();
      });
    } catch (_) {}
  }

  function mount() {
    var root = d.getElementById(options.get('divId') || 'matomo-opt-out');
    if (!root && d.body.contains(script)) {
      root = d.createElement('div');
      script.after(root);
    }
    if (!root || root.dataset.synalyseOptOut) return;
    root.dataset.synalyseOptOut = 'true';
    if (options.get('showIntro') !== '0') {
      var intro = d.createElement('p');
      intro.textContent = english ? 'You can opt out of audience measurement on this site.' :
        'Vous pouvez vous opposer à la mesure d’audience sur ce site.';
      root.appendChild(intro);
    }
    var label = d.createElement('label');
    var input = d.createElement('input');
    input.type = 'checkbox';
    input.name = 'audience-opt-out';
    input.checked = opposed();
    label.append(input, english ? ' Opt out of audience measurement' : ' M’opposer à la mesure d’audience');
    var status = d.createElement('span');
    status.setAttribute('role', 'status');
    if (navigator.globalPrivacyControl || navigator.doNotTrack === '1') {
      status.textContent = english ? ' Your browser already asks not to be tracked: your visits are not counted.' :
        ' Votre navigateur demande déjà à ne pas être suivi : vos visites ne sont pas comptées.';
    }
    input.addEventListener('change', function () {
      var requested = input.checked;
      oppose(requested);
      input.checked = opposed();
      status.textContent = input.checked === requested ? '' : (english ?
        ' Your browser could not save this choice.' : ' Votre navigateur n’a pas pu enregistrer ce choix.');
    });
    w.addEventListener('storage', function (event) {
      if (event.key === 'synalyse_optout' || event.key === null) input.checked = opposed();
    });
    root.append(label, status);
  }

  if (d.readyState === 'loading') d.addEventListener('DOMContentLoaded', mount, { once: true });
  else mount();
})(window, document);
