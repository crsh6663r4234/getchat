// The Muhabbet client in crates/desktop/ui: page rules (no inline script, CSP),
// the id contract between main.js and index.html, and the pure helpers in
// session.js and text.js (server choice, start-up flow, credential store,
// the PROTOCOL name and mention rules). The helpers are ES modules; they are
// imported through temp .mjs copies so this runs on plain Node without flags.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const crypto = require('node:crypto');
const assert = require('node:assert/strict');
const { pathToFileURL } = require('node:url');

const root = path.join(__dirname, '..');
const ui = path.join(root, 'crates/desktop/ui');
const read = (file) => fs.readFileSync(path.join(ui, file), 'utf8');

const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'muhabbet-ui-'));
process.on('exit', () => fs.rmSync(tempDir, { recursive: true, force: true }));
const imported = new Map();
function importCopy(file) {
  if (!imported.has(file)) {
    const target = path.join(tempDir, file.replace(/\.js$/, '.mjs'));
    fs.copyFileSync(path.join(ui, file), target);
    imported.set(file, import(pathToFileURL(target).href));
  }
  return imported.get(file);
}

const tests = [];
const test = (name, fn) => tests.push({ name, fn });
test('call telemetry reads the active pair and ignores remote sound for speaking', async () => {
  const { readCallLevels } = await importCopy('call.js');
  const stats = new Map([
    ['transport', { type: 'transport', selectedCandidatePairId: 'pair' }],
    ['pair', { remoteCandidateId: 'remote' }],
    ['remote', { protocol: 'tcp' }],
    ['listener', { type: 'inbound-rtp', kind: 'audio', audioLevel: 1 }],
  ]);
  assert.deepEqual(readCallLevels(stats), { level: 0, protocol: 'tcp' });
  stats.set('mic', { type: 'media-source', kind: 'audio', audioLevel: 0.5 });
  assert.equal(readCallLevels(stats).level, 0.5);
});

// ---------- Page rules ----------
test('muting disables capture and deafening silences each player independently', async () => {
  const { applyCallAudio } = await importCopy('call.js');
  const track = { enabled: true };
  const players = [{ muted: false }, { muted: false }];
  const session = { stream: { getAudioTracks: () => [track] }, players, muted: true, deafened: false };
  applyCallAudio(session);
  assert.equal(track.enabled, false);
  assert.deepEqual(players.map(p => p.muted), [false, false]);
  Object.assign(session, { muted: false, deafened: true });
  applyCallAudio(session);
  assert.equal(track.enabled, true);
  assert.deepEqual(players.map(p => p.muted), [true, true]);
});
test('index.html has no inline script, no on…= attribute and only local src/href', () => {
  const html = read('index.html');
  assert.match(html, /<html lang="tr">/);
  for (const m of html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)) {
    assert.match(m[1], /\bsrc=/, 'every script has a src');
    assert.equal(m[2].trim(), '', 'no inline script body');
  }
  assert.doesNotMatch(html, /\son[a-z]+\s*=/i, 'no inline event attribute');
  const refs = [...html.matchAll(/\s(?:src|href)="([^"]*)"/gi)].map((m) => m[1]);
  assert.ok(refs.length >= 2, 'stylesheet and script are referenced');
  for (const ref of refs) {
    assert.doesNotMatch(ref, /^(?:[a-z][a-z\d+.-]*:|\/\/)/i, `local reference: ${ref}`);
    assert.ok(fs.existsSync(path.join(ui, ref)), `referenced file exists: ${ref}`);
  }
});

