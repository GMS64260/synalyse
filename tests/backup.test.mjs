// Sauvegarde et restauration (bin/backup, bin/restore) : lecture de la connexion comme le serveur,
// mot de passe jamais sur une ligne de commande. La chaîne complète (sauvegarde, restauration dans
// une base neuve, serveur sur la base restaurée) tourne à part : `bin/dev restauration` et la tâche
// « restauration » de la CI.
import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';

const exec = promisify(execFile);
const LIB = new URL('../bin/synalyse-db.sh', import.meta.url).pathname;

/** Lance connect_setup sous sh avec ces variables ; rend l'adresse sans mot de passe, le fichier
 *  de mots de passe et PGSSLROOTCERT, ou l'erreur. */
async function setup(env) {
  const script = `. "$1"; connect_setup; printf '%s\\n' "$CONNINFO"; printf '%s\\n' "\${PGSSLROOTCERT:-}";
    if [ -n "\${PGPASSFILE:-}" ]; then cat "$PGPASSFILE"; stat -c %a "$PGPASSFILE"; fi; cleanup`;
  try {
    const { stdout } = await exec('sh', ['-c', script, 'essai', LIB], { env: { PATH: process.env.PATH, ...env } });
    const [conninfo, rootcert, pass, mode] = stdout.split('\n');
    return { conninfo, rootcert, pass, mode };
  } catch (error) {
    return { error: error.stderr };
  }
}

test('l\'adresse perd son mot de passe, qui passe par un fichier de mots de passe temporaire', async () => {
  const plain = await setup({ SYNALYSE_DATABASE_URL: 'postgres://synalyse_app:s3cret@db:5432/synalyse' });
  assert.equal(plain.conninfo, 'postgres://synalyse_app@db:5432/synalyse');
  assert.equal(plain.pass, '*:*:*:*:s3cret');
  assert.equal(plain.mode, '600');

  // Le propriétaire l'emporte ; %XX décodé ; « : » et « \\ » échappés dans le fichier ; « @ » encodé.
  const owner = await setup({
    SYNALYSE_DATABASE_URL: 'postgres://app:a@db/s',
    SYNALYSE_DATABASE_OWNER_URL: 'postgresql://own%65r:p%40ss%3Aw%2Fd%5C@db.exemple:6432/synalyse?sslmode=verify-full&application_name=x',
    SYNALYSE_DATABASE_CA_FILE: '/run/ca.pem',
  });
  assert.equal(owner.conninfo, 'postgresql://own%65r@db.exemple:6432/synalyse?sslmode=verify-full&application_name=x');
  assert.equal(owner.pass, '*:*:*:*:p@ss\\:w/d\\\\');
  assert.equal(owner.rootcert, '/run/ca.pem', 'autorité donnée pour verify-full');

  // Sans mot de passe : ni fichier, ni changement de l'adresse ; sans verify-*, pas d'autorité.
  const socket = await setup({ SYNALYSE_DATABASE_URL: 'postgres:///synalyse?host=/run/postgresql', SYNALYSE_DATABASE_CA_FILE: '/run/ca.pem' });
  assert.deepEqual([socket.conninfo, socket.rootcert, socket.pass], ['postgres:///synalyse?host=/run/postgresql', '', '']);

  // Comme libpq : les identifiants s'arrêtent au premier « @ » placé avant tout « / », même si le
  // mot de passe contient un « ? » ; « password= » dans les paramètres sort aussi de l'adresse.
  const question = await setup({ SYNALYSE_DATABASE_URL: 'postgres://own:pa?ss@db/s' });
  assert.deepEqual([question.conninfo, question.pass], ['postgres://own@db/s', '*:*:*:*:pa?ss']);
  const param = await setup({ SYNALYSE_DATABASE_URL: 'postgres://own@db/s?sslmode=require&password=a%26b&application_name=x' });
  assert.deepEqual([param.conninfo, param.pass], ['postgres://own@db/s?sslmode=require&application_name=x', '*:*:*:*:a&b']);
  const encoded = await setup({ SYNALYSE_DATABASE_URL: 'postgres://own:ancien@db/s?pass%77ord=nouveau' });
  assert.deepEqual([encoded.conninfo, encoded.pass], ['postgres://own@db/s', '*:*:*:*:nouveau'], 'nom encodé, le dernier l\'emporte');

  // Forme « clé=valeur », guillemets et échappements compris.
  const kv = await setup({ SYNALYSE_DATABASE_URL: "host=db user=synalyse password='un mot\\'de passe' dbname=synalyse sslmode=require" });
  assert.equal(kv.conninfo, 'host=db user=synalyse dbname=synalyse sslmode=require');
  assert.equal(kv.pass, "*:*:*:*:un mot'de passe");
});

