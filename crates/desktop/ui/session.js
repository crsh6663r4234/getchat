// Muhabbet — sunucu seçimi, kayıtlı hesap bilgisi ve açılış akışı.
// Saf modül: hiçbir şey içe aktarmaz, yüklenirken DOM'a dokunmaz.

export const DEFAULT_SERVER = 'https://ghost-cassper.duckdns.org';
export const LEGACY_SERVER = 'https://185.158.151.179';
export const LOCAL_SENTINEL = '__ghostchat_local__';
export const SERVER_KEY = 'ghostchat.server';

export function normBase(s) {
  s = String(s || '').trim().replace(/\/+$/, '');
  if (s && !/^https?:\/\//i.test(s)) s = 'http://' + s;
  return s;
}

const isLoopback = (host) => host === 'localhost' || host === '::1' || host === '[::1]' || /^127(?:\.\d{1,3}){3}$/.test(host);

// GhostChat'in kuralları: "bu bilgisayar" yerel sunucudur; boş, yerel, eski
// varsayılan ya da geçersiz bir adres varsayılan sunucuya döner.
export function chooseServer(saved, localBase) {
  if (saved === LOCAL_SENTINEL) return localBase;
  const base = normBase(saved);
  if (!base) return DEFAULT_SERVER;
  let url;
  try { url = new URL(base); } catch { return DEFAULT_SERVER; }
  if (isLoopback(url.hostname) || url.origin === LEGACY_SERVER) return DEFAULT_SERVER;
  return base;
}

export async function serverKey(base) {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(normBase(base)));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

// Masaüstünde Windows Kimlik Bilgileri (credential_* komutları), tarayıcıda
// `muhabbet.session.<base>` anahtarı. Kabuğun İngilizce hata metinleri
// kullanıcıya hiç gösterilmez; yerine Türkçe metinler gelir.
const READ_FAILED = 'Kayıtlı hesap bilgisi okunamadı.';
const SAVE_FAILED = 'Hesap bilgisi kaydedilemedi.';
const DELETE_FAILED = 'Hesap bilgisi silinemedi.';

// Yerel sunucunun adresi her açılışta başka bir porttur; kayıtlı bilgisi
// porta göre değil LOCAL_SENTINEL'e göre saklanır ki yeniden başlatınca kaybolmasın.
export function createSessionStore({ invoke, storage, localBase } = {}) {
  if (invoke) {
    const keyFor = (base) => {
      const local = localBase ? normBase(localBase()) : '';
      return serverKey(local && normBase(base) === local ? LOCAL_SENTINEL : base);
    };
    const call = async (message, cmd, base, extra) => {
      const key = await keyFor(base);
      try { return await invoke(cmd, { serverKey: key, ...extra }); }
      catch (err) { console.warn(cmd, err); throw new Error(message); }
    };
    return {
      async load(base) {
        const [token, recoveryKey] = await Promise.all([
          call(READ_FAILED, 'credential_get', base), call(READ_FAILED, 'credential_get_recovery', base),
        ]);
        return { token: token || '', recoveryKey: recoveryKey || '' };
      },
      saveToken: async (base, token) => { await call(SAVE_FAILED, 'credential_set', base, { token }); },
      saveKey: async (base, key) => { await call(SAVE_FAILED, 'credential_set_recovery', base, { token: key }); },
      clearToken: async (base) => { await call(DELETE_FAILED, 'credential_delete', base); },
      clearKey: async (base) => { await call(DELETE_FAILED, 'credential_delete_recovery', base); },
    };
  }
  const name = (base) => 'muhabbet.session.' + normBase(base);
  const get = (base) => {
    try { const v = JSON.parse(storage.getItem(name(base)) || '{}'); return v && typeof v === 'object' ? v : {}; } catch { return {}; }
  };
  const put = (base, patch) => {
    const v = { ...get(base), ...patch };
    for (const k of Object.keys(v)) if (!v[k]) delete v[k];
    try {
      if (Object.keys(v).length) storage.setItem(name(base), JSON.stringify(v));
      else storage.removeItem(name(base));
    } catch { throw new Error(SAVE_FAILED); }
  };
  return {
    async load(base) { const v = get(base); return { token: String(v.token || ''), recoveryKey: String(v.recoveryKey || '') }; },
    saveToken: async (base, token) => put(base, { token }),
    saveKey: async (base, recoveryKey) => put(base, { recoveryKey }),
    clearToken: async (base) => put(base, { token: '' }),
    clearKey: async (base) => put(base, { recoveryKey: '' }),
  };
}

const UNREACHABLE = 'Sunucuya ulaşılamadı. Biraz sonra tekrar dene.';
const isNetwork = (err) => !err?.status;

// Açılış akışı. `api(path, {method, body, token})` başarıda yanıtı döner,
// HTTP hatasında `status` taşıyan bir Error, ağ hatasında `status`suz bir hata atar.
// Dönüş: {screen: 'app'|'login'|'oldServer'|'offline', message?, info?, token?, user?, recoveryKey?}
export async function startSession({ api, store, base }) {
  let info;
  try { info = await api('/api/info'); }
  catch (err) { return { screen: err?.status === 404 ? 'oldServer' : 'offline' }; }

  let saved;
  try { saved = await store.load(base); }
  catch (err) { return { screen: 'login', info, recoveryKey: '', message: err?.message || READ_FAILED }; }
  let { token, recoveryKey } = saved;

  if (token) {
    try {
      const { user } = await api('/api/me', { token });
      return { screen: 'app', info, token, user, recoveryKey };
    } catch (err) {
      if (err?.status !== 401) return { screen: 'offline', info };
      token = '';
      try { await store.clearToken(base); } catch {}
    }
  }

  if (recoveryKey) {
    try {
      const r = await api('/api/recover', { method: 'POST', body: { key: recoveryKey } });
      const out = { screen: 'app', info, token: r.token, user: r.user, recoveryKey };
      try { await store.saveToken(base, r.token); } catch (err) { out.message = err?.message || SAVE_FAILED; }
      return out;
    } catch (err) {
      if (err?.status === 401) {
        try { await store.clearKey(base); } catch {}
        return { screen: 'login', info, recoveryKey: '' };
      }
      return { screen: 'login', info, recoveryKey, message: isNetwork(err) ? UNREACHABLE : err.message };
    }
  }

  return { screen: 'login', info, recoveryKey: '' };
}

export function mergeUsers(map, users) {
  for (const u of users || []) if (u && u.id != null) map.set(u.id, u);
  return map;
}