test('every $(\'#…\') id in main.js exists in index.html or is created by main.js', () => {
  const html = read('index.html');
  const main = read('main.js');
  const known = new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]));
  for (const m of main.matchAll(/\bid:\s*'([\w-]+)'/g)) known.add(m[1]);
  const used = new Set([...main.matchAll(/\$\(\s*['"`]#([\w-]+)/g)].map((m) => m[1]));
  assert.ok(used.size > 20, 'main.js looks up ids');
  const missing = [...used].filter((id) => !known.has(id));
  assert.deepEqual(missing, [], 'ids looked up but never defined');
});

test('call media is loaded by the app and negotiates with the server', () => {
  assert.match(read('main.js'), /from '\.\/call\.js'/);
  assert.match(read('call.js'), /RTCPeerConnection/);
  assert.match(read('call.js'), /callOffer/);
});

test('every ui module imports only local modules; text.js and session.js import nothing', () => {
  for (const file of fs.readdirSync(ui).filter((f) => f.endsWith('.js'))) {
    const src = read(file);
    for (const m of src.matchAll(/^\s*import\s[^'"]*['"]([^'"]+)['"]/gm)) {
      assert.match(m[1], /^\.\/[\w-]+\.js$/, `${file} imports ${m[1]}`);
      assert.ok(fs.existsSync(path.join(ui, m[1])), `${file}: ${m[1]} exists`);
    }
  }
  for (const file of ['text.js', 'session.js', 'updates.js']) assert.doesNotMatch(read(file), /^\s*import\b/m, `${file} imports nothing`);
});

test('the CSP allows upload images and media and no inline script', () => {
  const config = JSON.parse(fs.readFileSync(path.join(root, 'crates/desktop/tauri.conf.json'), 'utf8'));
  const csp = config.app.security.csp;
  const directives = Object.fromEntries(csp.split(';').map((d) => d.trim()).filter(Boolean).map((d) => { const [k, ...v] = d.split(/\s+/); return [k, v.join(' ')]; }));
  assert.equal(directives['img-src'], "'self' asset: http://asset.localhost data: blob: https: http://127.0.0.1:*");
  assert.equal(directives['media-src'], "'self' asset: http://asset.localhost blob: https: http://127.0.0.1:*");
  assert.ok(directives['script-src'], 'script-src is set');
  assert.doesNotMatch(directives['script-src'], /'unsafe-inline'/);
  assert.equal(directives['default-src'], "'self' asset: http://asset.localhost");
  assert.equal(directives['connect-src'], "'self' ipc: http://ipc.localhost http://127.0.0.1:* https: ws: wss:");
});

// The last z-index a rule whose selector list names exactly `selector` sets.
function zIndex(css, selector) {
  let z = null;
  for (const m of css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selectors = m[1].split(',').map((s) => s.trim());
    const v = /(?:^|;)\s*z-index\s*:\s*(-?\d+)/.exec(m[2]);
    if (selectors.includes(selector) && v) z = Number(v[1]);
  }
  assert.notEqual(z, null, `${selector} sets a z-index`);
  return z;
}

test('dialogs and menus stack above the splash and settings, toasts above dialogs', () => {
  const css = read('styles.css');
  const splash = zIndex(css, '.splash');
  const settings = zIndex(css, '.settings');
  const modal = zIndex(css, '.modal-back');
  const pop = zIndex(css, '.popover');
  const gate = zIndex(css, '.update-gate');
  assert.ok(gate > splash, `.update-gate (${gate}) above .splash (${splash})`);
  assert.ok(gate < modal, `.update-gate (${gate}) below .modal-back (${modal})`);
  // The server dialog opens from the splash's "Sunucuyu değiştir" (desktop).
  assert.ok(modal > splash, `.modal-back (${modal}) above .splash (${splash})`);
  assert.ok(modal > settings, `.modal-back (${modal}) above .settings (${settings})`);
  assert.ok(pop > modal, `.popover (${pop}) above .modal-back (${modal})`);
  assert.ok(zIndex(css, '.toasts') > pop, '.toasts above dialogs and menus');
});

test('main.js matches names with nameKey, never with a Turkish-locale lowercase', () => {
  assert.doesNotMatch(read('main.js'), /toLocaleLowerCase/);
});

// ---------- text.js ----------
test('plainText strips spoilers and markup', async () => {
  const { plainText } = await importCopy('text.js');
  assert.equal(plainText('a ||gizli|| **b**'), 'a ▮▮▮ b');
  assert.equal(plainText('`kod`  ve\n~~çizik~~'), 'kod ve çizik');
  assert.equal(plainText(null), '');
});

test('nameKey folds I, ı, i and İ as PROTOCOL says', async () => {
  const { nameKey } = await importCopy('text.js');
  assert.equal(nameKey('İrem'), 'irem');
  assert.equal(nameKey('IREM'), 'irem');
  assert.equal(nameKey('ırem'), 'irem');
  assert.equal(nameKey('AYŞE'), 'ayşe');
});

test('nameKey-based matching finds IREM2 for irem (suggestions, pickers, Ctrl+K)', async () => {
  const { nameKey } = await importCopy('text.js');
  assert.ok(nameKey('IREM2').startsWith(nameKey('irem')));
  assert.ok(nameKey('İrem').startsWith(nameKey('IR')));
  assert.ok(nameKey('Ekip IREM2').includes(nameKey('irem2')));
  // The Turkish locale would miss it: 'IREM2' → 'ırem2'.
  assert.ok(!'IREM2'.toLocaleLowerCase('tr').startsWith('irem'));
});

test('mentionsName follows the PROTOCOL mention rule', async () => {
  const { mentionsName } = await importCopy('text.js');
  assert.equal(mentionsName('@İrem selam', 'irem'), true);
  assert.equal(mentionsName('@ayşe, bak', 'Ayşe'), true);
  assert.equal(mentionsName('@ayşe2', 'ayşe'), false);
  assert.equal(mentionsName('mail@ayşe.com', 'ayşe'), false);
  assert.equal(mentionsName('selam @IREM', 'İrem'), true);
  assert.equal(mentionsName('selam\n@ayşe', 'ayşe'), true);
  assert.equal(mentionsName('@ayşenur', 'ayşe'), false);
  assert.equal(mentionsName('@ayşe2 ve @ayşe!', 'ayşe'), true);
  assert.equal(mentionsName('@ayşe', ''), false);
  assert.equal(mentionsName('ayşe', 'ayşe'), false);
});

// ---------- session.js ----------
test('session constants keep GhostChat\'s server settings', async () => {
  const s = await importCopy('session.js');
  assert.equal(s.DEFAULT_SERVER, 'https://ghost-cassper.duckdns.org');
  assert.equal(s.LEGACY_SERVER, 'https://185.158.151.179');
  assert.equal(s.LOCAL_SENTINEL, '__ghostchat_local__');
  assert.equal(s.SERVER_KEY, 'ghostchat.server');
});

test('normBase trims, drops trailing slashes and adds a scheme', async () => {
  const { normBase } = await importCopy('session.js');
  assert.equal(normBase(' https://a.example/// '), 'https://a.example');
  assert.equal(normBase('a.example:8080'), 'http://a.example:8080');
  assert.equal(normBase(''), '');
  assert.equal(normBase(null), '');
});

test('chooseServer applies GhostChat\'s rules', async () => {
  const { chooseServer, DEFAULT_SERVER, LOCAL_SENTINEL } = await importCopy('session.js');
  const local = 'http://127.0.0.1:41234';
  assert.equal(chooseServer(LOCAL_SENTINEL, local), local);
  assert.equal(chooseServer(null, local), DEFAULT_SERVER);
  assert.equal(chooseServer('', local), DEFAULT_SERVER);
  assert.equal(chooseServer('http://127.0.0.1:38241', local), DEFAULT_SERVER);
  assert.equal(chooseServer('http://localhost:3000', local), DEFAULT_SERVER);
  assert.equal(chooseServer('http://[::1]:3000', local), DEFAULT_SERVER);
  assert.equal(chooseServer('http://127.4.5.6', local), DEFAULT_SERVER);
  assert.equal(chooseServer('https://185.158.151.179/', local), DEFAULT_SERVER);
  assert.equal(chooseServer('https://185.158.151.179', local), DEFAULT_SERVER);
  assert.equal(chooseServer('https://x.trycloudflare.com/', local), 'https://x.trycloudflare.com');
  assert.equal(chooseServer('not a url', local), DEFAULT_SERVER);
});

test('serverKey is the SHA-256 hex of the normalized base', async () => {
  const { serverKey } = await importCopy('session.js');
  const expected = crypto.createHash('sha256').update('https://a.example').digest('hex');
  assert.equal(await serverKey('https://a.example'), expected);
  assert.equal(await serverKey('https://a.example/'), expected);
  assert.match(await serverKey('http://127.0.0.1:1'), /^[0-9a-f]{64}$/);
});

function fakeStorage() {
  const data = new Map();
  return { data, getItem: (k) => (data.has(k) ? data.get(k) : null), setItem: (k, v) => data.set(k, String(v)), removeItem: (k) => data.delete(k) };
}

test('the browser session store round-trips through storage', async () => {
  const { createSessionStore } = await importCopy('session.js');
  const storage = fakeStorage();
  const store = createSessionStore({ storage });
  const base = 'https://a.example';
  assert.deepEqual(await store.load(base), { token: '', recoveryKey: '' });
  await store.saveToken(base, 'tok');
  await store.saveKey(base, 'MUH1-1-abc');
  assert.deepEqual(await store.load(base), { token: 'tok', recoveryKey: 'MUH1-1-abc' });
  assert.ok(storage.data.has('muhabbet.session.' + base));
  assert.deepEqual(await store.load('https://b.example'), { token: '', recoveryKey: '' }, 'per server');
  await store.clearToken(base);
  assert.deepEqual(await store.load(base), { token: '', recoveryKey: 'MUH1-1-abc' });
  await store.clearKey(base);
  assert.deepEqual(await store.load(base), { token: '', recoveryKey: '' });
  storage.setItem('muhabbet.session.' + base, '{not json');
  assert.deepEqual(await store.load(base), { token: '', recoveryKey: '' }, 'broken storage reads as empty');
});

test('the Tauri session store uses the credential commands with {serverKey}', async () => {
  const { createSessionStore, serverKey } = await importCopy('session.js');
  const calls = [];
  const vault = new Map();
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    const kind = cmd.endsWith('_recovery') ? 'R' : 'S';
    if (cmd.startsWith('credential_get')) return vault.get(kind + args.serverKey) ?? null;
    if (cmd.startsWith('credential_set')) { vault.set(kind + args.serverKey, args.token); return null; }
    if (cmd.startsWith('credential_delete')) { vault.delete(kind + args.serverKey); return null; }
    throw new Error('unknown command ' + cmd);
  };
  const storage = fakeStorage();
  const store = createSessionStore({ invoke, storage });
  const base = 'https://a.example/';
  const key = await serverKey(base);
  assert.match(key, /^[0-9a-f]{64}$/);
  await store.saveToken(base, 'tok');
  await store.saveKey(base, 'MUH1-1-abc');
  assert.deepEqual(calls.slice(0, 2), [['credential_set', { serverKey: key, token: 'tok' }], ['credential_set_recovery', { serverKey: key, token: 'MUH1-1-abc' }]]);
  assert.deepEqual(await store.load(base), { token: 'tok', recoveryKey: 'MUH1-1-abc' });
  assert.deepEqual(calls.slice(2).map((c) => c[0]).sort(), ['credential_get', 'credential_get_recovery']);
  await store.clearToken(base);
  await store.clearKey(base);
  assert.deepEqual(calls.slice(4), [['credential_delete', { serverKey: key }], ['credential_delete_recovery', { serverKey: key }]]);
  assert.equal(storage.data.size, 0, 'nothing in localStorage on the Tauri path');
});

test('the local server choice keys its credentials by LOCAL_SENTINEL, not by the port', async () => {
  const { createSessionStore, serverKey, LOCAL_SENTINEL } = await importCopy('session.js');
  const calls = [];
  const invoke = async (cmd, args) => { calls.push([cmd, args]); return null; };
  let localBase = 'http://127.0.0.1:50001';
  const store = createSessionStore({ invoke, localBase: () => localBase });
  const sentinelKey = await serverKey(LOCAL_SENTINEL);
  await store.saveToken('http://127.0.0.1:50001', 'tok');
  localBase = 'http://127.0.0.1:61234';
  await store.saveToken('http://127.0.0.1:61234', 'tok');
  assert.deepEqual(calls.map((c) => c[1].serverKey), [sentinelKey, sentinelKey], 'two loopback ports give the same store key');
  calls.length = 0;
  await store.saveToken('https://a.example', 'tok');
  const remoteKey = await serverKey('https://a.example');
  assert.notEqual(remoteKey, sentinelKey);
  assert.deepEqual(calls.map((c) => c[1].serverKey), [remoteKey], 'a remote base keeps its own key');
  assert.match(fs.readFileSync(path.join(ui, 'main.js'), 'utf8'), /createSessionStore\(isTauri \? \{ invoke, localBase: \(\) => S\.localBase \}/, 'main.js passes the local base to the store');
});

test('the Tauri session store reports credential errors in Turkish', async () => {
  const { createSessionStore } = await importCopy('session.js');
  const invoke = async () => { throw 'Windows could not store the credential in Credential Manager.'; };
  const store = createSessionStore({ invoke });
  await assert.rejects(store.saveToken('https://a.example', 't'), { message: 'Hesap bilgisi kaydedilemedi.' });
  await assert.rejects(store.saveKey('https://a.example', 'k'), { message: 'Hesap bilgisi kaydedilemedi.' });
  await assert.rejects(store.load('https://a.example'), { message: 'Kayıtlı hesap bilgisi okunamadı.' });
  await assert.rejects(store.clearToken('https://a.example'), { message: 'Hesap bilgisi silinemedi.' });
});

// A scripted fake of main.js's api(): answers by path, records every call.
function fakeApi(routes) {
  const calls = [];
  const api = async (p, opts = {}) => {
    calls.push([p, opts]);
    const r = routes[p];
    if (!r) throw new Error('unexpected request ' + p);
    if (r === 'network') throw new TypeError('Failed to fetch');
    if (r.status) throw Object.assign(new Error(r.error || 'hata'), { status: r.status });
    return typeof r === 'function' ? r(opts) : r;
  };
  return { api, calls };
}
function fakeStore(initial = {}) {
  const s = { token: '', recoveryKey: '', ...initial };
  const log = [];
  return {
    log, s,
    load: async (base) => { log.push(['load', base]); return { token: s.token, recoveryKey: s.recoveryKey }; },
    saveToken: async (base, t) => { log.push(['saveToken', base, t]); s.token = t; },
    saveKey: async (base, k) => { log.push(['saveKey', base, k]); s.recoveryKey = k; },
    clearToken: async (base) => { log.push(['clearToken', base]); s.token = ''; },
    clearKey: async (base) => { log.push(['clearKey', base]); s.recoveryKey = ''; },
  };
}
const INFO = { name: 'Muhabbet', version: '6.0.0', inviteRequired: false, iceServers: [] };
const ME = { id: 7, name: 'ayşe' };
const base = 'https://a.example';

test('startSession: a 5.x server (404 on /api/info) is oldServer', async () => {
  const { startSession } = await importCopy('session.js');
  const { api } = fakeApi({ '/api/info': { status: 404 } });
  const store = fakeStore({ token: 't' });
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'oldServer');
  assert.equal(store.s.token, 't', 'token kept');
});

test('startSession: an unreachable server is offline', async () => {
  const { startSession } = await importCopy('session.js');
  for (const info of ['network', { status: 502 }, { status: 503 }]) {
    const { api } = fakeApi({ '/api/info': info });
    const store = fakeStore({ token: 't', recoveryKey: 'k' });
    const r = await startSession({ api, store, base });
    assert.equal(r.screen, 'offline');
    assert.deepEqual(store.s, { token: 't', recoveryKey: 'k' });
  }
});

test('startSession: a valid saved token opens the app', async () => {
  const { startSession } = await importCopy('session.js');
  const { api, calls } = fakeApi({ '/api/info': INFO, '/api/me': { user: ME } });
  const store = fakeStore({ token: 't', recoveryKey: 'k' });
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'app');
  assert.equal(r.token, 't');
  assert.deepEqual(r.user, ME);
  assert.deepEqual(r.info, INFO);
  assert.equal(calls[1][1].token, 't', '/api/me sends the token');
  assert.ok(!calls.some((c) => c[0] === '/api/recover'));
});

test('startSession: a network error on /api/me is offline and keeps the token', async () => {
  const { startSession } = await importCopy('session.js');
  const { api } = fakeApi({ '/api/info': INFO, '/api/me': 'network' });
  const store = fakeStore({ token: 't' });
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'offline');
  assert.equal(store.s.token, 't');
  assert.ok(!store.log.some((x) => x[0] === 'clearToken'));
});

test('startSession: a 401 on /api/me clears the token and goes on to the key', async () => {
  const { startSession } = await importCopy('session.js');
  const { api, calls } = fakeApi({ '/api/info': INFO, '/api/me': { status: 401 }, '/api/recover': { token: 'new', user: ME } });
  const store = fakeStore({ token: 'old', recoveryKey: 'MUH1-7-x' });
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'app');
  assert.equal(r.token, 'new');
  assert.deepEqual(r.user, ME);
  const recover = calls.find((c) => c[0] === '/api/recover');
  assert.equal(recover[1].method, 'POST');
  assert.deepEqual(recover[1].body, { key: 'MUH1-7-x' });
  assert.deepEqual(store.log.filter((x) => x[0] !== 'load'), [['clearToken', base], ['saveToken', base, 'new']]);
});

