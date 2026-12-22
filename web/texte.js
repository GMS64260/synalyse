// Texte d'une tuile : un Markdown réduit (titres, listes, gras, italique, code, liens). Il devient des éléments de la
// page, jamais du HTML : une balise écrite dans le texte se lit telle quelle.

import { h } from './ui.js';

/** Adresse qu'un lien peut ouvrir ; null pour toute autre. */
export function safeUrl(text) {
  try {
    const url = new URL(text);
    return ['https:', 'http:', 'mailto:'].includes(url.protocol) ? url.href : null;
  } catch { return null; }
}

const INLINE = /`([^`]+)`|\[([^\]]+)\]\(([^()\s]+)\)|\*\*(.+?)\*\*(?!\*)|\*(?!\s)([^*]+?)\*/;

/** Morceaux d'une ligne : du texte, ou { tag, parts, href }. */
export function inline(text) {
  const out = [];
  let rest = text;
  for (let found = INLINE.exec(rest); found; found = INLINE.exec(rest)) {
    if (found.index) out.push(rest.slice(0, found.index));
    const [whole, code, label, url, strong, em] = found;
    if (code) out.push({ tag: 'code', parts: [code] });
    else if (label) out.push(safeUrl(url) ? { tag: 'a', href: safeUrl(url), parts: inline(label) } : whole);
    else out.push({ tag: strong ? 'strong' : 'em', parts: inline(strong ?? em) });
    rest = rest.slice(found.index + whole.length);
  }
  if (rest) out.push(rest);
  return out;
}

/** Blocs d'un texte : { tag: 'h1'…'h3' | 'p' | 'ul' | 'ol', lines }, une ligne par élément de liste. */
export function blocks(text) {
  const out = [];
  let open = null;
  for (const line of text.split(/\r?\n/)) {
    const title = line.match(/^(#{1,3})\s+(.*\S)/);
    const item = line.match(/^\s*(?:([-*])|(\d+)[.)])\s+(.*\S)/);
    if (!line.trim()) open = null;
    else if (title) { out.push({ tag: `h${title[1].length}`, lines: [title[2]] }); open = null; }
    else {
      const tag = item ? (item[1] ? 'ul' : 'ol') : 'p';
      if (open?.tag !== tag) out.push(open = { tag, lines: [], ...(tag === 'ol' && item[2] !== '1' ? { start: item[2] } : {}) });
      open.lines.push(item ? item[3] : line.trim());
    }
  }
  return out;
}

const nodes = (parts) => parts.map((part) => (typeof part === 'string' ? part
  : h(part.tag, part.tag === 'a' ? { href: part.href, target: '_blank', rel: 'noopener noreferrer' } : {}, ...nodes(part.parts))));

/** Le texte, prêt à placer. Ses titres passent sous celui de la tuile. */
export function richText(text) {
  return blocks(text).map(({ tag, lines, start }) => {
    if (tag === 'ul' || tag === 'ol') return h(tag, { start }, lines.map((line) => h('li', {}, ...nodes(inline(line)))));
    if (tag !== 'p') return h(`h${Number(tag[1]) + 2}`, {}, ...nodes(inline(lines[0])));
    return h('p', {}, ...lines.flatMap((line, i) => [i ? h('br') : null, ...nodes(inline(line))]).filter(Boolean));
  });
}