test('les adresses se lisent dans un fichier, aux mêmes règles que le serveur', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'synalyse-sauvegarde-'));
  try {
    await writeFile(join(dir, 'url'), 'postgres://o:fichier@db/s\r\n');
    await writeFile(join(dir, 'vide'), '\n');
    const fromFile = await setup({ SYNALYSE_DATABASE_OWNER_URL_FILE: join(dir, 'url') });
    assert.equal(fromFile.conninfo, 'postgres://o@db/s');
    assert.equal(fromFile.pass, '*:*:*:*:fichier', 'saut de ligne final retiré');
    // Variable vide ignorée, comme le fait un modèle Compose « X: ${X:-} ».
    const empty = await setup({ SYNALYSE_DATABASE_OWNER_URL: '', SYNALYSE_DATABASE_URL_FILE: join(dir, 'url') });
    assert.equal(empty.conninfo, 'postgres://o@db/s');

    const both = await setup({ SYNALYSE_DATABASE_URL: 'postgres://a:secret@db/s', SYNALYSE_DATABASE_URL_FILE: join(dir, 'url') });
    assert.match(both.error, /SYNALYSE_DATABASE_URL et SYNALYSE_DATABASE_URL_FILE/);
    assert.ok(!both.error.includes('secret') && !both.error.includes('fichier@'), 'jamais le contenu');
    assert.match((await setup({ SYNALYSE_DATABASE_URL_FILE: join(dir, 'vide') })).error, /est vide/);
    assert.match((await setup({ SYNALYSE_DATABASE_URL_FILE: join(dir, 'absent') })).error, /lecture de .*absent impossible/);
    assert.match((await setup({})).error, /obligatoire/);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('les scripts refusent un usage incomplet sans rien toucher', async () => {
  for (const script of ['backup', 'restore']) {
    const path = new URL(`../bin/${script}`, import.meta.url).pathname;
    const text = await readFile(path, 'utf8');
    assert.match(text, /^#!\/bin\/sh\n/, 'sh POSIX');
    assert.ok(!/PGPASSWORD=/.test(text), 'pas de mot de passe en variable passée sur la ligne de commande');
    const run = await exec('sh', [path], { env: { PATH: process.env.PATH } }).catch((e) => e);
    assert.equal(run.code, 2, `${script} sans argument`);
    assert.match(run.stderr, new RegExp(`Usage : bin/${script}`));
  }
  const dir = await mkdtemp(join(tmpdir(), 'synalyse-sauvegarde-'));
  try {
    const restore = new URL('../bin/restore', import.meta.url).pathname;
    const run = await exec('sh', [restore, dir], { env: { PATH: process.env.PATH } }).catch((e) => e);
    assert.equal(run.code, 1);
    assert.match(run.stderr, /n'est pas une sauvegarde/);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

/** Dossier d'essai : outils PostgreSQL simulés (pg_dump écrit un faux vidage et note ses arguments ;
 *  pg_restore --list liste ce que dit SALT), dossier de données et destination. */
async function bench({ salt = false } = {}) {
  // Dans target/ (ignoré par git) plutôt que dans le dossier temporaire, parfois monté noexec :
  // les outils simulés doivent pouvoir s'exécuter.
  const base = new URL('../target/', import.meta.url).pathname;
  await mkdir(base, { recursive: true });
  const root = await mkdtemp(join(base, 'essai-sauvegarde-'));
  const tools = join(root, 'outils'), data = join(root, 'donnees'), dest = join(root, 'sauvegardes');
  for (const dir of [tools, data, dest, join(data, 'recordings', '7'), join(data, 'lost+found')]) await mkdir(dir, { recursive: true });
  await writeFile(join(tools, 'pg_dump'), `#!/bin/sh
[ "$1" = --version ] && { echo 'pg_dump (PostgreSQL) 17.9'; exit 0; }
printf '%s\\n' "$@" > "${root}/arguments"
for a; do case $a in --file=*) printf 'vidage' > "\${a#--file=}" ;; esac; done
`, { mode: 0o755 });
  await writeFile(join(tools, 'pg_restore'), `#!/bin/sh
echo '1; 0 0 TABLE DATA public events synalyse_owner'
${salt ? "echo '2; 0 0 TABLE DATA public visitor_salts synalyse_owner'" : ''}
`, { mode: 0o755 });
  await writeFile(join(data, 'recordings', '7', '0123456789abcdef.rec'), 'enregistrement', { mode: 0o600 });
  await writeFile(join(data, 'last-backup'), '2026-01-01T00:00:00Z\n');
  await writeFile(join(data, 'geoip.mmdb'), 'base de localisation');
  const run = (args = [dest], extra = {}) => exec('sh', [new URL('../bin/backup', import.meta.url).pathname, ...args], {
    env: { PATH: `${tools}:${process.env.PATH}`, SYNALYSE_DATA_DIR: data, SYNALYSE_DATABASE_OWNER_URL: 'postgres://own:s3cret@db/s', ...extra },
  }).catch((e) => e);
  return { root, data, dest, run };
}

test('bin/backup : instantané par liens durs, empreintes, last-backup, mot de passe hors de la ligne de commande', async () => {
  const b = await bench();
  try {
    const run = await b.run();
    assert.ok(!run.code, run.stderr);
    const [name, ...others] = await readdir(b.dest);
    assert.deepEqual(others, [], 'ni dossier partiel ni autre sauvegarde');
    assert.match(name, /^synalyse-\d{8}T\d{6}Z$/);
    const folder = join(b.dest, name);
    const sums = await exec('sha256sum', ['-c', 'SHA256SUMS'], { cwd: folder });
    assert.match(sums.stdout, /base\.dump: OK/);
    const listing = (await exec('tar', ['-tf', join(folder, 'donnees.tar')])).stdout.split('\n');
    assert.ok(listing.includes('./recordings/7/0123456789abcdef.rec'), listing.join(' '));
    assert.ok(!listing.some((f) => /last-backup|lost\+found|sauvegarde-en-cours|geoip/.test(f)), listing.join(' '));
    assert.ok(!(await readdir(b.data)).includes('.sauvegarde-en-cours'), 'instantané retiré');
    const stamp = (await readFile(join(b.data, 'last-backup'), 'utf8')).trim();
    assert.match(stamp, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/);
    assert.notEqual(stamp, '2026-01-01T00:00:00Z');
    const args = await readFile(join(b.root, 'arguments'), 'utf8');
    assert.ok(args.includes('--no-unlogged-table-data') && args.includes('--dbname=postgres://own@db/s'), args);
    assert.ok(!args.includes('s3cret'), 'le mot de passe ne passe pas par la ligne de commande');
  } finally {
    await rm(b.root, { recursive: true, force: true });
  }
});

test('bin/backup refuse le sel dans la copie, une sauvegarde en cours et une destination dans les données', async () => {
  const b = await bench({ salt: true });
  try {
    const salted = await b.run();
    assert.equal(salted.code, 1);
    assert.match(salted.stderr, /contient le sel du jour/);
    assert.deepEqual(await readdir(b.dest), [], 'copie effacée, pas de dossier partiel');
    assert.equal(await readFile(join(b.data, 'last-backup'), 'utf8'), '2026-01-01T00:00:00Z\n', 'last-backup inchangé');
    assert.ok(!(await readdir(b.data)).includes('.sauvegarde-en-cours'), 'verrou retiré après l\'échec');

    await mkdir(join(b.data, '.sauvegarde-en-cours'));
    const busy = await b.run();
    assert.equal(busy.code, 1);
    assert.match(busy.stderr, /déjà en cours/);
    assert.ok((await readdir(b.data)).includes('.sauvegarde-en-cours'), 'le verrou d\'une autre sauvegarde n\'est pas touché');

    await mkdir(join(b.data, 'copies'));
    const inside = await b.run([join(b.data, 'copies')]);
    assert.equal(inside.code, 1);
    assert.match(inside.stderr, /dans SYNALYSE_DATA_DIR/);
  } finally {
    await rm(b.root, { recursive: true, force: true });
  }
});