test('startSession: a 401 on /api/me with no key is login', async () => {
  const { startSession } = await importCopy('session.js');
  const { api } = fakeApi({ '/api/info': { ...INFO, inviteRequired: true }, '/api/me': { status: 401 } });
  const store = fakeStore({ token: 'old' });
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'login');
  assert.equal(r.info.inviteRequired, true);
  assert.equal(store.s.token, '');
});

test('startSession: a saved key logs in and saves the token', async () => {
  const { startSession } = await importCopy('session.js');
  const { api } = fakeApi({ '/api/info': INFO, '/api/recover': { token: 'new', user: ME } });
  const store = fakeStore({ recoveryKey: 'MUH1-7-x' });
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'app');
  assert.equal(store.s.token, 'new');
  assert.equal(r.recoveryKey, 'MUH1-7-x');
});

test('startSession: a refused key (401) is cleared and shows login', async () => {
  const { startSession } = await importCopy('session.js');
  const { api } = fakeApi({ '/api/info': INFO, '/api/recover': { status: 401, error: 'Anahtar geçersiz.' } });
  const store = fakeStore({ recoveryKey: 'MUH1-7-x' });
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'login');
  assert.equal(store.s.recoveryKey, '');
  assert.equal(r.recoveryKey, '');
});

test('startSession: a 429 or a network error on the key shows login with the message and keeps the key', async () => {
  const { startSession } = await importCopy('session.js');
  const cases = [[{ status: 429, error: 'Çok fazla deneme. Biraz sonra tekrar dene.' }, 'Çok fazla deneme. Biraz sonra tekrar dene.'], ['network', 'Sunucuya ulaşılamadı. Biraz sonra tekrar dene.']];
  for (const [answer, message] of cases) {
    const { api } = fakeApi({ '/api/info': INFO, '/api/recover': answer });
    const store = fakeStore({ recoveryKey: 'MUH1-7-x' });
    const r = await startSession({ api, store, base });
    assert.equal(r.screen, 'login');
    assert.equal(r.message, message);
    assert.equal(store.s.recoveryKey, 'MUH1-7-x');
    assert.equal(r.recoveryKey, 'MUH1-7-x', 'login offers the saved account');
    assert.ok(!store.log.some((x) => x[0] === 'clearKey'));
  }
});

