// Muhabbet — metin kuralları (docs/PROTOCOL.md). Saf modül: hiçbir şey içe
// aktarmaz ve DOM'a dokunmaz, böylece Node testleri de yükleyebilir.

// Bildirim ve yanıt önizlemesi için biçimsiz metin: spoiler gizlenir, işaretler atılır.
export const plainText = (t) => String(t || '').replace(/\|\|[\s\S]+?\|\|/g, '▮▮▮').replace(/```|\*\*|__|~~|[*`]/g, '').replace(/\s+/g, ' ').trim();

// PROTOCOL nameKey: Unicode küçük harf, sonra `ı` → `i` ve U+0307 atılır;
// böylece `İrem`, `irem` ve `IREM` aynı addır.
export const nameKey = (s) => String(s || '').toLowerCase().replace(/̇/g, '').replace(/ı/g, 'i');

const SPACE = /^\p{White_Space}$/u;
const WORD = /^[\p{Alphabetic}\p{N}]$/u;

// PROTOCOL bahsetme kuralı (sunucunun `mentions` sayısıyla aynı): nameKey(text)
// içinde, metnin başında ya da bir boşluktan sonra gelen `@`, ardından
// nameKey(name), ardından metnin sonu ya da harf veya rakam olmayan bir karakter.
export function mentionsName(text, name) {
  const key = nameKey(name);
  if (!key) return false;
  const t = nameKey(text);
  const needle = '@' + key;
  for (let at = t.indexOf(needle); at !== -1; at = t.indexOf(needle, at + 1)) {
    // Boşluk karakterlerinin hepsi BMP'de; vekil çiftin yarısı asla boşluk sayılmaz.
    if (at > 0 && !SPACE.test(t[at - 1])) continue;
    const end = at + needle.length;
    if (end >= t.length) return true;
    if (!WORD.test(String.fromCodePoint(t.codePointAt(end)))) return true;
  }
  return false;
}
