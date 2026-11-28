// Güvenli mesaj biçimlendirme: **kalın**, *italik*, __altı çizili__, ~~üstü çizili~~, `kod`, ```kod bloğu```,
// ||spoiler||, > alıntı, bağlantılar ve @bahsetmeler. HTML asla doğrudan eklenmez.
import { h } from './ui.js';

const INLINE = [
  { re: /\*\*([\s\S]+?)\*\*/y, tag: 'strong' },
  { re: /__([\s\S]+?)__/y, tag: 'u' },
  { re: /\*([^*\n]+?)\*/y, tag: 'em' },
  { re: /_([^_\n]+?)_/y, tag: 'em', word: true },
  { re: /~~([\s\S]+?)~~/y, tag: 's' },
  { re: /\|\|([\s\S]+?)\|\|/y, tag: 'spoiler' },
];

export function renderMarkdown(text, ctx) {
  const frag = document.createDocumentFragment();
  // Kod blokları önce
  const parts = text.split(/(```[\s\S]*?```)/g);
  for (const part of parts) {
    if (part.startsWith('```') && part.endsWith('```') && part.length >= 6) {
      let code = part.slice(3, -3);
      const nl = code.indexOf('\n');
      if (nl > -1 && /^[a-z0-9+#-]{1,15}$/i.test(code.slice(0, nl).trim())) code = code.slice(nl + 1);
      frag.append(h('pre', { class: 'md-pre' }, h('code', {}, code.replace(/^\n|\n$/g, ''))));
      continue;
    }
    // Alıntı satırları
    const lines = part.split('\n');
    let quote = null;
    lines.forEach((line, i) => {
      const isQuote = /^> /.test(line);
      if (isQuote) {
        if (!quote) { quote = h('blockquote', { class: 'md-quote' }); frag.append(quote); } else quote.append('\n');
        quote.append(inline(line.slice(2), ctx));
      } else {
        quote = null;
        frag.append(inline(line, ctx));
        if (i < lines.length - 1) frag.append('\n');
      }
    });
  }
  return frag;
}

function inline(text, ctx) {
  const out = document.createDocumentFragment();
  let buf = '';
  const flush = () => { if (buf) { out.append(buf); buf = ''; } };
  let i = 0;
  while (i < text.length) {
    const ch = text[i];
    // satır içi kod
    if (ch === '`') {
      const end = text.indexOf('`', i + 1);
      if (end > i + 1) { flush(); out.append(h('code', { class: 'md-code' }, text.slice(i + 1, end))); i = end + 1; continue; }
    }
    // bağlantı
    if ((ch === 'h') && /^https?:\/\//.test(text.slice(i, i + 8))) {
      const m = /^https?:\/\/[^\s<>"]+/.exec(text.slice(i));
      if (m) {
        const url = m[0].replace(/[),.!?;:'"]+$/, '');
        flush();
        out.append(h('a', { href: url, class: 'md-link', onclick: (e) => { e.preventDefault(); ctx?.openLink?.(url); } }, url));
        i += url.length; continue;
      }
    }
    // bahsetme
    if (ch === '@' && (i === 0 || /\s|[(]/.test(text[i - 1]))) {
      const m = /^@([^\s@]{2,24})/.exec(text.slice(i));
      const u = m && ctx?.findUser?.(m[1]);
      if (u) {
        flush();
        out.append(h('span', { class: 'mention' + (u.id === ctx.meId ? ' me' : ''), onclick: (e) => ctx.openProfile?.(u.id, e.currentTarget) }, '@' + u.name));
        i += 1 + u.name.length; continue;
      }
    }
    // biçimler
    let matched = false;
    for (const f of '*_~|'.includes(ch) ? INLINE : []) {
      if (f.word && i > 0 && /\w/.test(text[i - 1])) continue;
      f.re.lastIndex = i;
      const m = f.re.exec(text);
      if (m && m[1].trim()) {
        flush();
        const inner = inline(m[1], ctx);
        if (f.tag === 'spoiler') out.append(h('span', { class: 'spoiler', onclick: (e) => e.currentTarget.classList.add('shown') }, inner));
        else out.append(h(f.tag, {}, inner));
        i += m[0].length; matched = true; break;
      }
    }
    if (matched) continue;
    buf += ch; i++;
  }
  flush();
  return out;
}

// Yalnızca emojiden oluşan kısa mesajları büyük göster
export function isJumbo(text) {
  const t = text.replace(/\s+/g, '');
  if (!t || t.length > 40) return false;
  return /^(\p{Extended_Pictographic}|\p{Emoji_Modifier}|\p{Emoji_Component}|‍|️|\p{Regional_Indicator})+$/u.test(t)
    && [...new Intl.Segmenter().segment(t)].length <= 27;
}