test('startSession: nothing saved is login', async () => {
  const { startSession } = await importCopy('session.js');
  const { api, calls } = fakeApi({ '/api/info': INFO });
  const r = await startSession({ api, store: fakeStore(), base });
  assert.equal(r.screen, 'login');
  assert.equal(r.message, undefined);
  assert.equal(calls.length, 1);
});

test('startSession: an unreadable credential store is login with a Turkish message', async () => {
  const { startSession } = await importCopy('session.js');
  const { api } = fakeApi({ '/api/info': INFO });
  const store = { ...fakeStore(), load: async () => { throw new Error('Kayıtlı hesap bilgisi okunamadı.'); } };
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'login');
  assert.equal(r.message, 'Kayıtlı hesap bilgisi okunamadı.');
});

test('startSession: a token that cannot be saved still opens the app, with a message', async () => {
  const { startSession } = await importCopy('session.js');
  const { api } = fakeApi({ '/api/info': INFO, '/api/recover': { token: 'new', user: ME } });
  const store = { ...fakeStore({ recoveryKey: 'k' }), saveToken: async () => { throw new Error('Hesap bilgisi kaydedilemedi.'); } };
  const r = await startSession({ api, store, base });
  assert.equal(r.screen, 'app');
  assert.equal(r.token, 'new');
  assert.equal(r.message, 'Hesap bilgisi kaydedilemedi.');
});

