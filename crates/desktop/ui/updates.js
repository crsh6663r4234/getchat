// Muhabbet — güncelleme kuralları. Saf modül: hiçbir şey içe aktarmaz,
// yüklenirken DOM'a dokunmaz.

export const BETA_KEY = 'ghostchat.update.beta';

// Kanal yalnızca ayar tam olarak 'true' ise beta; okunamayan depolama kararlıdır.
export function updateChannel(storage) {
  try { return storage?.getItem(BETA_KEY) === 'true' ? 'beta' : 'stable'; } catch { return 'stable'; }
}

// Açılıştaki zorunlu güncelleme kapısı: yalnızca {configured: true, available: true}
// yüklemeye gider. Hata, eksik ya da beklenmedik yanıt uygulamanın açılmasını engellemez.
export function gateAction(result) {
  if (!result || result instanceof Error || typeof result !== 'object') return 'continue';
  return result.configured === true && result.available === true ? 'install' : 'continue';
}

const KNOWN = [
  'Daha yeni bir sürüm yayımlandı. Güncellemeleri yeniden denetle.',
  'Şu an yüklenecek bir güncelleme yok.',
];
export const UPDATE_FAILED = 'Güncelleme yapılamadı. İnternet bağlantını denetleyip tekrar dene.';

// Kabuktan gelen İngilizce hata metinleri kullanıcıya hiç gösterilmez.
export function updateErrorText(err) {
  const text = String(err?.message ?? err ?? '');
  return KNOWN.includes(text) ? text : UPDATE_FAILED;
}
