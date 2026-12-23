// Fabrique une petite base de localisation au format MaxMind DB (https://maxmind.github.io/MaxMind-DB/) : les tests n'en
// téléchargent pas. Arbre IPv6, adresses IPv4 sous ::/96, enregistrements de 24 bits.
import { BlockList, isIPv4 } from 'node:net';

const MARKER = Buffer.from('\xab\xcd\xefMaxMind.com', 'latin1');
const [STRING, UINT16, UINT32, MAP, UINT64, ARRAY] = [2, 5, 6, 7, 9, 11];

/** Octet de contrôle : le type, et la taille de ce qui suit. */
function control(type, size) {
  const [short, more] = size < 29 ? [size, []] : size < 285 ? [29, [size - 29]] : [30, [(size - 285) >> 8, (size - 285) & 0xff]];
  return Buffer.from(type < 8 ? [(type << 5) | short, ...more] : [short, type - 7, ...more]);
}

function integer(type, value) {
  const bytes = [];
  for (let left = BigInt(value); left > 0n; left >>= 8n) bytes.unshift(Number(left & 0xffn));
  return Buffer.concat([control(type, bytes.length), Buffer.from(bytes)]);
}

/** Un texte, une liste, un objet ; un nombre s'écrit `{ uint16: 6 }`, `{ uint32: … }` ou `{ uint64: … }`. */
function encode(value) {
  if (typeof value === 'string') { const text = Buffer.from(value); return Buffer.concat([control(STRING, text.length), text]); }
  if (Array.isArray(value)) return Buffer.concat([control(ARRAY, value.length), ...value.map(encode)]);
  const entries = Object.entries(value);
  if (entries.length === 1 && /^uint\d+$/.test(entries[0][0])) return integer({ uint16: UINT16, uint32: UINT32, uint64: UINT64 }[entries[0][0]], entries[0][1]);
  return Buffer.concat([control(MAP, entries.length), ...entries.flatMap(([key, one]) => [encode(key), encode(one)])]);
}

/** Les 128 bits d'une adresse. */
function bits(address) {
  const groups = isIPv4(address) ? null : address.split('::').map((half) => half.split(':').filter(Boolean));
  const words = groups ? [...groups[0], ...Array(8 - groups.flat().length).fill('0'), ...(groups[1] ?? [])].map((word) => parseInt(word, 16))
    : [0, 0, 0, 0, 0, 0, ...address.split('.').map(Number).reduce((all, byte, i) => (i % 2 ? [...all.slice(0, -1), all.at(-1) * 256 + byte] : [...all, byte]), [])];
  return words.map((word) => word.toString(2).padStart(16, '0')).join('');
}

/** `networks` : [['203.0.113.0/24', enregistrement], …], sans qu'un réseau en contienne un autre. */
export function mmdb(networks, { kind = 'DBIP-City-Lite', built = new Date() } = {}) {
  const nodes = [[null, null]];
  const data = [];
  let size = 0;
  for (const [network, record] of networks) {
    const [address, length] = network.split('/');
    new BlockList().addSubnet(address, Number(length), isIPv4(address) ? 'ipv4' : 'ipv6'); // refuse un réseau mal écrit
    const path = bits(address).slice(0, Number(length) + (isIPv4(address) ? 96 : 0));
    let at = 0;
    for (const bit of path.slice(0, -1)) {
      if (nodes[at][bit] === null) { nodes.push([null, null]); nodes[at][bit] = nodes.length - 1; }
      at = nodes[at][bit];
    }
    const bytes = encode(record);
    nodes[at][path.at(-1)] = { offset: size };
    data.push(bytes);
    size += bytes.length;
  }
  const tree = Buffer.alloc(nodes.length * 6);
  nodes.forEach((node, i) => node.forEach((side, bit) => tree.writeUIntBE(side === null ? nodes.length : typeof side === 'number' ? side : nodes.length + 16 + side.offset, i * 6 + bit * 3, 3)));
  const metadata = encode({
    binary_format_major_version: { uint16: 2 }, binary_format_minor_version: { uint16: 0 }, build_epoch: { uint64: Math.floor(built / 1000) },
    database_type: kind, description: { en: 'Base d’essai' }, ip_version: { uint16: 6 }, languages: ['en', 'fr'],
    node_count: { uint32: nodes.length }, record_size: { uint16: 24 },
  });
  return Buffer.concat([tree, Buffer.alloc(16), ...data, MARKER, metadata]);
}

/** Un enregistrement de ville, tel que DB-IP et GeoLite2 l'écrivent. */
export const town = (country, region, city) => ({
  ...(city ? { city: { names: { en: city } } } : {}), country: { iso_code: country, names: { en: country } },
  ...(region ? { subdivisions: [{ names: typeof region === 'string' ? { en: region } : region }] } : {}),
});