test('mergeUsers adds and replaces by id', async () => {
  const { mergeUsers } = await importCopy('session.js');
  const map = new Map([[1, { id: 1, name: 'a', status: 'online' }], [2, { id: 2, name: 'b' }]]);
  const out = mergeUsers(map, [{ id: 1, name: 'a', status: 'offline' }, { id: 3, name: 'c' }]);
  assert.equal(out, map);
  assert.deepEqual([...map.keys()].sort(), [1, 2, 3]);
  assert.equal(map.get(1).status, 'offline');
  assert.equal(map.get(2).name, 'b');
  mergeUsers(map, undefined);
  mergeUsers(map, [null]);
  assert.equal(map.size, 3);
});

// ---------- updates.js ----------
test('call slots keep camera and screen with their publisher across seat reuse', async () => {
  const { remoteSource } = await importCopy('call.js');
  const me = { userId: 11, seat: 1 };
  const publisher = { userId: 22, seat: 2, camera: true, screen: true };
  assert.deepEqual(remoteSource([me, publisher], 11, '7'), { userId: 22, source: 'camera' });
  assert.deepEqual(remoteSource([me, publisher], 11, '8'), { userId: 22, source: 'screen' });
  assert.equal(remoteSource([me, { ...publisher, screen: false }], 11, '8'), null);
  assert.equal(remoteSource([me], 11, '8'), null);
  assert.deepEqual(remoteSource([me, { ...publisher, userId: 42 }], 11, '8'), { userId: 42, source: 'screen' });
});

