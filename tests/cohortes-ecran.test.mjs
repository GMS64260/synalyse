// Règles d'une cohorte telles que l'écran les tient et les dit : aucun serveur n'est nécessaire.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { conditionText, proposed, queryOf, draftOf } from '../web/definition.js';
import { nameCohorts, valueLabel } from '../web/labels.js';
import { modelRules, ruleDraft, ruleOf, ruleText, rulesDraft, rulesOf } from '../web/regles.js';
import { decoded, firstColumn, parcels, typedNames } from '../web/ui.js';

const goals = [{ id: 7, name: 'Commande' }];
nameCohorts([{ id: 12, name: 'Fidèles' }]);

/** Une règle de chaque genre, avec ce qu'elle permet, et la phrase qui la dit. */
const RULES = [
  [{ kind: 'person', filter: { on: 'person', key: 'plan', op: 'is', values: ['pro', 'plus'] } }, 'ont une fiche où plan est pro ou plus'],
  [{ kind: 'person', filter: { on: 'person', key: 'plan', op: 'not_set' } }, 'ont une fiche où plan n’est pas renseigné'],
  [{ kind: 'cohort', cohort: 12 }, 'sont dans la cohorte « Fidèles »'],
  [{ kind: 'cohort', cohort: 12, not: true }, 'ne sont pas dans la cohorte « Fidèles »'],
  [{ kind: 'did', what: { events: ['Acheter'] } }, 'ont fait « Acheter »'],
  [{ kind: 'did', what: { events: ['Acheter'] }, times: { op: 'at_most', n: 3 }, when: { days: 30 } }, 'ont fait « Acheter » au plus 3 fois dans les 30 derniers jours, ou jamais'],
  [{ kind: 'did', what: { events: ['Acheter'] }, times: { op: 'at_most', n: 3 }, not: true }, 'ont fait « Acheter » plus de 3 fois'],
  [{ kind: 'did', what: { page: '/prix', filters: [{ on: 'session', key: 'device', op: 'is', values: ['2'] }] }, when: { from: '2026-01-01', to: '2026-01-31' }, not: true }, 'n’ont pas vu la page /prix (Appareil est Mobile) du 1er janvier 2026 au 31 janvier 2026'],
  [{ kind: 'did', what: { goal: 7 }, when: { from: '2026-02-01' } }, 'ont atteint l’objectif « Commande » depuis le 1er février 2026'],
  [{ kind: 'did', what: {}, when: { days: 1 } }, 'sont venues aujourd’hui'],
  [{ kind: 'first', what: {}, when: { days: 7 } }, 'sont venues pour la toute première fois dans les 7 derniers jours'],
  [{ kind: 'first', what: { goal: 7 }, when: { days: 7 }, not: true }, 'ne sont pas de celles qui ont atteint l’objectif « Commande » pour la toute première fois dans les 7 derniers jours'],
  [{ kind: 'stopped', what: {}, days: 30 }, 'ont arrêté de venir depuis 30 jours'],
  [{ kind: 'stopped', what: { goal: 7 }, days: 30, before: 90 }, 'ont arrêté d’atteindre l’objectif « Commande » depuis 30 jours, après l’avoir fait dans les 90 jours d’avant'],
  [{ kind: 'resumed', what: { page: '/prix' }, days: 7, gap: 30 }, 'ont recommencé à voir la page /prix dans les 7 derniers jours, après plus de 30 jours sans'],
  [{ kind: 'regular', what: {}, least: 3, of: 4, unit: 'week' }, 'viennent, au moins 3 des 4 dernières semaines'],
  [{ kind: 'regular', what: { events: ['Lire', 'Écrire'] }, least: 6, of: 6, unit: 'month', times: 2 }, 'font « Lire » ou « Écrire » au moins 2 fois par mois, pendant chacun des 6 derniers mois'],
  [{ kind: 'regular', what: {}, least: 1, of: 1, unit: 'week' }, 'viennent pendant la dernière semaine'],
  [{ kind: 'then', what: { page: '/prix' }, next: { events: ['Acheter'] }, within: { n: 2, unit: 'hour' }, when: { days: 90 } }, 'ont vu la page /prix, puis ont fait « Acheter » en moins de 2 heures dans les 90 derniers jours'],
];

test('chaque genre de règle passe par l’éditeur sans changer, et se dit en une phrase', () => {
  for (const [rule, text] of RULES) {
    const missing = [];
    assert.deepEqual(ruleOf(ruleDraft(rule), missing), rule);
    assert.deepEqual(missing, []);
    assert.equal(ruleText(rule, goals), text);
  }
});

test('des règles en groupes font l’aller et retour', () => {
  const rules = { match: 'any', groups: [{ rules: [RULES[0][0], RULES[2][0]] }, { match: 'any', rules: [RULES[4][0]] }] };
  assert.deepEqual(rulesOf(rulesDraft(rules)), { rules, missing: [] });
});

