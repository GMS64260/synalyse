/*! Synalyse — traceur. AGPL-3.0-or-later. https://github.com/GMS64260/synalyse */
(function (w, d) {
  'use strict';
  var script = d.currentScript;
  if (!script) return;
  var key = script.getAttribute('data-key');
  if (!key) return;
  // Dossier du script : Synalyse peut être servi sous un préfixe (https://stats.exemple/mesure/c.js).
  var base = new URL('.', script.src || location.origin).href;
  var api = script.getAttribute('data-api') || base + 'i';
  var manual = script.hasAttribute('data-manual');

  function store(name, value) {
    // Lecture si value est undefined, suppression si null, écriture sinon. Jamais d'exception.
    try {
      if (value === undefined) return w.localStorage.getItem(name);
      if (value === null) w.localStorage.removeItem(name);
      else w.localStorage.setItem(name, value);
    } catch (e) {}
    return null;
  }

  // Sans consentement, rien n'est écrit dans le navigateur : ni cookie, ni stockage local.
  // L'identifiant stable n'existe qu'après synalyse('consent', true) ou synalyse('identify', id).
  var distinct = store('synalyse_id');
  var lastUrl = null;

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

  // Ce qui part à la fin du tour, en une seule requête s'il y tient : deux requêtes du même instant peuvent arriver dans le
  // désordre. Une propriété n'est donc jamais dans deux, l'ancienne valeur pourrait rester.
  var events = [];
  var weight = 0; // ce qu'elles pèsent, en octets
  var person = nobody(); // ce qui change à la fiche : posé, posé si elle ne l'a pas, retiré ; un nom n'est que dans une liste
  var before; // identifiant d'avant une connexion
  var told = false; // vrai si la personne a quelque chose à dire, même sans page ni action
  // Groupes où il est (une entreprise, un club…) : une clé par type. Comme l'identifiant, ils ne s'écrivent dans le navigateur
  // que s'il est reconnu, et valent d'ici là pour la page.
  var named = blank(); // types dits par la page elle-même : un autre onglet, ouvert sur une autre entreprise, n'y change rien
  var groups = joined(named);
  var described = blank(); // propriétés de ces groupes, qui partent avec le prochain envoi
  // Ce que retient le navigateur, avec ces types tels que la page les a dits.
  function joined(types) {
    var all = blank();
    try { Object.assign(all, JSON.parse(store('synalyse_groups'))); } catch (e) {}
    for (var type in types) if (groups[type]) all[type] = groups[type]; else delete all[type];
    return all;
  }
  function join(types) {
    var all = joined(types);
    store('synalyse_groups', distinct && some(all) ? JSON.stringify(all) : null);
  }
  function nobody() {
    return { tr: blank(), to: blank(), tu: blank() };
  }
  function blank() {
    return Object.create(null);
  }
  // Prend de la fiche ce qu'un envoi porte au plus : trente noms, huit Kio.
  function take() {
    var part = nobody();
    var count = 0;
    var size = 0;
    for (var list in person) for (var name in person[list]) {
      size += bytes([name, person[list][name]]);
      if (++count > 30 || size > 8000) return part;
      part[list][name] = person[list][name];
      delete person[list][name];
    }
    return part;
  }

  // `cut` : le tour n'est pas fini, seules ses premières actions partent, avec ce qui décrit leurs groupes. Ce qui décrit la
  // personne reste entier pour la fin.
  function flush(cut) {
    if (!events.length && !(cut ? some(described) : told)) return;
    var hits = events.length ? events : [{ t: 'person', u: location.href }];
    events = [];
    weight = 0;
    if (!cut) told = false;
    var about = described;
    described = blank();
    // Pendant un refus, rien ne part. Ce qui décrit la personne l'attend ; un groupe, le site le redira.
    if (opposed()) return;
    var part = cut ? nobody() : take();
    var body = JSON.stringify({
      k: key,
      d: distinct || undefined,
      sw: w.screen && w.screen.width,
      l: navigator.language,
      tr: some(part.tr) && part.tr,
      to: some(part.to) && part.to,
      tu: some(part.tu) && Object.keys(part.tu),
      pd: cut ? undefined : before,
      g: some(groups) && groups,
      gs: some(about) && about,
      e: hits
    });
    // Une moitié d'emoji, laissée par un texte coupé, ne se lit pas : elle perdrait l'événement qui la porte.
    body = body.replace(/\\(ud[89a-f]..|.)/g, function (all, half) { return half[1] ? '\\ufffd' : all; });
    if (!cut) before = undefined;
    post(body);
    if (cut || !(some(person.tr) || some(person.to) || some(person.tu))) return;
    told = true;
    flush();
  }
  function some(list) {
    return Object.keys(list).length > 0 || undefined;
  }
  function post(body) {
    try {
      // sendBeacon envoie en text/plain : pas de requête préalable CORS, et l'envoi survit au changement de page.
      var beacon = navigator.sendBeacon;
      if (beacon && navigator.sendBeacon(api, body)) return;
      // Refusé, c'est que trop d'envois attendent déjà : `keepalive` a la même limite.
      fetch(api, { method: 'POST', body: body, keepalive: !beacon }).catch(function () {});
    } catch (e) {}
  }
  function forget() {
    person = nobody();
    before = undefined;
  }
  function quit() {
    named = blank();
    groups = blank();
    described = blank();
    store('synalyse_groups', null);
  }
  function leave() {
    Promise.resolve().then(function () { flush(); });
  }
  function send(event) {
    // Ni le navigateur ni le serveur ne laissent passer plus de 64 Kio d'un coup : 48 000 octets d'actions, 8 000 de fiche,
    // 6 000 de groupes.
    var size = bytes(event);
    if (size > 48000) {
      event.p = undefined;
      size = bytes(event);
    }
    if (events.length === 20 || weight + size > 48000) flush(true);
    weight += size;
    events.push(event);
    leave();
  }
  function bytes(value) {
    return new Blob([JSON.stringify(value)]).size;
  }
  // Dit quelque chose de la personne, sans page vue ni événement.
  function tell() {
    told = true;
    leave();
  }
  function change(list, name, value) {
    // Une fiche ne tient que des valeurs simples, sous des noms courts.
    if (typeof value === 'object' || name.length > 200) return;
    delete person.tr[name];
    delete person.to[name];
    delete person.tu[name];
    person[list][name] = value;
  }
  function put(properties) {
    for (var name in properties) change('tr', name, properties[name]);
  }
  // Une copie : l'objet reste celui du site, qui peut le changer. Une valeur qui ne s'écrit pas en JSON est ignorée, et ne
  // casse ni la page ni les envois suivants.
  function object(value) {
    try {
      // Un objet qui dit lui-même comment s'écrire en tait peut-être une partie.
      if (value && typeof value.toJSON === 'function') value = value.toJSON('');
      if (!value || typeof value !== 'object') return;
      var copy = {};
      Object.keys(value).forEach(function (name) {
        try { copy[name] = JSON.parse(JSON.stringify(value[name], short)); } catch (e) {}
      });
      return copy;
    } catch (e) {}
  }
  // Le serveur ne garde que 1 024 caractères d'un texte ; un emoji en est un, que JavaScript compte pour deux.
  function short(name, value) {
    return typeof value === 'string' && value.length > 1024 ? Array.from(value.slice(0, 2048)).slice(0, 1024).join('') : value;
  }

  function page() {
    var url = location.href;
    // Avec data-manual, un appel du site compte toujours : le visiteur revient peut-être d'une page non comptée.
    if (!manual && url === lastUrl) return;
    var referrer = lastUrl === null ? d.referrer : lastUrl;
    lastUrl = url;
    send({ t: 'pageview', u: url, r: referrer || undefined, ti: d.title || undefined });
  }

  // Enregistrement de session : seulement pour un visiteur qui porte un identifiant stable
  // (consentement donné ou utilisateur connecté), et si le projet l'a activé. L'enregistreur
  // est un fichier à part, chargé à ce moment-là : les autres visiteurs ne le téléchargent jamais.
  var attempt = 0;
  function identity() {
    return opposed() ? null : distinct;
  }
  function record() {
    if (w.synalyse.rec || !identity() || !w.fetch) return;
    // Chaque tentative porte un numéro : une réponse arrivée après un retrait du consentement est ignorée.
    var mine = ++attempt;
    fetch(base + 'r/config?k=' + encodeURIComponent(key)).then(function (res) { return res.json(); }).then(function (cfg) {
      if (mine !== attempt || w.synalyse.rec || !cfg || !cfg.record || !identity()) return;
      w.synalyse.rec = { key: key, url: base + 'r', cfg: cfg, id: identity };
      var el = d.createElement('script');
      el.src = base + 'r.js';
      el.async = true;
      d.head.appendChild(el);
    }).catch(function () {});
  }
  function stopRecording() {
    attempt++;
    var rec = w.synalyse.rec;
    w.synalyse.rec = null;
    if (rec) {
      if (rec.stop) rec.stop();
      // Enregistreur encore en cours de chargement : il trouvera `stop` posé et ne démarrera pas.
      else rec.stop = function () {};
    }
  }
  function follow() {
    if (opposed()) stopRecording(); else record();
  }
  // Consentement retiré ou opposition exprimée dans un autre onglet, ou par la case de cette page : le traceur suit.
  w.addEventListener('storage', function (event) {
    if (event.key === 'synalyse_id') {
      // Ce qui attendait est à la personne d'avant, et ses groupes aussi si elle était connectée.
      if (event.newValue !== distinct) forget();
      if (!event.newValue || (distinct && distinct.indexOf('u:') === 0)) {
        named = blank();
        described = blank();
      }
      distinct = event.newValue;
      groups = joined(named);
      if (distinct) record(); else stopRecording();
    }
    if (event.key === 'synalyse_groups') groups = joined(named);
    if (event.key === 'synalyse_optout') follow();
  });
  w.addEventListener('synalyse_optout', follow);
  // Un cadre retiré de la page n'a pas de fin de tour.
  w.addEventListener('pagehide', function () { flush(); });

  function newId() {
    if (w.crypto && w.crypto.randomUUID) return w.crypto.randomUUID();
    return 'x' + Date.now().toString(36) + Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2);
  }

  var commands = {
    page: page,
    event: function (name, props) {
      name = String(name || '');
      // « $ » commence les noms de Synalyse, que le serveur refuse avec tout ce que porte l'envoi.
      if (!name || name[0] === '$') return;
      props = object(props);
      if (props) {
        // Ce qu'elle dit de la personne prend sa place parmi les autres changements, dans l'ordre où le site les demande.
        commands.setOnce(props.$set_once);
        commands.unset(props.$unset);
        commands.set(props.$set);
        delete props.$set_once;
        delete props.$unset;
        delete props.$set;
      }
      send({ t: 'event', n: name, u: location.href, ti: d.title || undefined, p: props });
    },
    // Consentement du visiteur aux fonctions qui le reconnaissent d'une visite à l'autre.
    consent: function (granted) {
      // Ce qui a eu lieu avant ce choix part sans lui.
      if (!granted || !distinct) flush();
      if (granted) {
        if (!distinct) distinct = newId();
        store('synalyse_id', distinct);
        join(named);
        record();
      } else {
        distinct = null;
        forget();
        quit();
        store('synalyse_id', null);
        stopRecording();
      }
    },
    // Utilisateur connecté d'une application : identifiant stable fourni par le site.
    identify: function (id, properties) {
      if (!id) return;
      var known = distinct;
      var user = 'u:' + String(id);
      if (known !== user) {
        // Ce qui a eu lieu jusqu'ici est à qui était là.
        flush();
        forget();
        // Les groupes d'un autre utilisateur ne sont pas les siens.
        if (known && known.indexOf('u:') === 0) quit();
      }
      distinct = user;
      store('synalyse_id', distinct);
      join(named);
      put(object(properties));
      // Reconnu jusqu'ici par son seul consentement : sa fiche rejoint celle de l'utilisateur. Un autre utilisateur du même
      // navigateur garde la sienne.
      if (known && known.indexOf('u:') !== 0) before = known;
      // Ses propriétés partent avec la page vue, ou seules si elle est déjà partie.
      if (before || (some(person.tr) && (manual || lastUrl !== null))) tell();
      record();
    },
    // Propriétés de la personne : posées, posées si elle n'en a pas, retirées.
    set: function (properties) {
      properties = object(properties);
      if (!distinct || !properties) return;
      put(properties);
      tell();
    },
    setOnce: function (properties) {
      properties = object(properties);
      if (!distinct || !properties) return;
      for (var name in properties) {
        // Retirée dans le même envoi : il n'y a plus rien, la valeur est posée.
        if (name in person.tu) change('tr', name, properties[name]);
        else if (!(name in person.tr) && !(name in person.to)) change('to', name, properties[name]);
      }
      tell();
    },
    unset: function (gone) {
      // Une liste, un seul nom, ou un objet dont ce sont les clés.
      gone = Array.isArray(gone) || typeof gone !== 'object' ? [].concat(gone || []) : Object.keys(gone || {});
      if (!distinct || !gone.length) return;
      gone.forEach(function (name) { change('tu', String(name), 1); });
      tell();
    },
    // Groupe où il est, d'un type donné, et ce qu'on sait de ce groupe. Une clé vide l'en fait sortir.
    group: function (type, id, properties) {
      type = String(type || '');
      id = id === undefined || id === null ? '' : String(id);
      if (!type || type[0] === '$') return;
      if ((groups[type] || '') !== id) {
        // Ce qui a eu lieu jusqu'ici s'est fait dans le groupe d'avant.
        flush(true);
        if (id) groups[type] = id; else delete groups[type];
        delete described[type];
      }
      var said = blank();
      named[type] = said[type] = 1;
      join(said);
      properties = object(properties);
      if (!id || !some(properties || {})) return;
      for (var name in properties) {
        if (typeof properties[name] === 'object' || name.length > 200) continue;
        // Un envoi porte trente noms par groupe.
        if (Object.keys(described[type] || {}).length > 29 || bytes([described, name, properties[name]]) > 6000) flush(true);
        (described[type] = described[type] || blank())[name] = properties[name];
      }
      // Elles partent avec la page vue, ou seules si elle est déjà partie.
      if (manual || lastUrl !== null) tell();
    },
    // Opposition du visiteur à toute mesure.
    optout: function (on) {
      oppose(on !== false);
    }
  };

  var queued = (w.synalyse && w.synalyse.q) || [];
  w.synalyse = function (name) {
    var fn = commands[name];
    if (fn) return fn.apply(null, Array.prototype.slice.call(arguments, 1));
  };
  for (var i = 0; i < queued.length; i++) w.synalyse.apply(null, queued[i]);
  record();

  if (!manual) {
    // Applications à page unique : chaque changement d'URL compte comme une page vue.
    ['pushState', 'replaceState'].forEach(function (method) {
      var original = history[method];
      if (!original) return;
      history[method] = function () {
        var result = original.apply(this, arguments);
        page();
        return result;
      };
    });
    w.addEventListener('popstate', page);
    if (d.visibilityState === 'prerender') {
      d.addEventListener('visibilitychange', function once() {
        if (d.visibilityState !== 'prerender') { d.removeEventListener('visibilitychange', once); page(); }
      });
    } else {
      page();
    }
  }
})(window, document);
