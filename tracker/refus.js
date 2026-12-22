/*! Synalyse — formulaire de refus de la mesure. AGPL-3.0-or-later. https://github.com/GMS64260/synalyse */
// Une balise <script src="…/refus.js"> affiche la case à l'endroit où elle est posée. Le même script est
// servi à l'adresse du formulaire de Matomo, pour les pages de confidentialité qui l'ont déjà.
(function (w, d) {
  'use strict';
  var script = d.currentScript;
  var options = new URL(script.src).searchParams;
  var language = options.get('language');
  var english = /^en/i.test(language && language !== 'auto' ? language : d.documentElement.lang);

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
    function sync() {
      input.checked = opposed();
    }
    input.addEventListener('change', function () {
      var requested = input.checked;
      oppose(requested);
      sync();
      // Sans le cookie, le refus ne vaut au mieux qu'à cette adresse, ou dans ce cadre : il n'est pas acquis.
      var saved = input.checked === requested && (!requested || /mtm_consent_removed=[^;]/.test(cookies()));
      status.textContent = saved ? '' : english ? ' Your browser could not save this choice.' :
        ' Votre navigateur n’a pas pu enregistrer ce choix.';
    });
    // Refus donné ou retiré ailleurs : une autre case, un bouton du site, un autre onglet, y compris d'un autre
    // sous-domaine. Au retour sur une page, le navigateur remet aussi la case comme il l'avait laissée.
    ['storage', 'synalyse_optout', 'pageshow', 'visibilitychange'].forEach(function (name) { w.addEventListener(name, sync); });
    root.append(label, status);
  }

  if (d.readyState === 'loading') d.addEventListener('DOMContentLoaded', mount, { once: true });
  else mount();
})(window, document);
