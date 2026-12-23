/*! Synalyse — enregistreur de session. AGPL-3.0-or-later. https://github.com/GMS64260/synalyse */
(function (w, d) {
  'use strict';
  var ctx = w.synalyse && w.synalyse.rec;
  var lib = w.rrwebRecord;
  var record = lib && (lib.record || lib);
  if (!ctx || ctx.stop || typeof record !== 'function') return;

  var STATE = 'synalyse_rec';
  var GAP = 30 * 60 * 1000; // au-delà de 30 minutes sans activité, un nouvel enregistrement commence
  var now = Date.now();

  function session(value) {
    try {
      if (value === undefined) return JSON.parse(w.sessionStorage.getItem(STATE) || 'null');
      if (value === null) w.sessionStorage.removeItem(STATE);
      else w.sessionStorage.setItem(STATE, JSON.stringify(value));
    } catch (e) {}
    return null;
  }

  function newId() {
    var bytes = new Uint8Array(16);
    w.crypto.getRandomValues(bytes);
    var hex = '';
    for (var i = 0; i < bytes.length; i++) hex += (bytes[i] + 256).toString(16).slice(1);
    return hex;
  }

  // Le tirage au sort vaut pour toute la visite : on ne rejoue pas les dés à chaque page.
  var state = session();
  if (!state || !state.id || now - state.t > GAP) {
    state = { id: newId(), t: now, on: Math.random() * 100 < ctx.cfg.sample };
  }
  state.t = now;
  session(state);
  if (!state.on) { ctx.stop = function () { session(null); }; return; }

  var buffer = [];
  var owner = ctx.id(); // le visiteur à qui appartient l'enregistrement en cours
  var stopRrweb = null;
  var timer = null;

  function halt(forget) {
    if (timer) clearInterval(timer);
    timer = null;
    if (stopRrweb) stopRrweb();
    stopRrweb = null;
    buffer = [];
    if (forget) session(null);
    else { state.on = false; session(state); }
  }

  // `born` : l'instant du premier événement. Le serveur, qui a sa propre horloge, n'en reçoit que l'âge au moment de l'envoi.
  function post(body, born, compressed, leaving, tries) {
    var url = ctx.url + '?k=' + encodeURIComponent(ctx.key) + '&rid=' + state.id + '&a=' + Math.max(0, Date.now() - born) + (compressed ? '&z=1' : '');
    // text/plain : requête simple, sans vérification CORS préalable.
    var blob = new Blob([body], { type: 'text/plain' });
    if (leaving && navigator.sendBeacon && blob.size < 60000 && navigator.sendBeacon(url, blob)) return;
    try {
      fetch(url, { method: 'POST', body: blob, keepalive: blob.size < 60000 }).then(function (res) {
        // 410 : le serveur n'en veut plus (enregistrements coupés, plafond atteint).
        if (res.status === 410) return halt(false);
        // 503, 429 : serveur momentanément plein. Le morceau repart après le délai qu'il donne,
        // deux fois au plus, tant que l'enregistrement continue (le lecteur range par instant).
        tries = tries || 0;
        if ((res.status === 503 || res.status === 429) && tries < 2 && stopRrweb) {
          var wait = parseInt(res.headers.get('retry-after'), 10);
          setTimeout(function () {
            if (stopRrweb) post(body, born, compressed, false, tries + 1);
          }, Math.min(wait > 0 ? wait : 5, 60) * 1000);
        }
      }).catch(function () {});
    } catch (e) {}
  }

  function flush(leaving) {
    var id = ctx.id();
    // Consentement retiré ou opposition, y compris depuis un autre onglet : tout s'arrête et rien ne part.
    if (!id) return halt(true);
    if (id !== owner) {
      // Le visiteur vient d'être identifié (connexion) : la suite forme un nouvel enregistrement,
      // qui repart d'un état complet de la page.
      owner = id;
      buffer = [];
      state.id = newId();
      session(state);
      if (record.takeFullSnapshot) record.takeFullSnapshot(true);
    }
    if (!buffer.length) return;
    var body = JSON.stringify({ d: id, e: buffer });
    var born = buffer[0].timestamp;
    buffer = [];
    state.t = Date.now();
    session(state);
    // Un petit envoi part tel quel, et survit ainsi au changement de page. Un gros est compressé.
    if (body.length < 60000 || !w.CompressionStream) return post(body, born, false, leaving);
    try {
      var stream = new Blob([body]).stream().pipeThrough(new w.CompressionStream('gzip'));
      new Response(stream).blob().then(function (zipped) { post(zipped, born, true, false); }, function () { post(body, born, false, false); });
    } catch (e) { post(body, born, false, false); }
  }

  stopRrweb = record({
    emit: function (event) {
      buffer.push(event);
      if (buffer.length >= 2000) flush(false);
    },
    // Ce qui est saisi ne quitte jamais le navigateur : champs de texte masqués, zones éditables
    // masquées, champs cachés, cases à cocher et boutons radio retirés de l'enregistrement.
    maskAllInputs: true,
    maskTextSelector: ctx.cfg.mask_text ? '*' : '[data-synalyse-mask], .synalyse-mask, [contenteditable]:not([contenteditable="false"])',
    blockSelector: '[data-synalyse-block], .synalyse-block, input[type="hidden"], input[type="checkbox"], input[type="radio"]',
    sampling: { mousemove: 50, scroll: 150, media: 800, input: 'last' },
    slimDOMOptions: { script: true, comment: true, headFavicon: true, headWhitespace: true, headMetaVerification: true },
    inlineStylesheet: true,
    recordCanvas: false,
    collectFonts: false
  });
  timer = setInterval(function () { flush(false); }, 5000);
  d.addEventListener('visibilitychange', function () { if (d.visibilityState === 'hidden') flush(true); });
  w.addEventListener('pagehide', function () { flush(true); });

  // Appelé par le traceur quand le visiteur retire son consentement ou s'oppose à la mesure.
  ctx.stop = function () { halt(true); };
})(window, document);
