// Formulaire d’opposition servi à l’URL déjà intégrée dans les pages de confidentialité.
(function (w, d) {
  'use strict';
  var options = new URL(d.currentScript.src).searchParams;

  function read() {
    try {
      if (w.localStorage.getItem('synalyse_optout') === '1') return true;
    } catch (_) {}
    try {
      return /(?:^|;\s*)(?:mtm_consent_removed|matomo_ignore)=[^;]+/.test(d.cookie);
    } catch (_) {
      return false;
    }
  }

  function write(opposed) {
    try {
      if (opposed) w.localStorage.setItem('synalyse_optout', '1');
      else w.localStorage.removeItem('synalyse_optout');
    } catch (_) {}
    // Le cookie d’opposition est lu par Matomo et reste valable pendant la période de comparaison.
    var attributes = '; Path=/; SameSite=Lax' + (w.location.protocol === 'https:' ? '; Secure' : '');
    try {
      d.cookie = 'mtm_consent_removed=' + (opposed ? Date.now() + '; Max-Age=31536000' : '; Max-Age=0') + attributes;
      if (opposed) d.cookie = 'mtm_consent=; Max-Age=0' + attributes;
      if (!opposed) d.cookie = 'matomo_ignore=; Max-Age=0' + attributes;
    } catch (_) {}
  }

  function mount() {
    var root = d.getElementById(options.get('divId') || 'matomo-opt-out');
    if (!root || root.dataset.synalyseOptOut) return;
    root.dataset.synalyseOptOut = 'true';
    var english = options.get('language') === 'en';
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
    input.checked = read();
    label.append(input, english ? ' Opt out of audience measurement' : ' M’opposer à la mesure d’audience');
    var status = d.createElement('span');
    status.setAttribute('role', 'status');
    input.addEventListener('change', function () {
      var requested = input.checked;
      write(requested);
      input.checked = read();
      status.textContent = input.checked === requested ? '' : (english ?
        ' Your browser could not save this choice.' : ' Votre navigateur n’a pas pu enregistrer ce choix.');
    });
    w.addEventListener('storage', function (event) {
      if (event.key === 'synalyse_optout' || event.key === null) input.checked = read();
    });
    root.append(label, status);
  }

  if (d.readyState === 'loading') d.addEventListener('DOMContentLoaded', mount, { once: true });
  else mount();
})(window, document);