test('updateChannel is beta only when ghostchat.update.beta is "true"', async () => {
  const { updateChannel } = await importCopy('updates.js');
  const storage = fakeStorage();
  assert.equal(updateChannel(storage), 'stable', 'missing value');
  storage.setItem('ghostchat.update.beta', 'true');
  assert.equal(updateChannel(storage), 'beta');
  storage.setItem('ghostchat.update.beta', 'false');
  assert.equal(updateChannel(storage), 'stable');
  storage.setItem('ghostchat.update.beta', 'TRUE');
  assert.equal(updateChannel(storage), 'stable', 'only the exact string');
  assert.equal(updateChannel({ getItem() { throw new Error('blocked'); } }), 'stable', 'unreadable storage');
  assert.equal(updateChannel(null), 'stable');
});

test('gateAction installs only for {configured: true, available: true}', async () => {
  const { gateAction } = await importCopy('updates.js');
  assert.equal(gateAction({ configured: true, available: true, version: '6.0.1' }), 'install');
  assert.equal(gateAction({ configured: true, available: true }), 'install');
  assert.equal(gateAction({ available: false }), 'continue');
  assert.equal(gateAction({ configured: true, available: false }), 'continue');
  assert.equal(gateAction({ configured: false, available: true }), 'continue');
  assert.equal(gateAction({ available: true }), 'continue');
  assert.equal(gateAction(new Error('network')), 'continue');
  assert.equal(gateAction('Invalid update feed URL'), 'continue');
  assert.equal(gateAction(null), 'continue');
  assert.equal(gateAction(undefined), 'continue');
});

