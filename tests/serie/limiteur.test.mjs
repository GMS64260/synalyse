// Limiteur de connexions par adresse : cinquante échecs depuis une même adresse, comptes connus
// compris, bloquent les essais suivants, bon mot de passe compris. Lancé seul (tests/serie, un
// fichier à la fois) : il bloque l'adresse des tests, puis efface ses compteurs.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { API, PASSWORD, call } from '../helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';

function sql(text) {
  return new Promise((resolve, reject) => {
    const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-qAt', '-c', text], { stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '', err = '';
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.on('close', (code) => (code === 0 ? resolve(out.trim()) : reject(new Error(err))));
  });
}

const attempt = (email, password = 'mauvais-mot-de-passe') => call('POST', `${API}/auth/login`, { body: { email, password } });

test('cinquante échecs depuis une adresse, comptes connus compris, la bloquent', {
  skip: PSQL ? false : 'SYNALYSE_TEST_PSQL requis',
  timeout: 300000,
}, async () => {
  await sql('DELETE FROM login_attempts');
  try {
    // Quatorze échecs sur deux comptes existants, chacun sous son propre seuil (8)…
    for (let i = 0; i < 7; i += 1) {
      for (const email of ['dev@synalyse.test', 'autre@synalyse.test']) assert.equal((await attempt(email)).status, 400);
    }
    // … et trente-cinq sur des comptes inconnus : 49 échecs, le bon mot de passe passe encore.
    for (let i = 0; i < 35; i += 1) assert.equal((await attempt(`inconnu-${i}@synalyse.test`)).status, 400);
    assert.equal((await attempt('dev@synalyse.test', PASSWORD)).status, 200);
    // Le cinquantième bloque l'adresse : les échecs sur des comptes connus ont compté.
    assert.equal((await attempt('inconnu-35@synalyse.test')).status, 400);
    const blocked = await attempt('dev@synalyse.test', PASSWORD);
    assert.equal(blocked.status, 429);
    assert.equal(blocked.body.error.code, 'too_many_requests');
    assert.equal((await attempt('autre@synalyse.test', PASSWORD)).status, 429, 'tous les comptes depuis cette adresse');
  } finally {
    await sql('DELETE FROM login_attempts');
  }
  assert.equal((await attempt('dev@synalyse.test', PASSWORD)).status, 200);
});