test('une règle commencée ne part pas : elle dit ce qui lui manque', () => {
  const lacks = (change, rule = undefined) => { const missing = []; assert.equal(ruleOf({ ...ruleDraft(rule), ...change }, missing), null); return missing; };
  assert.deepEqual(lacks({}), ['l’événement']);
  assert.deepEqual(lacks({ kind: 'cohort' }), ['la cohorte']);
  assert.deepEqual(lacks({ kind: 'person' }), ['la propriété et sa valeur']);
  assert.deepEqual(lacks({ kind: 'first', when: 'always' }, { kind: 'did', what: {} }), ['le temps où chercher la première fois']);
  assert.deepEqual(lacks({ days: '0' }, { kind: 'did', what: {}, when: { days: 3 } }), ['le nombre de jours, de 1 à 1\u202f096']);
  assert.deepEqual(lacks({ when: 'dates', from: '2026-02-01', to: '2026-01-01' }, { kind: 'did', what: {} }), ['le dernier jour, après le premier']);
  assert.deepEqual(lacks({ least: '5' }, { kind: 'regular', what: {}, least: 3, of: 4, unit: 'week' }), ['le nombre de semaines où c’est fait, de 1 à 4']);
  assert.deepEqual(rulesOf({ match: 'all', groups: [{ match: 'all', rules: [] }] }), { rules: null, missing: ['une règle au moins'] });
});

test('une règle d’une version plus récente se dit, sans deviner', () => {
  assert.equal(ruleText({ kind: 'demain', what: {} }), 'suivent une règle que cette page ne connaît pas encore');
});

test('les modèles sont des règles entières', () => {
  const models = modelRules(goals, ['$pageview', 'Acheter']);
  assert.equal(models.length, 6);
  for (const [, , rules] of models) assert.deepEqual(rulesOf(rulesDraft(rules)), { rules, missing: [] });
});

test('une cohorte se lit par son nom, en condition comme en répartition', () => {
  const [inside, outside] = ['in', 'out'].map((value) => ({ on: 'cohort', key: '12', op: 'is', values: [value] }));
  assert.equal(conditionText(inside), 'dans la cohorte « Fidèles »');
  assert.equal(conditionText(outside), 'hors de la cohorte « Fidèles »');
  assert.equal(valueLabel({ on: 'cohort', key: '12' }, 'in'), 'Dans « Fidèles »');
  assert.equal(valueLabel({ on: 'cohort', key: '99' }, 'out'), 'Hors de « n° 99 »');
  const query = { kind: 'trends', series: [{ id: 'A', math: 'visitors' }], period: '30d', where: { groups: [{ filters: [inside] }] }, breakdown: { by: [{ on: 'cohort', key: '12' }], limit: 5 } };
  assert.deepEqual(queryOf(draftOf(query)), { query, missing: [] });
  assert.match(proposed(query), /par « Fidèles »/);
});

test('des identifiants écrits, collés ou lus dans un fichier', () => {
  assert.deepEqual(typedNames('\ufeffclient-1\r\n  Dupont, Jean ; 3 \n\nclient-1\nada\tAda Martin'), ['client-1', 'Dupont, Jean ; 3', 'ada'], 'un par ligne, tel quel');
  assert.deepEqual(firstColumn('id;nom\r\n"Dupont; Jean";3\r\nx,y;4\r\n"dit ""Jo""";5'), ['id', 'Dupont; Jean', 'x,y', 'dit "Jo"'], 'le séparateur est celui de la première ligne');
  assert.deepEqual(firstColumn('"a;b",1\nc,2'), ['a;b', 'c'], 'un séparateur entre guillemets n’en est pas un');
  assert.deepEqual(firstColumn('id\tnom\n7\tAda; Martin'), ['id', '7']);
  assert.deepEqual(firstColumn('seul\n\ndeux'), ['seul', 'deux']);
  assert.deepEqual(firstColumn(''), []);
});

test('les accents d’un fichier de tableur se lisent, quel que soit son encodage', () => {
  const bytes = (...list) => new Uint8Array(list).buffer;
  assert.equal(decoded(new TextEncoder().encode('Zoé').buffer), 'Zoé');
  assert.equal(decoded(bytes(0x5a, 0x6f, 0xe9, 0x20, 0x80)), 'Zoé €', 'Windows');
  assert.equal(decoded(bytes(0xff, 0xfe, 0x5a, 0, 0xe9, 0)), 'Zé', 'UTF-16');
  assert.equal(decoded(bytes(0xfe, 0xff, 0, 0x5a, 0, 0xe9)), 'Zé');
  assert.equal(decoded(bytes()), '');
});

test('une longue liste part en plusieurs envois, bornés en nombre et en octets', () => {
  const many = Array.from({ length: 25_001 }, (_, i) => `client-${i}`);
  assert.deepEqual(parcels(many, 10_000, 1_000_000).map((one) => one.length), [10_000, 10_000, 5001]);
  assert.deepEqual(parcels(many, 10_000, 1_000_000).flat(), many);
  const heavy = parcels(Array.from({ length: 9000 }, (_, i) => `${i}é`.padEnd(100, 'é')), 10_000, 1_000_000);
  assert.ok(heavy.length > 1 && heavy.every((one) => new TextEncoder().encode(JSON.stringify(one)).length <= 1_000_002));
  assert.deepEqual(parcels(['x'.repeat(50), 'y'], 10, 10).map((one) => one.length), [1, 1], 'un texte trop lourd part seul : le serveur dira pourquoi');
});

test('une adresse qui porte une règle inconnue ne se dessine pas', () => {
  for (const rule of [{ kind: 'demain' }, { kind: 'did.not' }, {}, { kind: 'toString' }]) assert.throws(() => rulesDraft({ groups: [{ rules: [rule] }] }), /inconnu/);
});