test('updateErrorText maps shell and updater errors to Turkish', async () => {
  const { updateErrorText } = await importCopy('updates.js');
  assert.equal(updateErrorText('Daha yeni bir sürüm yayımlandı. Güncellemeleri yeniden denetle.'), 'Daha yeni bir sürüm yayımlandı. Güncellemeleri yeniden denetle.');
  assert.equal(updateErrorText('Şu an yüklenecek bir güncelleme yok.'), 'Şu an yüklenecek bir güncelleme yok.');
  assert.equal(updateErrorText('error sending request for url (https://x)'), 'Güncelleme yapılamadı. İnternet bağlantını denetleyip tekrar dene.');
  assert.equal(updateErrorText(new Error('boom')), 'Güncelleme yapılamadı. İnternet bağlantını denetleyip tekrar dene.');
  assert.equal(updateErrorText(undefined), 'Güncelleme yapılamadı. İnternet bağlantını denetleyip tekrar dene.');
});

test('the settings and update code only looks up ids index.html defines, in Turkish, desktop-only parts gated', () => {
  const html = read('index.html');
  const main = read('main.js');
  for (const id of ['update-gate', 'update-gate-title', 'update-gate-text', 'update-gate-bar', 'update-gate-retry', 'update-banner']) {
    assert.ok(html.includes(`id="${id}"`), `index.html defines #${id}`);
    assert.ok(main.includes(`#${id}`), `main.js uses #${id}`);
  }
  for (const text of ['Güncelleme gerekli', 'indiriliyor…', 'Tekrar dene', 'Güncellemeler denetlenemedi. İnternete bağlanınca tekrar dene.', 'Yeni sürüm hazır: ', 'Şimdi güncelle',
    'Sunucu adresi', 'Hesabım', 'Başka bilgisayarda aç', 'Kopyala', 'Yeni anahtar oluştur', 'Güncellemeler', 'Denetle', 'Beta güncellemeleri', 'Başlangıçta aç', 'Çıkış']) {
    assert.ok(main.includes(text) || html.includes(text), `text present: ${text}`);
  }
  for (const call of ['check_for_update', 'install_update', 'get_start_at_login', 'set_start_at_login', 'ghostchat:update-progress', '/api/me/recovery-key', '/api/logout']) assert.ok(main.includes(call), `main.js uses ${call}`);
  assert.doesNotMatch(main, /innerHTML|insertAdjacentHTML|outerHTML/);
  assert.match(main, /import \{[^}]*updateChannel[^}]*gateAction[^}]*\} from '\.\/updates\.js'|import \{[^}]*gateAction[^}]*updateChannel[^}]*\} from '\.\/updates\.js'/);
  // the mandatory gate runs before the session starts, only on the desktop
  assert.match(main, /if \(isTauri\) await updateGate\(\);\s*\n\s*boot\(\);/);
});

test('the recovery key field is masked by default with a Göster toggle; the start-up check is time-limited', () => {
  const main = read('main.js');
  const account = main.slice(main.indexOf('account: () => {'), main.indexOf('updates: () => {'));
  assert.match(account, /const keyInput = h\('input', \{ type: 'password'/, 'masked by default');
  assert.ok(account.includes("'Göster'"), 'Göster toggle');
  assert.match(account, /writeText\(S\.recoveryKey\)/, 'Kopyala copies the real key');
  assert.match(main, /const UPDATE_CHECK_TIMEOUT_MS = \d+;/);
  const gate = main.slice(main.indexOf('async function updateGate'));
  assert.match(gate, /Promise\.race\(\[invoke\('check_for_update'/);
  assert.doesNotMatch(gate.slice(0, gate.indexOf('runInstall')), /race\(\[invoke\('install_update'/);
  assert.match(main, /return \{ ok: true, text:/);
});

(async () => {
  let failed = 0;
  for (const t of tests) {
    try { await t.fn(); console.log('ok   ' + t.name); }
    catch (err) { failed++; console.error('FAIL ' + t.name + '\n     ' + (err && err.message)); }
  }
  console.log(`${tests.length - failed}/${tests.length} passed`);
  if (failed) process.exit(1);
})();
