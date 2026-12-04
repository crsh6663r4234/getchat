// Muhabbet — ana uygulama
import { $, $$, h, fill, store, icon, toast, modal, confirmBox, popover, closePopover, menu,
  fmtTime, fmtDay, fmtStamp, fmtSize, fmtDuration, sameDay, initials, STATUS_LABEL } from './ui.js';
import { sounds, setSoundsEnabled, startRing, stopRing } from './sounds.js';
import { createCallMedia } from './call.js';
import { openEmojiPicker, QUICK } from './emoji.js';
import { renderMarkdown, isJumbo } from './markdown.js';
import { plainText, nameKey, mentionsName } from './text.js';
import { BETA_KEY, updateChannel, gateAction, updateErrorText } from './updates.js';
import { LOCAL_SENTINEL, SERVER_KEY, chooseServer, createSessionStore, startSession, mergeUsers } from './session.js';

const isTauri = !!window.__TAURI__;
const invoke = window.__TAURI__?.core?.invoke;
const COLORS = ['#e8590c', '#2f9e44', '#1971c2', '#c2255c', '#7048e8', '#0c8599', '#e67700', '#5c940d'];
const PREFS_KEY = 'muhabbet.prefs';
const MAX_UPLOAD = 100 * 1024 * 1024;
const sessions = createSessionStore(isTauri ? { invoke, localBase: () => S.localBase } : { storage: localStorage });

// ================= Durum =================
const S = {
  base: '', localBase: '', token: '', recoveryKey: '', info: null, me: null,
  users: new Map(), friends: new Map(), convos: new Map(),
  view: 'friends', convoId: null, friendTab: 'online',
  messages: new Map(), hasMore: new Map(), loadingOlder: false, detached: new Set(),
  typing: new Map(), pending: [], replyTo: null, editingId: null,
  ws: null, retry: 0, retryTimer: 0, after4001: false, lastTypingSent: 0, keyTip: false,
  newSepFor: new Map(), lastReadSent: new Map(),
  prefs: Object.assign({ sounds: true, notify: isTauri, sidePanel: true }, store.get(PREFS_KEY, {})),
};
const savePrefs = () => store.set(PREFS_KEY, S.prefs);
setSoundsEnabled(S.prefs.sounds);

const abs = (u) => (u && u.startsWith('/') ? S.base + u : u);
const user = (id) => S.users.get(id) || { id, name: 'Bilinmeyen', color: '#555', status: 'offline', about: '', customStatus: '' };
const findUserByName = (n) => { const k = nameKey(n); return [...S.users.values()].find((u) => nameKey(u.name) === k); };
const isFriend = (id) => S.friends.get(id)?.relation === 'friend';
const send = (msg) => { if (S.ws?.readyState === 1) S.ws.send(JSON.stringify(msg)); };
const capturePrompts = {
  microphone: ['Mikrofonu aç', 'Sesin görüşmedekilere iletilecek. Vazgeçersen dinleyici olarak katılırsın.'],
  camera: ['Kamerayı aç', 'Kamera görüntün görüşmedekilere iletilecek.'],
  screen: ['Ekran paylaş', 'Seçeceğin ekran veya pencere görüşmedekilere gösterilecek.'],
};
async function authorizeCapture(source) {
  const [title, description] = capturePrompts[source];
  if (!await confirmBox(title, description, title, 'primary')) return false;
  if (isTauri) await invoke('authorize_capture', { source });
  return true;
}
const callMedia = createCallMedia(send, toast, id => user(id).name, authorizeCapture);
function openExternal(url) {
  if (isTauri && window.__TAURI__.opener) window.__TAURI__.opener.openUrl(url).catch(() => window.open(url, '_blank'));
  else window.open(url, '_blank', 'noopener');
}
const mdCtx = () => ({ meId: S.me?.id, findUser: findUserByName, openLink: openExternal, openProfile: (id, el) => showMiniProfile(id, el) });

// ================= Ortak çizimler =================
function avatarEl(u, size = 40) {
  const el = h('div', { class: 'avatar', style: `width:${size}px;height:${size}px;font-size:${Math.round(size * 0.42)}px;background:${u?.color || '#555'}` });
  if (u?.avatar) el.append(h('img', { src: abs(u.avatar), alt: '', draggable: 'false' }));
  else el.append(initials(u?.name));
  return el;
}
function av(u, size = 40, { status = true, ring = 'var(--bg-1)', speaking = false } = {}) {
  const wrap = h('div', { class: 'av' + (speaking ? ' speaking' : ''), style: `width:${size}px;height:${size}px`, 'data-uid': u.id });
  wrap.append(avatarEl(u, size));
  if (status) {
    const st = u.status || 'offline';
    const d = Math.max(10, Math.round(size * 0.32));
    wrap.append(h('span', { class: 'dot ' + st, style: `width:${d}px;height:${d}px;border-color:${ring};border-width:${size > 60 ? 5 : 3}px`, 'data-tip': STATUS_LABEL[st] }));
  }
  return wrap;
}
function statusIco(st) { return h('span', { class: 'dot status-ico ' + st, style: 'position:relative;right:0;bottom:0;border-width:2px;border-color:var(--bg-0)' }); }

function convoTitle(c) {
  if (!c) return '';
  if (c.kind === 'dm') return user(c.members.find((x) => x !== S.me.id)).name;
  if (c.name) return c.name;
  const names = c.members.filter((x) => x !== S.me.id).map((x) => user(x).name);
  return names.length ? names.join(', ') : 'Boş grup';
}
const dmOther = (c) => (c?.kind === 'dm' ? user(c.members.find((x) => x !== S.me.id)) : null);
function convoAvatar(c, size = 32) {
  if (c.kind === 'dm') return av(dmOther(c), size);
  if (c.icon) return h('div', { class: 'av', style: `width:${size}px;height:${size}px` }, h('div', { class: 'avatar', style: `width:${size}px;height:${size}px` }, h('img', { src: abs(c.icon), alt: '' })));
  const hue = (c.id * 67) % 360;
  return h('div', { class: 'av', style: `width:${size}px;height:${size}px` }, h('div', { class: 'avatar', style: `width:${size}px;height:${size}px;background:hsl(${hue} 45% 42%)` }, icon('group', Math.round(size * 0.6))));
}
function customOrStatus(u) { return u.customStatus || (u.status && u.status !== 'offline' ? STATUS_LABEL[u.status] : 'Çevrimdışı'); }

// ================= Ağ =================
// Başarıda yanıtı döner; HTTP hatasında `status` taşıyan bir Error, ağ hatasında
// `status`suz bir hata atar (session.js'teki startSession buna göre karar verir).
async function api(path, { method = 'GET', body, token } = {}) {
  const headers = {};
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = 'Bearer ' + token;
  const res = await fetch(S.base + path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  let data = {};
  try { data = await res.json(); } catch {}
  if (!res.ok) throw Object.assign(new Error(data.error || 'Bir hata oluştu.'), { status: res.status });
  return data;
}
const UNREACHABLE = 'Sunucuya ulaşılamadı. Biraz sonra tekrar dene.';
const errorText = (err) => (err?.status ? err.message : UNREACHABLE);
function uploadFile(file, onProgress) {
  return new Promise((resolve, reject) => {
    if (file.size > MAX_UPLOAD) return reject(new Error('Dosya çok büyük (en fazla 100 MB).'));
    const xhr = new XMLHttpRequest();
    xhr.open('POST', S.base + '/api/upload');
    xhr.setRequestHeader('Authorization', 'Bearer ' + S.token);
    xhr.setRequestHeader('X-File-Name', encodeURIComponent(file.name || 'dosya'));
    xhr.upload.onprogress = (e) => e.lengthComputable && onProgress?.(e.loaded / e.total);
    xhr.onload = () => { let d = {}; try { d = JSON.parse(xhr.responseText); } catch {} xhr.status === 200 ? resolve(d) : reject(new Error(d.error || 'Yükleme başarısız.')); };
    xhr.onerror = () => reject(new Error('Yükleme başarısız.'));
    xhr.send(file);
  });
}

// Belirteç asla adrese yazılmaz (vekil sunucular adresleri kaydeder): ilk çerçevede gider.
function connect() {
  clearTimeout(S.retryTimer);
  const ws = new WebSocket(S.base.replace(/^http/i, 'ws') + '/ws');
  S.ws = ws;
  ws.onmessage = (e) => { let ev; try { ev = JSON.parse(e.data); } catch { return; } try { onEvent(ev); } catch (err) { console.error(err); } };
  // S.retry sıfırlanması init'te: açılıp hemen kapanan bağlantılar da beklemeyi büyütsün.
  ws.onopen = () => { ws.send(JSON.stringify({ type: 'auth', token: S.token })); };
  ws.onclose = (e) => {
    if (S.ws !== ws) return;
    callMedia.close();
    for (const convoId of callRings.keys()) dismissCallRing(convoId);
    S.ws = null;
    // 4001: sunucu belirteci tanımadı. startSession /api/me'ye sorar; oturumu
    // yalnızca 401'de kapatır, kayıtlı anahtar varsa onunla yeniden girer.
    if (e.code === 4001) { S.after4001 = true; boot(); return; }
    splash(true, S.retry ? 'Yeniden bağlanılıyor…' : 'Bağlantı koptu, yeniden bağlanılıyor…');
    const wait = backoff();
    S.retryTimer = setTimeout(() => { if (!S.ws && S.token) connect(); }, wait);
  };
}
const backoff = () => Math.min(15000, 800 * 2 ** S.retry++);
function closeSocket() {
  callMedia.close();
  for (const convoId of callRings.keys()) dismissCallRing(convoId);
  const ws = S.ws; S.ws = null;
  try { ws?.close(); } catch {}
}
function splash(show, text) {
  if (text) $('#splash-text').textContent = text;
  $('#splash').classList.toggle('gone', !show);
}

// ================= Sunucu olayları =================
function onEvent(ev) {
  switch (ev.type) {
    case 'init': return onInit(ev);
    case 'history': return onHistory(ev);
    case 'message': return onMessage(ev.message);
    case 'messageUpdated': return onMessageUpdated(ev.message);
    case 'messageDeleted': return onMessageDeleted(ev);
    case 'pins': return showPins(ev);
    case 'typing': {
      if (!S.typing.has(ev.convoId)) S.typing.set(ev.convoId, new Map());
      const map = S.typing.get(ev.convoId);
      clearTimeout(map.get(ev.userId));
      map.set(ev.userId, setTimeout(() => clearTyping(ev.convoId, ev.userId), 8000));
      if (ev.convoId === S.convoId) renderTyping();
      renderConvoList();
      return;
    }
    case 'userUpdated': {
      const old = S.users.get(ev.user.id);
      mergeUsers(S.users, [ev.user]);
      if (ev.user.id === S.me.id) { S.me = { ...S.me, ...ev.user }; renderMe(); }
      if (old && old.status !== ev.user.status && !old.avatar === !ev.user.avatar && old.color === ev.user.color && old.name === ev.user.name) {
        // yalnızca durum değişti: hafif güncelle
        for (const d of $$(`.av[data-uid="${ev.user.id}"] .dot`)) { d.className = 'dot ' + ev.user.status; d.dataset.tip = STATUS_LABEL[ev.user.status]; }
        renderConvoList(); if (S.view === 'friends') renderFriends(); else renderSidePanel(); renderTopbar();
      } else rerenderAll();
      return;
    }
    case 'friendUpdate': {
      if (ev.user) mergeUsers(S.users, [ev.user]);
      const prev = S.friends.get(ev.userId)?.relation;
      if (ev.relation) S.friends.set(ev.userId, { relation: ev.relation, since: Date.now() });
      else S.friends.delete(ev.userId);
      if (ev.relation === 'incoming' && prev !== 'incoming') { if (S.me.status !== 'dnd') sounds.friend(); toast(`${user(ev.userId).name} sana arkadaşlık isteği gönderdi.`, 'info'); }
      if (ev.relation === 'friend' && prev === 'outgoing') { sounds.friend(); toast(`${user(ev.userId).name} arkadaşlık isteğini kabul etti!`, 'ok'); }
      renderConvoList(); renderFriends(); if (S.view === 'convo') { renderTopbar(); renderSidePanel(); renderComposerState(); }
      return;
    }
    case 'friendResult': return onFriendResult(ev);
    case 'convoUpdated': {
      // Üye nesneleri burada gelir (arkadaş olmayan grup üyelerinin adları dahil).
      mergeUsers(S.users, ev.users);
      const prev = S.convos.get(ev.convo.id);
      S.convos.set(ev.convo.id, ev.convo);
      if (ev.open) openConvo(ev.convo.id);
      else {
        renderConvoList();
        if (ev.convo.id === S.convoId && S.view === 'convo') {
          renderTopbar(); renderSidePanel(); renderComposerState();
          if (prev && prev.members.join() !== ev.convo.members.join() && !S.editingId) renderMessages({});
        }
      }
      updateTitle();
      return;
    }
    case 'convoRemoved': {
      void callMedia.update(ev.convoId, null, S.me.id, 0);
      dismissCallRing(ev.convoId);
      S.convos.delete(ev.convoId);
      if (S.convoId === ev.convoId) showFriends();
      renderConvoList();
      return;
    }
    case 'callUpdated': {
      const convo = S.convos.get(ev.convoId);
      const previous = convo?.call;
      if (convo) convo.call = ev.call;
      void callMedia.update(ev.convoId, ev.call, S.me.id, convo?.kind === 'group' ? 10 : 2);
      if (!ev.call) dismissCallRing(ev.convoId);
      if (S.convoId === ev.convoId && !refreshSpeaking(previous, ev.call)) renderTopbar();
      return;
    }
    case 'callRing': return showCallRing(ev);
    case 'callAnswer': return callMedia.answer(ev);
    case 'callSubscriptionOffer':
    case 'callSubscriptionFailed':
    case 'callSubscriptionReady': return callMedia.subscription(ev);
    case 'callRingDismissed': return dismissCallRing(ev.convoId, ev.callId);
    case 'error': toast(ev.message); return;
  }
}

function onInit(ev) {
  for (const convoId of callRings.keys()) dismissCallRing(convoId);
  const firstTime = !S.me;
  S.me = ev.me;
  S.users = mergeUsers(new Map(), ev.users);
  mergeUsers(S.users, [ev.me]);
  S.friends = new Map(ev.friends.map((f) => [f.userId, f]));
  S.convos = new Map(ev.convos.map((c) => [c.id, c]));
  S.messages.clear(); S.hasMore.clear(); S.detached.clear(); S.lastReadSent.clear();
  S.retry = 0; S.after4001 = false; // sunucu oturumu kabul etti
  $('#login').classList.add('hidden');
  $('#app').classList.remove('hidden');
  splash(false);
  renderMe(); renderMeButtons(); renderConvoList();
  if (S.view === 'convo' && S.convos.has(S.convoId)) openConvo(S.convoId);
  else showFriends(firstTime ? (S.friends.size ? 'online' : 'add') : S.friendTab);
  updateTitle();
  if (S.keyTip) { S.keyTip = false; showKeyTip(); }
}
function showKeyTip() {
  $('#key-tip')?.remove();
  const tip = h('div', { class: 'key-tip', id: 'key-tip', role: 'status' },
    h('span', {}, 'Anahtarın Ayarlar → Hesabım\'da. Başka bilgisayarda açmak için lazım.'),
    h('button', { class: 'icon-btn small', type: 'button', 'aria-label': 'Kapat', onclick: () => tip.remove() }, icon('x', 16)));
  document.body.append(tip);
}

// ================= Kenar çubuğu =================
function renderMe() {
  const me = S.me; if (!me) return;
  fill($('#me-panel'), av(me, 32, { ring: '#13161a' }),
    h('div', { class: 'who' }, h('b', {}, me.name), h('small', {}, me.customStatus || STATUS_LABEL[me.status] || 'Çevrimiçi')));
}
function renderMeButtons() {
  fill($('#btn-settings'), icon('gear', 20));
}
function visibleConvos() {
  return [...S.convos.values()].filter((c) => !c.hidden || c.id === S.convoId).sort((a, b) => b.lastActivity - a.lastActivity);
}
function renderConvoList() {
  const ul = $('#convo-list');
  const incoming = [...S.friends.values()].filter((f) => f.relation === 'incoming').length;
  const fb = $('#friends-badge'); fb.textContent = incoming; fb.classList.toggle('hidden', !incoming);
  $('#nav-friends').classList.toggle('active', S.view === 'friends');
  const list = visibleConvos();
  if (!list.length) { fill(ul, h('li', { class: 'empty-state', style: 'padding:24px 8px;font-size:13px' }, 'Henüz özel mesajın yok. Bir arkadaşına mesaj göndererek başla!')); return; }
  fill(ul, list.map((c) => {
    const o = dmOther(c);
    const typing = S.typing.get(c.id)?.size;
    const unread = c.id !== S.convoId || S.view !== 'convo' ? c.unread : 0;
    const sub = c.kind === 'group' ? `${c.members.length} üye` : (typing ? 'yazıyor…' : (o.customStatus || ''));
    return h('li', { class: 'convo-item' + (c.id === S.convoId && S.view === 'convo' ? ' active' : '') + (unread ? ' unread' : ''), onclick: () => openConvo(c.id), oncontextmenu: (e) => { e.preventDefault(); convoMenu(c, e.currentTarget); } },
      convoAvatar(c, 32),
      h('div', { class: 'ci-text' }, h('span', { class: 'ci-name' }, convoTitle(c)), sub ? h('span', { class: 'ci-sub' }, sub) : null),
      unread ? h('span', { class: 'badge' }, unread > 99 ? '99+' : unread) : null,
      h('button', { class: 'icon-btn small ci-close', type: 'button', 'aria-label': 'Kapat', onclick: (e) => { e.stopPropagation(); closeConvo(c); } }, icon('x', 16)));
  }));
}
function closeConvo(c) {
  send({ type: 'closeConvo', convoId: c.id });
  c.hidden = true;
  if (S.convoId === c.id) showFriends();
  renderConvoList();
}
function convoMenu(c, anchor) {
  const o = dmOther(c);
  menu(anchor, [
    { label: 'Okundu olarak işaretle', onClick: () => send({ type: 'read', convoId: c.id, messageId: c.lastMessageId }) },
    o ? { label: 'Profil', onClick: () => showMiniProfile(o.id, anchor) } : null,
    '-',
    c.kind === 'group' ? { label: 'Gruptan ayrıl', danger: true, onClick: () => leaveGroup(c) } : { label: 'Sohbeti kapat', onClick: () => closeConvo(c) },
  ], { place: 'right', align: 'start' });
}
function updateTitle() {
  const n = [...S.convos.values()].reduce((a, c) => a + (c.unread || 0), 0) + [...S.friends.values()].filter((f) => f.relation === 'incoming').length;
  document.title = n ? `(${n}) Muhabbet` : 'Muhabbet';
}

// ================= Arkadaşlar =================
function showFriends(tab) {
  if (tab) S.friendTab = tab;
  S.view = 'friends'; S.convoId = null;
  $('#friends-view').classList.remove('hidden');
  $('#convo-view').classList.add('hidden');
  renderFriends(); renderConvoList();
}
function renderFriends() {
  if (S.view !== 'friends') return;
  for (const b of $$('#friend-tabs button')) b.classList.toggle('active', b.dataset.tab === S.friendTab);
  const incoming = [...S.friends.values()].filter((f) => f.relation === 'incoming').length;
  const pb = $('#pending-badge'); pb.textContent = incoming; pb.classList.toggle('hidden', !incoming);
  const box = $('#friends-content');
  const all = [...S.friends.entries()].map(([id, f]) => ({ u: user(id), ...f })).sort((a, b) => a.u.name.localeCompare(b.u.name, 'tr'));
  const row = (x, i, actions) => h('div', { class: 'friend-row', style: `animation-delay:${Math.min(i, 12) * 25}ms`, onclick: () => x.relation === 'friend' && openDmWith(x.u.id) },
    av(x.u, 36, { ring: 'var(--bg-2)' }),
    h('div', { class: 'fr-text' }, h('b', {}, x.u.name), h('small', {}, x.relation === 'incoming' ? 'Gelen arkadaşlık isteği' : x.relation === 'outgoing' ? 'Giden arkadaşlık isteği' : customOrStatus(x.u))),
    h('div', { class: 'fr-actions' }, actions));
  const friendActions = (x) => [
    h('button', { class: 'round-btn', type: 'button', 'data-tip': 'Mesaj', onclick: (e) => { e.stopPropagation(); openDmWith(x.u.id); } }, icon('chat', 20)),
    h('button', { class: 'round-btn', type: 'button', 'data-tip': 'Diğer', onclick: (e) => { e.stopPropagation(); friendMenu(x.u, e.currentTarget); } }, icon('more', 20)),
  ];
  if (S.friendTab === 'add') {
    // İsteğin sonucu (friendResult) friendUpdate'ten önce gelebilir: açık formu yeniden kurma.
    if (box.querySelector('.add-friend')) { renderActiveNow(); return; }
    const input = h('input', { type: 'text', placeholder: 'Kullanıcı adını yazarak arkadaş ekleyebilirsin.', maxlength: 24 });
    const btn = h('button', { class: 'btn primary small', type: 'submit', disabled: true }, 'Arkadaşlık isteği gönder');
    const result = h('p', { class: 'result', id: 'add-result' });
    const form = h('form', { onsubmit: (e) => { e.preventDefault(); if (input.value.trim()) { btn.disabled = true; send({ type: 'friendRequest', name: input.value.trim() }); } } }, input, btn);
    input.addEventListener('input', () => { btn.disabled = !input.value.trim(); form.className = ''; result.textContent = ''; });
    fill(box, h('div', { class: 'add-friend' }, h('h3', {}, 'Arkadaş ekle'), h('p', {}, 'Arkadaşını Muhabbet kullanıcı adıyla ekleyebilirsin.'), form, result),
      h('div', { class: 'empty-state' }, h('div', { class: 'art' }, '🦊'), h('div', {}, 'Arkadaşın Muhabbet\'e kayıtlı değilse sunucu adresini ve davet kodunu ona gönder.')));
    setTimeout(() => input.focus(), 20);
  } else {
    let list, title, empty;
    if (S.friendTab === 'online') { list = all.filter((x) => x.relation === 'friend' && x.u.status !== 'offline'); title = `Çevrimiçi — ${list.length}`; empty = ['🌙', 'Şu an kimse çevrimiçi değil. Biraz bekle, gelirler!']; }
    else if (S.friendTab === 'all') { list = all.filter((x) => x.relation === 'friend'); title = `Tüm arkadaşlar — ${list.length}`; empty = ['🐢', 'Henüz arkadaşın yok. "Arkadaş ekle" ile başla!']; }
    else { list = all.filter((x) => x.relation !== 'friend'); title = `Bekleyen — ${list.length}`; empty = ['📭', 'Bekleyen arkadaşlık isteği yok.']; }
    if (!list.length) fill(box, h('div', { class: 'empty-state' }, h('div', { class: 'art' }, empty[0]), h('div', {}, empty[1])));
    else fill(box, h('div', { class: 'list-title' }, title), list.map((x, i) => row(x, i,
      x.relation === 'incoming' ? [
        h('button', { class: 'round-btn ok', type: 'button', 'data-tip': 'Kabul et', onclick: (e) => { e.stopPropagation(); send({ type: 'friendRespond', userId: x.u.id, accept: true }); } }, icon('check', 20)),
        h('button', { class: 'round-btn no', type: 'button', 'data-tip': 'Reddet', onclick: (e) => { e.stopPropagation(); send({ type: 'friendRespond', userId: x.u.id, accept: false }); } }, icon('x', 20)),
      ] : x.relation === 'outgoing' ? [
        h('button', { class: 'round-btn no', type: 'button', 'data-tip': 'İptal et', onclick: (e) => { e.stopPropagation(); send({ type: 'friendRespond', userId: x.u.id, accept: false }); } }, icon('x', 20)),
      ] : friendActions(x))));
  }
  renderActiveNow();
}
function renderActiveNow() {
  const box = $('#active-now');
  const cards = [];
  for (const [id, f] of S.friends) {
    const u = user(id);
    if (f.relation === 'friend' && u.status !== 'offline' && u.customStatus) cards.push(h('div', { class: 'active-card', onclick: () => openDmWith(id) }, av(u, 40),
      h('div', {}, h('b', {}, u.name), h('small', { style: 'color:var(--text-2)' }, u.customStatus))));
  }
  fill(box, h('h3', {}, 'Şu an aktif'), cards.length ? cards : h('div', { class: 'empty-state', style: 'padding:30px 10px' },
    h('b', { style: 'color:var(--text)' }, 'Şimdilik sessiz…'), h('p', { style: 'font-size:14px' }, 'Bir arkadaşın durum yazısı koyduğunda burada görünecek.')));
}
function onFriendResult(ev) {
  const r = $('#add-result'); if (!r) { toast(ev.message, ev.ok ? 'ok' : 'error'); return; }
  r.textContent = ev.message; r.className = 'result ' + (ev.ok ? 'ok' : 'bad');
  const f = r.previousElementSibling; f.className = ev.ok ? 'ok' : 'bad';
  const input = f.querySelector('input'); const btn = f.querySelector('button');
  if (ev.ok) { input.value = ''; btn.disabled = true; } else btn.disabled = false;
}
function friendMenu(u, anchor) {
  const rel = S.friends.get(u.id)?.relation;
  menu(anchor, [
    { label: 'Profil', onClick: () => showMiniProfile(u.id, anchor) },
    { label: 'Mesaj gönder', onClick: () => openDmWith(u.id) },
    '-',
    rel === 'friend' ? { label: 'Arkadaşlıktan çıkar', danger: true, onClick: async () => { if (await confirmBox(`${u.name} arkadaşlıktan çıkarılsın mı?`, `${u.name} kullanıcısını arkadaşlarından çıkarmak istediğine emin misin?`, 'Arkadaşı çıkar')) send({ type: 'friendRemove', userId: u.id }); } }
      : rel ? null : { label: 'Arkadaş ekle', onClick: () => send({ type: 'friendRequest', name: u.name }) },
  ]);
}
function openDmWith(userId) {
  const existing = [...S.convos.values()].find((c) => c.kind === 'dm' && c.members.includes(userId));
  if (existing) { openConvo(existing.id); return; }
  send({ type: 'openDm', userId });
}

// ================= Sohbet açma =================
function openConvo(id) {
  const c = S.convos.get(id);
  if (!c) return;
  closePopover();
  const changed = S.convoId !== id || S.view !== 'convo';
  if (changed) {
    saveDraft();
    S.replyTo = null; S.editingId = null; S.pending = [];
    S.newSepFor.set(id, c.unread ? c.lastReadId : null);
  }
  S.view = 'convo'; S.convoId = id; c.hidden = false;
  $('#friends-view').classList.add('hidden');
  $('#convo-view').classList.remove('hidden');
  if (changed) { const v = $('#convo-view'); v.style.animation = 'none'; void v.offsetWidth; v.style.animation = ''; }
  renderTopbar(); renderSidePanel(); renderTyping(); renderReplyBar(); renderPending(); renderComposerState();
  $('#input').value = (store.get('muhabbet.drafts', {}))[id] || ''; autoGrow();
  if (!S.messages.has(id)) { fill($('#messages'), h('div', { class: 'loader' }, h('i'), h('i'), h('i'))); send({ type: 'history', convoId: id }); }
  else renderMessages({ toEnd: true });
  renderConvoList(); updateTitle();
  setTimeout(() => $('#input').focus(), 0);
}
function saveDraft() {
  if (!S.convoId) return;
  const d = store.get('muhabbet.drafts', {});
  const v = $('#input').value;
  if (v.trim()) d[S.convoId] = v; else delete d[S.convoId];
  store.set('muhabbet.drafts', d);
}
const current = () => S.convos.get(S.convoId);

const callStatus = p => p.muted ? 'Mikrofon kapalı' : p.speaking ? 'Konuşuyor' : 'Dinliyor';

// Keep focus, pointer targets and avatars intact during voice activity.
function refreshSpeaking(before, after) {
  if (!before || before.id !== after?.id || before.participants.length !== after.participants.length) return false;
  const people = $$('#call-room .call-person');
  if (people.length !== after.participants.length) return false;
  for (const [i, p] of after.participants.entries()) {
    const old = before.participants[i];
    if (['userId', 'seat', 'muted', 'deafened', 'camera', 'screen'].some(key => old[key] !== p[key])) return false;
    if (p.speaking === old.speaking) continue;
    $('.av', people[i]).classList.toggle('speaking', p.speaking);
    $('small', people[i]).textContent = people[i].title = callStatus(p);
  }
  return true;
}

function renderTopbar() {
  const c = current(); if (!c || S.view !== 'convo') return;
  const o = dmOther(c);
  const room = $('#call-room');
  const joined = c.call?.participants.find(p => p.userId === S.me.id);
  room.hidden = !joined;
  if (joined) {
    fill(room, h('div', { class: 'call-roster' }, c.call.participants.map(p => {
      const u = user(p.userId);
      const status = callStatus(p);
      return h('div', { class: 'call-person', title: status },
        av(u, 26, { status: false, speaking: p.speaking }), h('span', {}, u.name, p.userId === S.me.id ? ' (sen)' : ''), h('small', {}, status));
    })), callControls(c, joined));
  } else fill(room);
  fill($('#convo-top'),
    h('div', { class: 'top-title' },
      c.kind === 'dm' ? av(o, 24, { ring: 'var(--bg-2)' }) : convoAvatar(c, 24),
      h('b', { onclick: (e) => (o ? showMiniProfile(o.id, e.currentTarget) : editGroup(c)) }, convoTitle(c)),
      o?.customStatus ? h('small', {}, '· ' + o.customStatus) : null),
    h('div', { class: 'top-actions' },
      callAction(c),
      h('button', { class: 'icon-btn', type: 'button', 'data-tip': 'Sabitlenmiş mesajlar', 'data-tip-place': 'bottom', id: 'pins-btn', onclick: () => send({ type: 'pins', convoId: c.id }) }, icon('pin', 22)),
      c.kind === 'group' ? h('button', { class: 'icon-btn', type: 'button', 'data-tip': 'Gruba arkadaş ekle', 'data-tip-place': 'bottom', onclick: () => groupAddDialog(c) }, icon('plus', 22)) : null,
      h('button', { class: 'icon-btn' + (S.prefs.sidePanel ? ' active' : ''), type: 'button', 'data-tip': c.kind === 'group' ? 'Üye listesini göster/gizle' : 'Kullanıcı profilini göster/gizle', 'data-tip-place': 'bottom',
        onclick: () => { S.prefs.sidePanel = !S.prefs.sidePanel; savePrefs(); renderTopbar(); renderSidePanel(); } }, icon(c.kind === 'group' ? 'members' : 'friends', 22)),
      c.kind === 'group' ? h('button', { class: 'icon-btn', type: 'button', 'data-tip': 'Diğer', 'data-tip-place': 'bottom', onclick: (e) => menu(e.currentTarget, [
        { label: 'Grubu düzenle', icon: 'edit', onClick: () => editGroup(c) },
        { label: 'Gruptan ayrıl', danger: true, onClick: () => leaveGroup(c) },
      ]) }, icon('more', 22)) : null));
}

const callRings = new Map();

function dismissCallRing(convoId, callId) {
  const ring = callRings.get(convoId);
  if (!ring || (callId !== undefined && ring.id !== callId)) return;
  ring.card.remove();
  callRings.delete(convoId);
  if (!callRings.size) stopRing();
}

function showCallRing({ convoId, callId, callerId }) {
  dismissCallRing(convoId);
  const respond = (type) => {
    if (type === 'callAccept') {
      openConvo(convoId);
      callMedia.request(convoId);
    }
    send({ type, convoId, callId });
  };
  const card = h('section', { class: 'incoming-call', role: 'region', 'aria-label': 'Gelen arama' },
    h('strong', {}, `${user(callerId).name} arıyor`),
    h('button', { type: 'button', class: 'btn primary small', onclick: () => respond('callAccept') }, 'Kabul et'),
    h('button', { type: 'button', class: 'btn small', onclick: () => respond('callReject') }, 'Reddet'));
  callRings.set(convoId, { id: callId, card });
  if (callRings.size === 1 && S.me.status !== 'dnd') startRing();
  document.body.append(card);
}

function callAction(convo) {
  const joined = convo.call?.participants.find(({ userId }) => userId === S.me.id);
  const type = joined ? 'callLeave' : convo.call ? 'callJoin' : 'callStart';
  const label = joined ? 'Aramadan ayrıl' : convo.call ? 'Aramaya katıl' : 'Ara';
  const action = h('button', { type: 'button', class: 'btn small',
    onclick: () => {
      if (type !== 'callLeave') callMedia.request(convo.id);
      send({ type, convoId: convo.id, callId: convo.call?.id });
    } }, icon('phone', 18), label);
  return action;
}

function callControls(convo, joined) {
  return h('div', { class: 'call-controls' },
    h('button', { type: 'button', class: 'btn small', 'aria-pressed': String(joined.camera), onclick: () => callMedia.toggleVideo(convo.id, 'camera') }, icon('video', 16), joined.camera ? 'Kamerayı kapat' : 'Kamerayı aç'),
    h('button', { type: 'button', class: 'btn small', 'aria-pressed': String(joined.screen), onclick: () => callMedia.toggleVideo(convo.id, 'screen') }, icon('screen', 16), joined.screen ? 'Paylaşımı bitir' : 'Ekranı paylaş'),
    h('button', { type: 'button', class: 'btn small', 'aria-pressed': String(joined.muted),
      onclick: () => callMedia.setAudio(convo.id, 'muted', !joined.muted) }, joined.muted ? 'Mikrofonu aç' : 'Mikrofonu kapat'),
    h('button', { type: 'button', class: 'btn small', 'aria-pressed': String(joined.deafened),
      onclick: () => callMedia.setAudio(convo.id, 'deafened', !joined.deafened) }, joined.deafened ? 'Sesi aç' : 'Sesi kapat'));
}

function profileCard(u, { mini } = {}) {
  const rel = S.friends.get(u.id)?.relation;
  const me = u.id === S.me.id;
  return h('div', { class: 'profile-card' },
    h('div', { class: 'banner', style: `background:linear-gradient(135deg, ${u.color}, ${u.color}99)` }),
    h('div', { class: 'pc-av' }, av(u, 80, { ring: mini ? 'var(--bg-0)' : 'var(--bg-1)' })),
    h('div', { class: 'pc-body' },
      h('h3', { class: 'pc-name' }, u.name),
      u.customStatus ? h('div', { class: 'pc-status' }, u.customStatus) : null,
      u.about ? h('div', { class: 'pc-box' }, h('h4', {}, 'Hakkımda'), h('p', {}, renderMarkdown(u.about, mdCtx()))) : null,
      h('div', { class: 'pc-box' }, h('h4', {}, 'Muhabbet üyeliği'), h('p', {}, new Date(u.createdAt || Date.now()).toLocaleDateString('tr-TR', { day: 'numeric', month: 'long', year: 'numeric' }))),
      me ? h('div', { class: 'pc-actions' }, h('button', { class: 'btn small', type: 'button', onclick: () => { closePopover(); openSettings('profile'); } }, 'Profili düzenle'))
        : h('div', { class: 'pc-actions' },
          mini ? h('button', { class: 'btn primary small', type: 'button', onclick: () => { closePopover(); openDmWith(u.id); } }, 'Mesaj gönder') : null,
          rel === 'friend' ? null : rel === 'incoming' ? h('button', { class: 'btn ok small', type: 'button', onclick: () => send({ type: 'friendRespond', userId: u.id, accept: true }) }, 'İsteği kabul et')
            : rel === 'outgoing' ? h('button', { class: 'btn small', type: 'button', disabled: true }, 'İstek gönderildi')
              : h('button', { class: 'btn ok small', type: 'button', onclick: () => send({ type: 'friendRequest', name: u.name }) }, 'Arkadaş ekle'))));
}
function showMiniProfile(userId, anchor) {
  popover(anchor, h('div', { class: 'mini-profile' }, profileCard(user(userId), { mini: true })), { place: 'right', className: '' });
}

function renderSidePanel() {
  const c = current(); const panel = $('#side-panel');
  if (!c || S.view !== 'convo') return;
  panel.classList.toggle('collapsed', !S.prefs.sidePanel);
  if (!S.prefs.sidePanel) return;
  if (c.kind === 'dm') { fill(panel, profileCard(dmOther(c))); return; }
  const members = c.members.map(user).sort((a, b) => a.name.localeCompare(b.name, 'tr'));
  const on = members.filter((u) => u.status !== 'offline'), off = members.filter((u) => u.status === 'offline');
  const row = (u) => h('div', { class: 'member' + (u.status === 'offline' ? ' off' : ''), onclick: (e) => showMiniProfile(u.id, e.currentTarget),
    oncontextmenu: (e) => { e.preventDefault(); memberMenu(c, u, e.currentTarget); } },
    av(u, 32), h('div', { class: 'm-text' }, h('span', { style: `color:${u.color}` }, u.name, c.ownerId === u.id ? h('span', { class: 'crown', 'data-tip': 'Grup sahibi' }, ' 👑') : null), u.customStatus ? h('small', {}, u.customStatus) : null));
  fill(panel, h('div', { class: 'member-list' },
    h('div', { class: 'mg' }, `Üyeler — ${members.length}`), on.map(row), off.length ? [h('div', { class: 'mg', style: 'margin-top:16px' }, 'Çevrimdışı'), off.map(row)] : null));
}
function memberMenu(c, u, anchor) {
  if (u.id === S.me.id) return;
  menu(anchor, [
    { label: 'Profil', onClick: () => showMiniProfile(u.id, anchor) },
    { label: 'Mesaj gönder', onClick: () => openDmWith(u.id) },
    c.ownerId === S.me.id ? '-' : null,
    c.ownerId === S.me.id ? { label: 'Gruptan çıkar', danger: true, onClick: async () => { if (await confirmBox(`${u.name} gruptan çıkarılsın mı?`, 'Bu kişi sohbet geçmişini artık göremeyecek.', 'Çıkar')) send({ type: 'groupRemove', convoId: c.id, userId: u.id }); } } : null,
  ], { place: 'left' });
}

// ================= Mesajlar =================
function onHistory(ev) {
  const id = ev.convoId;
  S.loadingOlder = false;
  if (ev.around) {
    S.messages.set(id, ev.messages);
    S.hasMore.set(id, ev.messages.length >= 30);
    const c = S.convos.get(id);
    if (c && ev.messages.length && ev.messages[ev.messages.length - 1].id < c.lastMessageId) S.detached.add(id); else S.detached.delete(id);
    if (id === S.convoId) { renderMessages({}); flashMessage(Number(ev.around)); }
    return;
  }
  const list = S.messages.get(id);
  S.hasMore.set(id, ev.hasMore);
  if (!list || !ev.before) { S.messages.set(id, ev.messages); S.detached.delete(id); if (id === S.convoId) renderMessages({ toEnd: true }); }
  else {
    const known = new Set(list.map((m) => m.id));
    S.messages.set(id, [...ev.messages.filter((m) => !known.has(m.id)), ...list]);
    if (id === S.convoId) renderMessages({ keep: true });
  }
}

// Yeni bir grup üyesi, kendisine henüz convoUpdated gelmemiş bir sohbetin
// mesajını alabilir: o zaman `c` yoktur, ardından gelen convoUpdated sohbeti
// (ve sunucunun okunmamış sayısını) getirir; burada yalnızca çizim atlanır.
function onMessage(m) {
  const c = S.convos.get(m.convoId);
  const list = S.messages.get(m.convoId);
  if (list && !S.detached.has(m.convoId)) list.push(m);
  const counted = c && c.lastMessageId >= m.id; // sunucu convoUpdated ile zaten saydıysa
  if (c) { c.lastActivity = m.createdAt; c.lastMessageId = m.id; c.hidden = false; }
  clearTyping(m.convoId, m.userId);
  const mine = m.userId === S.me.id;
  const viewing = S.view === 'convo' && S.convoId === m.convoId;
  if (viewing && !S.detached.has(m.convoId)) appendMessage(m);
  const focused = viewing && document.hasFocus() && nearBottom();
  if (!mine && c) {
    const mentioned = mentionsMe(m);
    if (!focused && !counted) { c.unread = (c.unread || 0) + 1; if (mentioned) c.mentions = (c.mentions || 0) + 1; }
    if (S.me.status !== 'dnd' && (!focused || !document.hasFocus())) {
      if (m.kind === 'text') { mentioned || c.kind === 'dm' ? sounds.mention() : sounds.message(); notify(c, m); }
    }
  }
  if (focused || mine) markRead(m.convoId);
  renderConvoList(); updateTitle();
}
// Sunucunun `mentions` sayısıyla aynı kural (text.js, PROTOCOL).
function mentionsMe(m) { return m.kind === 'text' && mentionsName(m.text, S.me.name); }
function notify(c, m) {
  if (!S.prefs.notify || document.hasFocus()) return;
  const u = user(m.userId);
  const title = c.kind === 'dm' ? u.name : `${u.name} (${convoTitle(c)})`;
  const body = plainText(m.text) || (m.attachments?.length ? '📎 Dosya gönderdi' : 'Yeni mesaj');
  if (isTauri) { invoke('show_desktop_notification', { title, body }).catch((err) => console.warn('Bildirim gösterilemedi', err)); return; }
  if (!('Notification' in window) || Notification.permission !== 'granted') return;
  try {
    const n = new Notification(title, { body, silent: true, tag: 'c' + c.id });
    n.onclick = () => { window.focus(); openConvo(c.id); n.close(); };
  } catch {}
}
// Okuma konumu: gerçekten görülen en yeni mesaj (sunucu en yeni mesajla sınırlar).
// Sohbet yüklüyse ve eski mesajlara bakılmıyorsa listedeki son mesaj odur.
function seenId(c) {
  const list = S.messages.get(c.id);
  if (list?.length && !S.detached.has(c.id)) return list[list.length - 1].id;
  return c.lastMessageId;
}
function markRead(convoId) {
  const c = S.convos.get(convoId); if (!c) return;
  const last = seenId(c);
  if (!c.unread && S.lastReadSent.get(convoId) === last) return;
  c.unread = 0; c.mentions = 0;
  if (S.lastReadSent.get(convoId) === last) return;
  S.lastReadSent.set(convoId, last);
  send({ type: 'read', convoId, messageId: last });
}
function onMessageUpdated(m) {
  const list = S.messages.get(m.convoId);
  if (list) { const i = list.findIndex((x) => x.id === m.id); if (i > -1) list[i] = m; }
  if (m.convoId !== S.convoId || S.view !== 'convo') return;
  const node = $(`#messages [data-id="${m.id}"]`);
  if (!node) return;
  if (S.editingId === m.id) return;
  const i = list.findIndex((x) => x.id === m.id);
  const fresh = messageNode(m, list[i - 1]);
  // tepki sayısı arttıysa küçük zıplama
  const oldCounts = new Map($$('.reaction', node).map((r) => [r.dataset.emoji, r.dataset.count]));
  node.replaceWith(fresh);
  for (const r of $$('.reaction', fresh)) if (oldCounts.has(r.dataset.emoji) && oldCounts.get(r.dataset.emoji) !== r.dataset.count) r.classList.add('bump');
  else if (oldCounts.size && !oldCounts.has(r.dataset.emoji)) r.style.animation = '';
  for (const r of $$('.reaction', fresh)) if (oldCounts.has(r.dataset.emoji)) r.style.animation = 'none';
  // bağlı yanıt önizlemelerini güncelle
  for (const ref of $$(`#messages [data-reply="${m.id}"]`)) { const id = Number(ref.closest('[data-id]')?.dataset.id); const mm = list.find((x) => x.id === id); if (mm) { mm.reply = { id: m.id, userId: m.userId, text: m.text.slice(0, 200), hasAttachments: m.attachments.length > 0 }; } }
}
function onMessageDeleted(ev) {
  const list = S.messages.get(ev.convoId);
  if (list) S.messages.set(ev.convoId, list.filter((m) => m.id !== ev.id));
  if (ev.convoId !== S.convoId || S.view !== 'convo') return;
  const node = $(`#messages [data-id="${ev.id}"]`);
  if (node) { node.style.transition = 'opacity .2s, transform .2s'; node.style.opacity = '0'; node.style.transform = 'translateX(-10px)'; setTimeout(() => renderMessages({}), 200); }
}

function isGrouped(prev, m) {
  return prev && prev.kind === 'text' && m.kind === 'text' && prev.userId === m.userId && !m.reply
    && m.createdAt - prev.createdAt < 7 * 60 * 1000 && sameDay(prev.createdAt, m.createdAt);
}
function messageNode(m, prev) {
  if (m.kind === 'system') return systemNode(m);
  if (m.kind === 'call') return callMsgNode(m);
  if (m.kind === 'pin') return pinMsgNode(m);
  const u = user(m.userId);
  const first = !isGrouped(prev, m);
  const el = h('div', { class: 'msg' + (first ? ' first' : '') + (mentionsMe(m) ? ' mentioned' : ''), 'data-id': m.id,
    oncontextmenu: (e) => { if (e.target.closest('a')) return; e.preventDefault(); messageMenu(m, e.currentTarget.querySelector('.msg-tools') || e.currentTarget, e); } });
  if (m.reply) {
    const r = m.reply;
    const ru = r.deleted ? null : user(r.userId);
    el.append(h('div', { class: 'reply-ref', 'data-reply': r.id, onclick: () => !r.deleted && jumpTo(r.id) },
      h('div', { class: 'rr-inner' }, ru ? [avatarEl(ru, 16), h('b', { style: `color:${ru.color}` }, '@' + ru.name), h('span', {}, plainText(r.text) || (r.hasAttachments ? '📎 Eki görmek için tıkla' : ''))]
        : h('span', { style: 'font-style:italic' }, 'Orijinal mesaj silindi'))));
  }
  el.append(h('div', { class: 'gutter' }, first ? h('div', { class: 'av', style: 'width:40px;height:40px', onclick: (e) => showMiniProfile(u.id, e.currentTarget) }, avatarEl(u, 40)) : h('time', {}, fmtTime(m.createdAt))));
  const content = h('div', { class: 'content' });
  if (first) content.append(h('div', { class: 'meta' }, h('b', { style: `color:${u.color}`, onclick: (e) => showMiniProfile(u.id, e.currentTarget) }, u.name), h('time', { 'data-tip': new Date(m.createdAt).toLocaleString('tr-TR') }, fmtStamp(m.createdAt))));
  if (S.editingId === m.id) content.append(editBox(m));
  else if (m.text) content.append(h('div', { class: 'body' + (isJumbo(m.text) ? ' jumbo' : '') }, renderMarkdown(m.text, mdCtx()), m.editedAt ? h('span', { class: 'edited', 'data-tip': new Date(m.editedAt).toLocaleString('tr-TR') }, '(düzenlendi)') : null));
  if (m.attachments?.length) content.append(h('div', { class: 'attachments' }, m.attachments.map(attachmentNode)));
  if (m.reactions?.length) content.append(h('div', { class: 'reactions' }, m.reactions.map((r) => {
    const mine = r.users.includes(S.me.id);
    const names = r.users.map((id) => user(id).name);
    return h('button', { class: 'reaction' + (mine ? ' mine' : ''), type: 'button', 'data-emoji': r.emoji, 'data-count': r.users.length,
      'data-tip': `${names.slice(0, 5).join(', ')}${names.length > 5 ? ` ve ${names.length - 5} kişi daha` : ''} ${r.emoji} ile tepki verdi`,
      onclick: () => send({ type: 'react', id: m.id, emoji: r.emoji }) }, h('span', {}, r.emoji), h('b', {}, r.users.length));
  }), h('button', { class: 'reaction add', type: 'button', 'data-tip': 'Tepki ekle', onclick: (e) => openEmojiPicker(e.currentTarget, (em) => send({ type: 'react', id: m.id, emoji: em }), { place: 'top', align: 'start' }) }, icon('smile', 16))));
  el.append(content);
  el.append(messageTools(m));
  return el;
}
function messageTools(m) {
  const mine = m.userId === S.me.id;
  const c = current();
  return h('div', { class: 'msg-tools' },
    QUICK.slice(0, 3).map((e) => h('button', { type: 'button', 'data-tip': 'Tepki: ' + e, onclick: () => send({ type: 'react', id: m.id, emoji: e }) }, e)),
    h('button', { type: 'button', 'data-tip': 'Tepki ekle', onclick: (e) => { markMenuOpen(m.id); openEmojiPicker(e.currentTarget, (em) => send({ type: 'react', id: m.id, emoji: em }), { place: 'left' }); } }, icon('smile', 20)),
    h('div', { class: 'sep' }),
    mine ? h('button', { type: 'button', 'data-tip': 'Düzenle', onclick: () => startEdit(m.id) }, icon('edit', 18)) : null,
    h('button', { type: 'button', 'data-tip': 'Yanıtla', onclick: () => startReply(m) }, icon('reply', 20)),
    h('button', { type: 'button', 'data-tip': 'Diğer', onclick: (e) => messageMenu(m, e.currentTarget) }, icon('more', 20)),
    void c);
}
function markMenuOpen(id) {
  for (const n of $$('.msg.menu-open')) n.classList.remove('menu-open');
  $(`#messages [data-id="${id}"]`)?.classList.add('menu-open');
}
function messageMenu(m, anchor, ev) {
  const mine = m.userId === S.me.id;
  const c = S.convos.get(m.convoId);
  const canDelete = mine || (c?.kind === 'group' && c.ownerId === S.me.id);
  markMenuOpen(m.id);
  const items = [
    { label: 'Tepki ekle', icon: 'smile', onClick: () => openEmojiPicker(anchor, (em) => send({ type: 'react', id: m.id, emoji: em }), { place: 'left' }) },
    mine ? { label: 'Mesajı düzenle', icon: 'edit', onClick: () => startEdit(m.id) } : null,
    { label: 'Yanıtla', icon: 'reply', onClick: () => startReply(m) },
    { label: m.pinned ? 'Sabitlemeyi kaldır' : 'Mesajı sabitle', icon: 'pin', onClick: () => send({ type: 'pin', id: m.id, pinned: !m.pinned }) },
    m.text ? { label: 'Metni kopyala', onClick: () => navigator.clipboard.writeText(m.text).then(() => toast('Kopyalandı.', 'ok')).catch(() => {}) } : null,
    canDelete ? '-' : null,
    canDelete ? { label: 'Mesajı sil', icon: 'trash', danger: true, onClick: () => deleteMessage(m, ev?.shiftKey) } : null,
  ];
  const el = menu(anchor, items, { place: 'left', onClose: () => $$('.msg.menu-open').forEach((n) => n.classList.remove('menu-open')) });
  if (ev && ev.type === 'contextmenu') { el.style.left = Math.min(ev.clientX, innerWidth - el.offsetWidth - 8) + 'px'; el.style.top = Math.min(ev.clientY, innerHeight - el.offsetHeight - 8) + 'px'; }
}
async function deleteMessage(m, skipConfirm) {
  if (!skipConfirm) {
    const preview = h('div', { style: 'border:1px solid var(--line);border-radius:8px;padding:10px;max-height:200px;overflow:hidden;box-shadow:0 2px 8px rgba(0,0,0,.2)' }, messageNode({ ...m, reply: null, reactions: [] }, null));
    preview.querySelector('.msg-tools')?.remove();
    const ok = await new Promise((resolve) => {
      let done = false;
      modal({ title: 'Mesajı sil', body: [h('p', { class: 'muted-text' }, 'Bu mesajı silmek istediğine emin misin?'), preview, h('small', { style: 'color:var(--muted)' }, 'İpucu: Shift tuşuna basılı tutarak "Sil"e tıklarsan bu onay atlanır.')],
        actions: [{ label: 'Vazgeç', onClick: () => { done = true; resolve(false); } }, { label: 'Sil', kind: 'danger', onClick: () => { done = true; resolve(true); } }] });
      const iv = setInterval(() => { if (!done && !$('.modal-back')) { clearInterval(iv); resolve(false); } if (done) clearInterval(iv); }, 200);
    });
    if (!ok) return;
  }
  send({ type: 'delete', id: m.id });
}
function systemNode(m) {
  let d = {}; try { d = JSON.parse(m.text); } catch {}
  const u = user(m.userId);
  const nameEl = (x) => h('b', { onclick: (e) => showMiniProfile(x.id, e.currentTarget) }, x.name);
  let ico = 'plus', cls = 'green', body;
  if (d.action === 'created') body = [nameEl(u), ' grubu oluşturdu.'];
  else if (d.action === 'added') body = [nameEl(u), ' ', (d.users || []).map(user).flatMap((x, i) => [i ? ', ' : '', nameEl(x)]), ' kullanıcısını gruba ekledi.'];
  else if (d.action === 'left') { ico = 'logout'; cls = 'red'; body = [nameEl(u), ' gruptan ayrıldı.']; }
  else if (d.action === 'removed') { ico = 'logout'; cls = 'red'; body = [nameEl(u), ' ', (d.users || []).map(user).map(nameEl), ' kullanıcısını gruptan çıkardı.']; }
  else if (d.action === 'renamed') { ico = 'edit'; cls = ''; body = [nameEl(u), ' grubun adını ', h('b', {}, d.name || 'varsayılan'), ' olarak değiştirdi.']; }
  else body = 'Sistem mesajı';
  return h('div', { class: 'system-msg', 'data-id': m.id }, h('span', { class: 'sys-ico ' + cls }, icon(ico, 18)), h('div', {}, body, h('time', {}, fmtStamp(m.createdAt))));
}
// 1. aşamada arama mesajı oluşmaz; yine de gelirse ham JSON yerine düz bir satır.
function callMsgNode(m) {
  let d = {}; try { d = JSON.parse(m.text); } catch {}
  const u = user(m.userId);
  return h('div', { class: 'system-msg', 'data-id': m.id }, h('span', { class: 'sys-ico' }, icon('phone', 18)),
    h('div', {}, h('b', { onclick: (e) => showMiniProfile(u.id, e.currentTarget) }, u.name), ' bir arama başlattı',
      d.ended ? ` — ${fmtDuration(d.duration || 0)} sürdü.` : '.',
      h('time', {}, fmtStamp(m.createdAt))));
}
function pinMsgNode(m) {
  let d = {}; try { d = JSON.parse(m.text); } catch {}
  const u = user(m.userId);
  return h('div', { class: 'system-msg', 'data-id': m.id }, h('span', { class: 'sys-ico' }, icon('pin', 18)),
    h('div', {}, h('b', { onclick: (e) => showMiniProfile(u.id, e.currentTarget) }, u.name), ' bu sohbete ',
      h('button', { class: 'link-btn', type: 'button', onclick: () => jumpTo(d.messageId) }, 'bir mesaj'), ' sabitledi. ',
      h('button', { class: 'link-btn', type: 'button', onclick: () => send({ type: 'pins', convoId: m.convoId }) }, 'Tüm sabitlenmiş mesajları gör'), '.',
      h('time', {}, fmtStamp(m.createdAt))));
}
function attachmentNode(a) {
  const url = abs(a.url); const t = a.type || '';
  if (t.startsWith('image/')) {
    const wrap = h('div', { class: 'att-img-wrap' + (a.spoiler ? ' spoiler-att' : '') });
    const img = h('img', { class: 'att-img', src: url, alt: a.name, loading: 'lazy' });
    img.addEventListener('load', () => keepBottom());
    wrap.addEventListener('click', () => {
      if (wrap.classList.contains('spoiler-att')) { wrap.classList.remove('spoiler-att'); return; }
      const lb = h('div', { class: 'lightbox', onclick: () => lb.remove() }, h('img', { src: url, alt: a.name }),
        h('a', { onclick: (e) => { e.stopPropagation(); openExternal(url); } }, 'Orijinalini aç'));
      document.body.append(lb);
      const onKey = (e) => { if (e.key === 'Escape') { lb.remove(); document.removeEventListener('keydown', onKey); } };
      document.addEventListener('keydown', onKey);
    });
    wrap.append(img);
    return wrap;
  }
  if (t.startsWith('video/')) return h('video', { class: 'att-media', src: url, controls: true, preload: 'metadata' });
  if (t.startsWith('audio/')) return h('div', { class: 'att-file', style: 'flex-direction:column;align-items:stretch' }, h('div', { style: 'display:flex;gap:10px;align-items:center' }, h('span', { class: 'ficon' }, icon('file', 28)), h('span', { class: 'fname' }, a.name)), h('audio', { src: url, controls: true, preload: 'metadata', style: 'width:100%' }));
  return h('div', { class: 'att-file', 'data-tip': 'İndir', onclick: () => openExternal(url) }, h('span', { class: 'ficon' }, icon('file', 32)), h('div', {}, h('div', { class: 'fname' }, a.name), h('small', {}, fmtSize(a.size))));
}

// Kaydırma
let stickBottom = true;
function nearBottom() { const b = $('#messages'); return b.scrollHeight - b.scrollTop - b.clientHeight < 80; }
function keepBottom() { if (stickBottom) { const b = $('#messages'); b.scrollTop = b.scrollHeight; } }

function renderMessages({ toEnd, keep } = {}) {
  const c = current(); if (!c) return;
  const box = $('#messages');
  const list = S.messages.get(c.id) || [];
  const prevH = box.scrollHeight, prevTop = box.scrollTop, wasBottom = nearBottom();
  const nodes = [];
  if (S.hasMore.get(c.id)) nodes.push(h('div', { class: 'loader' }, h('i'), h('i'), h('i')));
  else nodes.push(convoStart(c));
  const sepAfter = S.newSepFor.get(c.id);
  let prev = null, sepDone = false;
  for (const m of list) {
    if (!prev || !sameDay(prev.createdAt, m.createdAt)) nodes.push(h('div', { class: 'day-sep' }, fmtDay(m.createdAt)));
    if (!sepDone && sepAfter != null && m.id > sepAfter && m.userId !== S.me.id) { nodes.push(h('div', { class: 'new-sep' }, 'Yeni')); sepDone = true; }
    nodes.push(messageNode(m, prev));
    prev = m;
  }
  if (S.detached.has(c.id)) nodes.push(h('div', { style: 'position:sticky;bottom:0;display:flex;justify-content:center;padding:8px' },
    h('button', { class: 'btn primary small', type: 'button', onclick: () => { S.messages.delete(c.id); send({ type: 'history', convoId: c.id }); } }, 'Eski mesajlara bakıyorsun — Şimdiye dön')));
  fill(box, nodes);
  if (keep) box.scrollTop = box.scrollHeight - prevH + prevTop;
  else if (toEnd || wasBottom) { box.scrollTop = box.scrollHeight; stickBottom = true; }
  if (toEnd && document.hasFocus()) markRead(c.id);
}
function convoStart(c) {
  if (c.kind === 'dm') {
    const o = dmOther(c); const rel = S.friends.get(o.id)?.relation;
    return h('div', { class: 'convo-start' }, av(o, 80, { status: false }), h('h3', {}, o.name),
      h('p', {}, 'Bu, ', h('b', {}, o.name), ' ile olan özel mesaj geçmişinin başlangıcı.'),
      h('div', { class: 'cs-actions' }, rel === 'friend' ? h('button', { class: 'btn small', type: 'button', onclick: async () => { if (await confirmBox('Arkadaşlıktan çıkar', `${o.name} arkadaşlıktan çıkarılsın mı?`, 'Çıkar')) send({ type: 'friendRemove', userId: o.id }); } }, 'Arkadaşı çıkar')
        : rel === 'incoming' ? h('button', { class: 'btn ok small', type: 'button', onclick: () => send({ type: 'friendRespond', userId: o.id, accept: true }) }, 'İsteği kabul et')
          : rel === 'outgoing' ? h('button', { class: 'btn small', type: 'button', disabled: true }, 'İstek gönderildi')
            : h('button', { class: 'btn primary small', type: 'button', onclick: () => send({ type: 'friendRequest', name: o.name }) }, 'Arkadaş ekle')));
  }
  return h('div', { class: 'convo-start' }, convoAvatar(c, 80), h('h3', {}, convoTitle(c)),
    h('p', {}, 'Grubun başlangıcına hoş geldin! ', h('button', { class: 'link-btn', type: 'button', onclick: () => groupAddDialog(c) }, 'Arkadaşlarını davet et'), '.'));
}
function appendMessage(m) {
  const box = $('#messages');
  const list = S.messages.get(m.convoId) || [];
  const prev = list[list.length - 2];
  stickBottom = nearBottom() || m.userId === S.me.id;
  if (!prev || !sameDay(prev.createdAt, m.createdAt)) box.append(h('div', { class: 'day-sep' }, fmtDay(m.createdAt)));
  const node = messageNode(m, prev);
  node.classList.add('new');
  box.append(node);
  keepBottom();
}
function flashMessage(id) {
  const node = $(`#messages [data-id="${id}"]`);
  if (!node) return false;
  node.scrollIntoView({ block: 'center', behavior: 'smooth' });
  node.classList.remove('flash'); void node.offsetWidth; node.classList.add('flash');
  stickBottom = false;
  return true;
}
function jumpTo(id) { closePopover(); if (!flashMessage(id)) send({ type: 'history', convoId: S.convoId, around: id }); }

// Yazıyor göstergesi
function clearTyping(convoId, userId) {
  const map = S.typing.get(convoId);
  if (map?.has(userId)) { clearTimeout(map.get(userId)); map.delete(userId); if (convoId === S.convoId) renderTyping(); renderConvoList(); }
}
function renderTyping() {
  const map = S.typing.get(S.convoId);
  const names = map ? [...map.keys()].map((id) => user(id).name) : [];
  const el = $('#typing');
  if (!names.length) { fill(el); return; }
  const dots = h('span', { class: 'tdots' }, h('i'), h('i'), h('i'));
  if (names.length > 3) fill(el, dots, 'Birkaç kişi yazıyor…');
  else fill(el, dots, h('span', {}, names.flatMap((n, i) => [i ? (i === names.length - 1 ? ' ve ' : ', ') : '', h('b', {}, n)]), names.length > 1 ? ' yazıyorlar…' : ' yazıyor…'));
}

// Pinler
function showPins(ev) {
  if (ev.convoId !== S.convoId) return;
  const anchor = $('#pins-btn'); if (!anchor) return;
  popover(anchor, h('div', { class: 'pins-pop' }, h('header', {}, 'Sabitlenmiş mesajlar'),
    h('div', { class: 'pins-list' }, ev.messages.length ? ev.messages.map((m) => {
      const u = user(m.userId);
      return h('div', { class: 'pin-card', onclick: () => jumpTo(m.id) },
        h('div', { class: 'meta' }, avatarEl(u, 20), h('b', { style: `color:${u.color}` }, u.name), h('time', {}, fmtStamp(m.createdAt))),
        h('div', { class: 'pbody' }, m.text ? renderMarkdown(m.text, mdCtx()) : '📎 Ek'),
        h('button', { class: 'icon-btn small', type: 'button', style: 'position:absolute;right:6px;top:6px', 'data-tip': 'Sabitlemeyi kaldır', onclick: (e) => { e.stopPropagation(); send({ type: 'pin', id: m.id, pinned: false }); e.currentTarget.closest('.pin-card').remove(); } }, icon('x', 14)));
    }) : h('div', { class: 'empty-state', style: 'padding:30px' }, h('div', { class: 'art', style: 'font-size:44px' }, '📌'), 'Bu sohbette henüz sabitlenmiş mesaj yok.'))),
  { place: 'bottom', align: 'end' });
}

// ================= Mesaj yazma =================
function renderComposerState() {
  const c = current(); if (!c) return;
  const o = dmOther(c);
  const blocked = c.kind === 'dm' && !isFriend(o.id);
  $('#composer').classList.toggle('disabled', blocked);
  $('#input').placeholder = blocked ? 'Mesaj göndermek için arkadaş olmanız gerekiyor.' : (c.kind === 'dm' ? `@${o.name} kullanıcısına mesaj gönder` : `${convoTitle(c)} grubuna mesaj gönder`);
}
function renderReplyBar() {
  const bar = $('#reply-bar');
  const r = S.replyTo && S.replyTo.convoId === S.convoId ? S.replyTo : null;
  bar.classList.toggle('hidden', !r);
  if (!r) return;
  const u = user(r.userId);
  fill(bar, h('span', { class: 'grow' }, h('span', {}, 'Yanıtlanan: '), h('b', { style: `color:${u.color}` }, u.name)),
    h('button', { class: 'icon-btn small', type: 'button', 'aria-label': 'Yanıtı iptal et', onclick: () => { S.replyTo = null; renderReplyBar(); } }, icon('x', 16)));
}
function startReply(m) { S.replyTo = m; renderReplyBar(); $('#input').focus(); }

function renderPending() {
  const box = $('#pending');
  box.classList.toggle('hidden', !S.pending.length);
  fill(box, S.pending.map((p) => h('div', { class: 'chip' + (p.status === 'error' ? ' error' : '') + (p.spoiler ? ' spoilered' : ''), title: p.error || p.file.name },
    h('div', { class: 'thumb' }, p.preview ? h('img', { src: p.preview, alt: '' }) : icon('file', 40)),
    h('span', {}, p.file.name),
    h('div', { class: 'chip-tools' },
      p.preview ? h('button', { class: 'icon-btn small', type: 'button', 'data-tip': p.spoiler ? 'Spoiler kaldır' : 'Spoiler olarak işaretle', onclick: () => { p.spoiler = !p.spoiler; renderPending(); } }, '👁') : null,
      h('button', { class: 'icon-btn small', type: 'button', 'data-tip': 'Kaldır', onclick: () => { S.pending = S.pending.filter((x) => x !== p); renderPending(); } }, icon('trash', 14))),
    p.status === 'uploading' ? h('div', { class: 'bar' }, h('i', { style: `width:${Math.round(p.progress * 100)}%` })) : null)));
}
function addFiles(files) {
  for (const file of files) {
    if (S.pending.length >= 10) { toast('Bir mesaja en fazla 10 dosya eklenebilir.'); break; }
    const p = { file, status: 'uploading', progress: 0, spoiler: false, preview: file.type.startsWith('image/') ? URL.createObjectURL(file) : null };
    S.pending.push(p);
    uploadFile(file, (x) => { p.progress = x; const bar = $$('#pending .chip')[S.pending.indexOf(p)]?.querySelector('.bar i'); if (bar) bar.style.width = Math.round(x * 100) + '%'; })
      .then((r) => { p.status = 'done'; p.result = r; renderPending(); })
      .catch((e) => { p.status = 'error'; p.error = e.message; toast(`${file.name}: ${e.message}`); renderPending(); });
  }
  renderPending();
}
function submitMessage() {
  const input = $('#input');
  const text = input.value.trim();
  if (S.pending.some((p) => p.status === 'uploading')) { toast('Dosyalar yükleniyor, biraz bekle…', 'info'); return; }
  const attachments = S.pending.filter((p) => p.status === 'done').map((p) => ({ ...p.result, spoiler: p.spoiler }));
  if (!text && !attachments.length) return;
  if (text.length > 4000) { toast(`Mesaj çok uzun (${text.length}/4000).`); return; }
  if (S.ws?.readyState !== 1) { toast('Bağlantı yok, mesaj gönderilemedi.'); return; }
  send({ type: 'send', convoId: S.convoId, text, attachments, replyTo: S.replyTo?.convoId === S.convoId ? S.replyTo.id : null });
  input.value = ''; autoGrow(); saveDraft();
  S.pending = []; S.replyTo = null; renderPending(); renderReplyBar(); hideMentionPop();
  S.lastTypingSent = 0;
  S.newSepFor.delete(S.convoId);
}
function autoGrow() { const t = $('#input'); t.style.height = 'auto'; t.style.height = Math.min(innerHeight * 0.5, t.scrollHeight) + 'px'; }

// Düzenleme
function startEdit(id) {
  const list = S.messages.get(S.convoId) || [];
  const m = list.find((x) => x.id === id);
  if (!m || m.userId !== S.me.id) return;
  S.editingId = id;
  const i = list.indexOf(m);
  const node = $(`#messages [data-id="${id}"]`);
  node?.replaceWith(messageNode(m, list[i - 1]));
  const ta = $(`#messages [data-id="${id}"] .edit-box textarea`);
  if (ta) { ta.focus(); ta.setSelectionRange(ta.value.length, ta.value.length); ta.style.height = ta.scrollHeight + 'px'; }
}
function stopEdit(save) {
  const id = S.editingId; if (!id) return;
  const ta = $(`#messages [data-id="${id}"] .edit-box textarea`);
  const list = S.messages.get(S.convoId) || [];
  const m = list.find((x) => x.id === id);
  if (save && ta && m) {
    const v = ta.value.trim();
    if (!v && !m.attachments.length) { S.editingId = null; deleteMessage(m); renderMessages({}); return; }
    if (v !== m.text) send({ type: 'edit', id, text: v });
  }
  S.editingId = null;
  if (m) { const i = list.indexOf(m); $(`#messages [data-id="${id}"]`)?.replaceWith(messageNode(m, list[i - 1])); }
  $('#input').focus();
}
function editBox(m) {
  const ta = h('textarea', { rows: 1 }, m.text);
  ta.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); stopEdit(false); }
    else if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); stopEdit(true); }
  });
  ta.addEventListener('input', () => { ta.style.height = 'auto'; ta.style.height = ta.scrollHeight + 'px'; });
  return h('div', { class: 'edit-box' }, ta, h('small', {}, 'İptal için ', h('button', { class: 'link-btn', type: 'button', onclick: () => stopEdit(false) }, 'Esc'), ' · kaydetmek için ', h('button', { class: 'link-btn', type: 'button', onclick: () => stopEdit(true) }, 'Enter')));
}

// @bahsetme önerileri
let mentionState = null;
function hideMentionPop() { mentionState = null; $('#mention-pop').classList.add('hidden'); }
function updateMentionPop() {
  const ta = $('#input');
  const before = ta.value.slice(0, ta.selectionStart);
  const m = /(^|\s)@([^\s@]{0,24})$/.exec(before);
  const c = current();
  if (!m || !c) return hideMentionPop();
  const q = nameKey(m[2]);
  const users = c.members.filter((id) => id !== S.me.id).map(user).filter((u) => nameKey(u.name).startsWith(q)).slice(0, 8);
  if (!users.length) return hideMentionPop();
  mentionState = { start: before.length - m[2].length - 1, users, sel: Math.min(mentionState?.sel || 0, users.length - 1) };
  drawMentionPop();
}
function drawMentionPop() {
  const pop = $('#mention-pop');
  pop.classList.remove('hidden');
  fill(pop, h('div', { class: 'mp-title' }, 'Üyeler'), mentionState.users.map((u, i) => h('div', { class: 'mp-item' + (i === mentionState.sel ? ' sel' : ''), onmousedown: (e) => { e.preventDefault(); pickMention(u); } },
    av(u, 24, { ring: 'var(--bg-1)' }), h('b', {}, u.name), h('small', { style: 'color:var(--muted);margin-left:auto' }, '@' + u.name))));
}
function pickMention(u) {
  const ta = $('#input');
  const v = ta.value;
  const end = ta.selectionStart;
  ta.value = v.slice(0, mentionState.start) + '@' + u.name + ' ' + v.slice(end);
  const pos = mentionState.start + u.name.length + 2;
  ta.setSelectionRange(pos, pos);
  hideMentionPop(); autoGrow(); ta.focus();
}

// ================= Gruplar =================
function friendPicker({ title, subtitle, exclude = [], okLabel, onOk, withName }) {
  const friends = [...S.friends.entries()].filter(([id, f]) => f.relation === 'friend' && !exclude.includes(id)).map(([id]) => user(id)).sort((a, b) => a.name.localeCompare(b.name, 'tr'));
  const sel = new Set();
  const search = h('input', { type: 'text', placeholder: 'Arkadaşının kullanıcı adını yaz' });
  const chips = h('div', { class: 'pick-chips' });
  const list = h('div', { class: 'pick-list' });
  const name = withName ? h('input', { type: 'text', maxlength: 40, placeholder: 'Grup adı (isteğe bağlı)' }) : null;
  const draw = () => {
    fill(chips, [...sel].map((id) => h('span', { class: 'pchip', onclick: () => { sel.delete(id); draw(); } }, user(id).name, ' ✕')), search);
    const f = nameKey(search.value.trim());
    const rows = friends.filter((u) => nameKey(u.name).includes(f));
    fill(list, rows.length ? rows.map((u) => h('div', { class: 'pick-row' + (sel.has(u.id) ? ' sel' : ''), onclick: () => { if (sel.has(u.id)) sel.delete(u.id); else if (sel.size < 9) sel.add(u.id); else toast('Bir grupta en fazla 10 kişi olabilir.'); draw(); search.focus(); } },
      av(u, 32, { ring: 'var(--bg-2)' }), h('span', { class: 'grow' }, u.name), h('span', { class: 'checkbox' }, icon('check', 16))))
      : h('div', { class: 'empty-state', style: 'padding:20px' }, friends.length ? 'Bu isimde arkadaş yok.' : 'Önce arkadaş eklemen gerekiyor.'));
  };
  search.addEventListener('input', draw);
  draw();
  modal({ title, subtitle, body: [chips, list, name], actions: [{ label: okLabel, kind: 'primary', onClick: () => { if (!sel.size) { toast('En az bir arkadaş seç.'); return false; } onOk([...sel], name?.value); } }] });
}
function newGroupDialog() {
  friendPicker({ title: 'Arkadaş seç', subtitle: 'En fazla 9 arkadaş daha ekleyebilirsin.', okLabel: 'Grup mesajı oluştur', withName: true,
    onOk: (ids, name) => send({ type: 'createGroup', userIds: ids, name, forceGroup: ids.length > 1 || !!name }) });
}
function groupAddDialog(c) {
  friendPicker({ title: `${convoTitle(c)} grubuna arkadaş ekle`, subtitle: `Bu grupta ${c.members.length} kişi var.`, exclude: c.members, okLabel: 'Ekle', onOk: (ids) => send({ type: 'groupAdd', convoId: c.id, userIds: ids }) });
}
function imagePicker(initialUrl, placeholder) {
  let value = initialUrl || null;
  const preview = h('div', { class: 'preview' });
  const input = h('input', { type: 'file', accept: 'image/*', hidden: true });
  const status = h('small', { style: 'color:var(--muted)' });
  const show = () => fill(preview, value ? h('img', { src: abs(value), alt: '' }) : placeholder);
  preview.addEventListener('click', () => input.click());
  input.addEventListener('change', async () => {
    const f = input.files[0]; if (!f) return;
    status.textContent = 'Yükleniyor…';
    try { value = (await uploadFile(f)).url; status.textContent = ''; show(); } catch (e) { status.textContent = e.message; }
  });
  show();
  return { el: h('div', { class: 'pick-image' }, preview, h('div', { style: 'display:flex;flex-direction:column;gap:6px;align-items:flex-start' },
    h('div', { style: 'display:flex;gap:6px' }, h('button', { class: 'btn small primary', type: 'button', onclick: () => input.click() }, 'Resim yükle'), h('button', { class: 'btn small', type: 'button', onclick: () => { value = null; show(); } }, 'Kaldır')), status), input),
  get value() { return value; } };
}
function editGroup(c) {
  if (c.kind !== 'group') return;
  const name = h('input', { type: 'text', maxlength: 40, value: c.name || '', placeholder: convoTitle(c) });
  const pic = imagePicker(c.icon, icon('group', 36));
  modal({ title: 'Grubu düzenle', body: [pic.el, h('label', {}, h('span', {}, 'Grup adı'), name)], actions: [{ label: 'Vazgeç' }, { label: 'Kaydet', kind: 'primary', onClick: () => send({ type: 'groupEdit', convoId: c.id, name: name.value, icon: pic.value }) }] });
}
async function leaveGroup(c) {
  if (await confirmBox(`'${convoTitle(c)}' grubundan ayrıl`, 'Bu gruptan ayrılmak istediğine emin misin? Biri seni tekrar eklemedikçe geri dönemezsin.', 'Gruptan ayrıl')) send({ type: 'groupLeave', convoId: c.id });
}

// ================= Durum menüsü =================
function statusMenu(anchor) {
  const me = S.me;
  const opt = (st, desc) => h('button', { class: 'menu-item', type: 'button', onclick: () => { closePopover(); send({ type: 'setStatus', status: st }); } },
    statusIco(st === 'invisible' ? 'offline' : st), h('div', {}, h('div', {}, STATUS_LABEL[st]), desc ? h('small', {}, desc) : null));
  popover(anchor, h('div', { class: 'menu status-menu' },
    h('div', { class: 'mini-profile', style: 'width:auto;margin:-6px -6px 6px' }, profileCard(me, { mini: true })),
    opt('online'), opt('idle'), opt('dnd', 'Masaüstü bildirimlerini ve sesleri kapatır'), opt('invisible', 'Çevrimdışı görünürsün ama Muhabbet\'in tüm özelliklerini kullanabilirsin'),
    h('div', { class: 'menu-sep' }),
    h('button', { class: 'menu-item', type: 'button', onclick: () => { closePopover(); customStatusDialog(); } }, h('span', {}, me.customStatus ? 'Özel durumu düzenle' : 'Özel durum ayarla'), h('span', {}, '💬')),
  ), { place: 'top', align: 'start' });
}
function customStatusDialog() {
  const input = h('input', { type: 'text', maxlength: 80, value: S.me.customStatus || '', placeholder: 'Bugün neler oluyor?' });
  const emojiBtn = h('button', { class: 'icon-btn', type: 'button', style: 'font-size:20px', onclick: (e) => openEmojiPicker(e.currentTarget, (em) => { input.value = em + ' ' + input.value.replace(/^\p{Extended_Pictographic}\s?/u, ''); input.focus(); }, { place: 'bottom', align: 'start' }) }, '😀');
  modal({ title: 'Özel durum ayarla', subtitle: 'Arkadaşların bunu adının altında görür.',
    body: [h('label', {}, h('span', {}, 'Durum yazın'), h('div', { style: 'display:flex;gap:6px;align-items:center' }, emojiBtn, input))],
    actions: [S.me.customStatus ? { label: 'Temizle', onClick: () => send({ type: 'setStatus', customStatus: '' }) } : null, 'spacer', { label: 'Vazgeç' }, { label: 'Kaydet', kind: 'primary', onClick: () => send({ type: 'setStatus', customStatus: input.value }) }].filter(Boolean) });
}

// ================= Ayarlar =================
// Anahtar gibi çalışan düğme. onChange false dönerse ya da atarsa değer geri alınır.
function toggleSwitch(on, onChange, { disabled = false } = {}) {
  const sync = () => { b.classList.toggle('on', on); b.setAttribute('aria-checked', String(on)); };
  const b = h('button', { class: 'toggle' + (on ? ' on' : ''), type: 'button', role: 'switch', 'aria-checked': String(on), disabled,
    onclick: async () => {
      on = !on; sync();
      let ok; try { ok = await onChange(on); } catch { ok = false; }
      if (ok === false) { on = !on; sync(); }
    } });
  return b;
}
const settingRow = (title, hint, control) => h('div', { class: 's-row' }, h('div', { class: 's-text' }, h('b', {}, title), hint ? h('small', {}, hint) : null), control);

function openSettings(section = 'profile') {
  const root = $('#settings-root');
  const body = h('div', { class: 's-body' });
  const navBtns = {};
  const close = () => { const el = root.firstChild; if (!el) return; el.classList.add('closing'); setTimeout(() => fill(root), 200); document.removeEventListener('keydown', onKey); };
  const onKey = (e) => { if (e.key === 'Escape' && !$('.modal-back') && !$('.popover')) close(); };
  document.addEventListener('keydown', onKey);
  const go = (s) => { for (const [k, b] of Object.entries(navBtns)) b.classList.toggle('active', k === s); fill(body, SECTIONS[s]()); };
  const SECTIONS = {
    profile: () => {
      let color = S.me.color;
      const pic = imagePicker(S.me.avatar, initials(S.me.name));
      const about = h('textarea', { class: 'field-input', rows: 4, maxlength: 190, placeholder: 'Kendinden biraz bahset' }, S.me.about || '');
      const sw = h('div', { class: 'swatches' });
      const preview = h('div', { class: 's-preview' });
      const drawPrev = () => fill(preview, profileCard({ ...S.me, color, avatar: pic.value, about: about.value }));
      const drawSw = () => fill(sw, COLORS.map((c) => h('button', { class: 'swatch' + (c === color ? ' selected' : ''), type: 'button', style: `background:${c}`, 'aria-label': c, onclick: () => { color = c; drawSw(); drawPrev(); } })));
      drawSw(); drawPrev();
      about.addEventListener('input', drawPrev);
      new MutationObserver(drawPrev).observe(pic.el.querySelector('.preview'), { childList: true });
      return h('div', { class: 's-section' }, h('h2', {}, 'Profilim'),
        h('div', { style: 'display:grid;grid-template-columns:1fr 300px;gap:24px;align-items:start' },
          h('div', { style: 'display:flex;flex-direction:column;gap:18px' },
            h('div', { class: 'field' }, h('span', {}, 'Profil resmi'), pic.el),
            h('div', { class: 'field' }, h('span', {}, 'Profil rengi'), sw),
            h('label', {}, h('span', {}, 'Hakkımda'), about),
            h('div', {}, h('button', { class: 'btn primary', type: 'button', onclick: () => { send({ type: 'updateProfile', color, avatar: pic.value, about: about.value }); toast('Profil kaydedildi.', 'ok'); } }, 'Değişiklikleri kaydet'))),
          h('div', { class: 'field' }, h('span', {}, 'Önizleme'), preview)));
    },
    sound: () => h('div', { class: 's-section' }, h('h2', {}, 'Ses'),
      h('div', { class: 's-card' }, settingRow('Sesler', 'Mesaj ve arkadaşlık sesleri.',
        toggleSwitch(S.prefs.sounds, (v) => { S.prefs.sounds = v; setSoundsEnabled(v); savePrefs(); if (v) sounds.message(); })))),
    notify: () => h('div', { class: 's-section' }, h('h2', {}, 'Bildirimler'),
      h('div', { class: 's-card' }, settingRow('Masaüstü bildirimleri', 'Pencere arka plandayken yeni mesajları bildir.',
        toggleSwitch(S.prefs.notify, async (v) => {
          if (v && !isTauri && 'Notification' in window && Notification.permission !== 'granted') { const p = await Notification.requestPermission().catch(() => 'denied'); if (p !== 'granted') toast('Bildirim izni verilmedi.'); }
          S.prefs.notify = v; savePrefs();
        }))),
      h('div', { class: 's-card' }, h('div', { class: 's-row' }, h('div', { class: 's-text' }, h('b', {}, 'Kısayollar'), h('small', {}, 'Ctrl+K hızlı geçiş · Yukarı ok son mesajını düzenle · Esc yanıtı/düzenlemeyi iptal et · Shift+Enter yeni satır'))))),
    server: () => h('div', { class: 's-section' }, h('h2', {}, 'Sunucu adresi'),
      h('div', { class: 's-card' }, settingRow('Bağlı sunucu', hostLabel(),
        h('button', { class: 'btn small', type: 'button', onclick: () => openServerDialog({ onApply: close }) }, 'Değiştir')))),
    account: () => {
      // Anahtar varsayılan olarak gizli; Kopyala gizliyken de gerçek anahtarı kopyalar.
      const keyInput = h('input', { type: 'password', readonly: true, value: S.recoveryKey, placeholder: 'Bu bilgisayarda kayıtlı anahtar yok.', spellcheck: 'false', autocomplete: 'off', 'aria-label': 'Anahtarın' });
      const reveal = h('button', { class: 'btn small', type: 'button', disabled: !S.recoveryKey,
        onclick: () => { const show = keyInput.type === 'password'; keyInput.type = show ? 'text' : 'password'; reveal.textContent = show ? 'Gizle' : 'Göster'; } }, 'Göster');
      const copy = h('button', { class: 'btn small', type: 'button', disabled: !S.recoveryKey,
        onclick: () => navigator.clipboard.writeText(S.recoveryKey).then(() => toast('Kopyalandı.', 'ok')).catch(() => { keyInput.type = 'text'; reveal.textContent = 'Gizle'; keyInput.select(); toast('Kopyalanamadı. Anahtarı elle seçip kopyala.'); }) }, 'Kopyala');
      const rotate = h('button', { class: 'btn small danger', type: 'button', onclick: async () => {
        if (!await confirmBox('Yeni anahtar oluştur', 'Eski anahtarın çalışmaz olur. Başka bilgisayarlarda yeni anahtarla girmen gerekir.', 'Oluştur')) return;
        rotate.disabled = true;
        try {
          const r = await api('/api/me/recovery-key', { method: 'POST', token: S.token });
          S.recoveryKey = r.recoveryKey; // sunucuda döndü: kaydedilemese de ekranda dursun
          if (root.contains(body) && navBtns.account.classList.contains('active')) go('account');
          try { await sessions.saveKey(S.base, r.recoveryKey); toast('Yeni anahtar kaydedildi.', 'ok'); }
          catch (x) { toast(x.message + ' Yeni anahtarını kopyalayıp bir yere kaydet.'); }
        } catch (x) { toast(errorText(x)); rotate.disabled = false; }
      } }, 'Yeni anahtar oluştur');
      return h('div', { class: 's-section' }, h('h2', {}, 'Hesabım'),
        h('div', { class: 's-card' }, h('div', { class: 's-text' }, h('b', {}, 'Başka bilgisayarda aç'), h('small', {}, 'Bu anahtarla başka bir bilgisayarda hesabına girersin. Kimseyle paylaşma.')),
          h('div', { class: 'key-box' }, keyInput, reveal, copy)),
        h('div', { class: 's-card' }, settingRow('Yeni anahtar oluştur', 'Eski anahtar çalışmaz olur; açık oturumların devam eder.', rotate)));
    },
    updates: () => {
      const status = h('p', { class: 's-status' });
      const action = h('div', { style: 'display:flex;gap:10px;align-items:center;flex-wrap:wrap' });
      const bar = h('progress', { class: 'u-progress hidden', max: 100, value: U.percent });
      const versionEl = h('small', {}, U.current ? 'Sürüm ' + U.current : '');
      if (!U.current) loadCurrentVersion().then((v) => { if (v) versionEl.textContent = 'Sürüm ' + v; });
      const say = (text, bad) => { status.textContent = text; status.classList.toggle('bad', !!bad); };
      const check = h('button', { class: 'btn small', type: 'button' }, 'Denetle');
      const offer = (update) => {
        say('Yeni sürüm hazır: ' + update.version);
        const install = h('button', { class: 'btn primary small', type: 'button', onclick: async () => {
          if (U.installing) return;
          install.disabled = true; check.disabled = true; bar.classList.remove('hidden');
          say(`Muhabbet ${update.version} indiriliyor…`);
          const res = await runInstall(update.version, update.channel);
          bar.classList.add('hidden'); install.disabled = false; check.disabled = false;
          say(res.text, !res.ok);
        } }, 'Şimdi güncelle');
        fill(action, install);
      };
      check.addEventListener('click', async () => {
        check.disabled = true; fill(action); say('Denetleniyor…');
        const r = await checkUpdate();
        check.disabled = false;
        if (r.error) say(CHECK_FAILED, true);
        else if (r.update) offer(r.update);
        else say('Muhabbet güncel.');
      });
      if (U.pending) offer(U.pending);
      return h('div', { class: 's-section' }, h('h2', {}, 'Güncellemeler'),
        h('div', { class: 's-card' },
          settingRow('Muhabbet', null, check), versionEl, action, bar, status,
          settingRow('Beta güncellemeleri', 'Denenmemiş sürümleri de al. Kararsız olabilir.',
            toggleSwitch(channel() === 'beta', (on) => {
              try { localStorage.setItem(BETA_KEY, on ? 'true' : 'false'); } catch { toast('Ayar kaydedilemedi.'); return false; }
              U.pending = null; hideBanner(); fill(action); say('');
              toast(on ? 'Beta güncellemeleri açık. Yeni sürüm için Denetle\'ye bas.' : 'Beta güncellemeleri kapalı.', 'info');
              return true;
            }))));
    },
    startup: () => {
      const slot = h('div', {}, toggleSwitch(false, () => true, { disabled: true }));
      const status = h('p', { class: 's-status' });
      invoke('get_start_at_login').then((on) => { if (slot.isConnected) fill(slot, toggleSwitch(!!on, async (v) => {
        try { await invoke('set_start_at_login', { enabled: v }); return true; }
        catch (err) { console.warn('set_start_at_login', err); toast('Başlangıç ayarı değiştirilemedi.'); return false; }
      })); }).catch((err) => { console.warn('get_start_at_login', err); status.textContent = 'Başlangıç ayarı okunamadı.'; status.classList.add('bad'); });
      return h('div', { class: 's-section' }, h('h2', {}, 'Başlangıçta aç'),
        h('div', { class: 's-card' }, settingRow('Başlangıçta aç', 'Bilgisayar açılınca Muhabbet kendiliğinden başlasın.', slot), status));
    },
  };
  const navBtn = (k, label) => (navBtns[k] = h('button', { type: 'button', onclick: () => go(k) }, label));
  // Sunucu adresi, güncellemeler ve başlangıçta açma yalnızca masaüstünde vardır.
  fill(root, h('div', { class: 'settings' },
    h('div', { class: 's-nav' }, h('div', {}, h('h5', {}, 'Kullanıcı ayarları'),
      navBtn('profile', 'Profilim'), navBtn('sound', 'Ses'), navBtn('notify', 'Bildirimler'),
      isTauri ? navBtn('server', 'Sunucu adresi') : null, navBtn('account', 'Hesabım'),
      isTauri ? navBtn('updates', 'Güncellemeler') : null, isTauri ? navBtn('startup', 'Başlangıçta aç') : null,
      h('div', { class: 'sep' }), h('button', { type: 'button', class: 'danger', onclick: async () => { if (await confirmBox('Çıkış yap', 'Çıkış yapmak istediğine emin misin? Anahtarın bu bilgisayarda kalır.', 'Çıkış yap')) { close(); logout(); } } }, 'Çıkış'),
      h('div', { class: 'sep' }), h('small', { style: 'color:var(--faint);padding:0 10px;font-size:12px' }, 'Muhabbet', h('br'), S.base))),
    body,
    h('div', { class: 's-close' }, h('button', { type: 'button', onclick: close, 'aria-label': 'Kapat' }, icon('x', 18)), h('small', {}, 'ESC'))));
  go(navBtns[section] ? section : 'profile');
}

// ================= Güncellemeler (masaüstü) =================
const CHECK_FAILED = 'Güncellemeler denetlenemedi. İnternete bağlanınca tekrar dene.';
const UPDATE_CHECK_TIMEOUT_MS = 20000;
const U = { current: '', pending: null, installing: false, percent: 0 };
const safeLocal = () => { try { return localStorage; } catch { return null; } };
const channel = () => updateChannel(safeLocal());
function setProgress(p) { U.percent = p; for (const el of $$('.u-progress')) el.value = p; }
if (isTauri) Promise.resolve(window.__TAURI__.event?.listen?.('ghostchat:update-progress', (e) => setProgress(Number(e.payload) || 0))).catch(() => {});
async function loadCurrentVersion() {
  try { const v = await window.__TAURI__.app?.getVersion?.(); if (v) U.current = String(v); } catch {}
  return U.current;
}
// {error} | {update: {version, channel}} | {upToDate}
async function checkUpdate() {
  const ch = channel();
  let r;
  try { r = await invoke('check_for_update', { channel: ch }); } catch (err) { console.warn('check_for_update', err); r = err instanceof Error ? err : new Error(String(err)); }
  if (r instanceof Error) return { error: true };
  if (r?.currentVersion) U.current = String(r.currentVersion);
  return gateAction(r) === 'install' ? { update: { version: r.version, channel: ch } } : { upToDate: true };
}
// Her zaman {ok, text} döner: başarıyla bitip uygulama yeniden başlamadıysa da (ok: true).
async function runInstall(version, ch) {
  U.installing = true; setProgress(0);
  try {
    await invoke('install_update', { expectedVersion: version, channel: ch });
    return { ok: true, text: 'Güncelleme yüklendi. Muhabbet\'i kapatıp yeniden aç.' };
  } catch (err) { console.warn('install_update', err); return { ok: false, text: updateErrorText(err) }; }
  finally { U.installing = false; }
}
// Açılışta zorunlu: bir sürüm varsa yüklenmeden uygulama açılmaz. Başarısız yükleme
// "Tekrar dene" bekler; başarısız denetim uygulamanın açılmasını engellemez.
async function updateGate() {
  const gate = $('#update-gate');
  for (;;) {
    splash(true, 'Güncellemeler denetleniyor…');
    const ch = channel();
    let r;
    // Denetim süre sınırlı; yükleme (install_update) sınırsızdır. Süre dolarsa Error yolu: toast + devam.
    let timer;
    const timeout = new Promise((resolve) => { timer = setTimeout(() => resolve(new Error('check timeout')), UPDATE_CHECK_TIMEOUT_MS); });
    try { r = await Promise.race([invoke('check_for_update', { channel: ch }), timeout]); } catch (err) { console.warn('check_for_update', err); r = err instanceof Error ? err : new Error(String(err)); }
    clearTimeout(timer);
    // Başarısız yüklemeden sonra yeniden denetim de başarısız olursa eski sürümle devam edilir: bilerek (denetim başarısızsa devam).
    if (gateAction(r) !== 'install') {
      if (r instanceof Error) toast(CHECK_FAILED);
      else if (r?.currentVersion) U.current = String(r.currentVersion);
      gate.classList.add('hidden');
      return;
    }
    if (r.currentVersion) U.current = String(r.currentVersion);
    const version = r.version ?? '';
    $('#update-gate-title').textContent = 'Güncelleme gerekli';
    $('#update-gate-text').textContent = `Muhabbet ${version} indiriliyor…`;
    $('#update-gate-bar').classList.remove('hidden');
    $('#update-gate-retry').classList.add('hidden');
    gate.classList.remove('hidden');
    const res = await runInstall(version, ch);
    $('#update-gate-text').textContent = res.text;
    $('#update-gate-bar').classList.add('hidden');
    $('#update-gate-retry').classList.remove('hidden');
    await new Promise((resolve) => $('#update-gate-retry').addEventListener('click', resolve, { once: true }));
  }
}
function showBanner(update) {
  U.pending = update;
  $('#update-banner-text').textContent = 'Yeni sürüm hazır: ' + update.version;
  $('#update-banner-install').disabled = false;
  $('#update-banner').classList.remove('hidden');
}
function hideBanner() { $('#update-banner').classList.add('hidden'); }
$('#update-banner-install').addEventListener('click', async () => {
  const u = U.pending; if (!u || U.installing) return;
  const btn = $('#update-banner-install'); btn.disabled = true;
  $('#update-banner-text').textContent = `Muhabbet ${u.version} indiriliyor…`;
  $('#update-banner-bar').classList.remove('hidden');
  const res = await runInstall(u.version, u.channel);
  $('#update-banner-bar').classList.add('hidden');
  $('#update-banner-text').textContent = 'Yeni sürüm hazır: ' + u.version;
  btn.disabled = false;
  toast(res.text, res.ok ? 'ok' : 'error');
});
// Başlangıçtan 8 sn sonra, sonra 6 saatte bir.
function startUpdateChecks() {
  if (!isTauri) return;
  const run = async () => {
    if (U.installing) return;
    const r = await checkUpdate();
    if (r.update && U.pending?.version !== r.update.version) showBanner(r.update);
  };
  setTimeout(() => { run(); setInterval(run, 6 * 60 * 60 * 1000); }, 8000);
}

// ================= Hızlı geçiş (Ctrl+K) =================
function quickSwitcher() {
  const input = h('input', { type: 'text', class: 'qs-input', placeholder: 'Nereye gitmek istersin?' });
  const list = h('div', { class: 'qs-list' });
  let sel = 0, items = [];
  let closeFn;
  const go = (it) => { closeFn(); it.go(); };
  const draw = () => {
    const f = nameKey(input.value.trim());
    const convos = visibleConvos().map((c) => ({ label: convoTitle(c), node: convoAvatar(c, 24), hint: c.kind === 'group' ? 'Grup' : 'Özel mesaj', go: () => openConvo(c.id) }));
    const friends = [...S.friends.entries()].filter(([id, x]) => x.relation === 'friend' && ![...S.convos.values()].some((c) => c.kind === 'dm' && !c.hidden && c.members.includes(id)))
      .map(([id]) => ({ label: user(id).name, node: av(user(id), 24, { ring: 'var(--bg-2)' }), hint: 'Arkadaş', go: () => openDmWith(id) }));
    items = [...convos, ...friends].filter((x) => nameKey(x.label).includes(f)).slice(0, 12);
    sel = Math.min(sel, Math.max(0, items.length - 1));
    fill(list, items.length ? items.map((it, i) => h('div', { class: 'qs-row' + (i === sel ? ' sel' : ''), onclick: () => go(it), onmouseenter: () => { sel = i; draw(); } }, it.node, h('b', {}, it.label), h('small', {}, it.hint)))
      : h('div', { class: 'empty-state', style: 'padding:20px' }, 'Sonuç yok.'));
  };
  input.addEventListener('input', () => { sel = 0; draw(); });
  input.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); sel = Math.min(sel + 1, items.length - 1); draw(); }
    if (e.key === 'ArrowUp') { e.preventDefault(); sel = Math.max(sel - 1, 0); draw(); }
    if (e.key === 'Enter' && items[sel]) { e.preventDefault(); go(items[sel]); }
  });
  draw();
  closeFn = modal({ body: [h('div', { style: 'font-size:12px;color:var(--muted);font-weight:700;text-transform:uppercase' }, 'Sohbet bul ya da başlat'), input, list] });
}

// ================= Giriş / Kayıt =================
// Şifre yok: kayıt yalnızca bir ad ister; başka bilgisayarda "Hesabım var" anahtarla girer.
let keyMode = false;
function hostLabel() {
  if (isTauri && S.base === S.localBase) return 'Bu bilgisayar';
  try { return new URL(S.base).host; } catch { return S.base; }
}
function showLogin(error) {
  splash(false);
  $('#key-tip')?.remove();
  $('#app').classList.add('hidden');
  $('#login').classList.remove('hidden');
  $('#invite-field').classList.toggle('hidden', !S.info?.inviteRequired);
  $('#saved-account').classList.toggle('hidden', !S.recoveryKey);
  // Tarayıcıda sunucu sayfanın kendisidir; adres satırı yalnızca masaüstünde.
  $('#auth-server-line').classList.toggle('hidden', !isTauri);
  if (isTauri) $('#auth-server-host').textContent = 'Sunucu: ' + hostLabel();
  setAuthMode(keyMode);
  $('#auth-error').textContent = error || '';
  if (!$('#auth-colors').childElementCount) {
    let color = COLORS[Math.floor(Math.random() * COLORS.length)];
    const draw = () => fill($('#auth-colors'), COLORS.map((c) => h('button', { class: 'swatch' + (c === color ? ' selected' : ''), type: 'button', style: `background:${c}`, 'aria-label': c, onclick: () => { color = c; $('#auth-colors').dataset.color = c; draw(); } })));
    $('#auth-colors').dataset.color = color; draw();
  }
  setTimeout(() => (keyMode ? $('#auth-key') : $('#auth-name')).focus(), 50);
}
function setAuthMode(byKey) {
  keyMode = byKey;
  $('#auth-title').textContent = byKey ? 'Tekrar hoş geldin!' : 'Muhabbet\'e hoş geldin!';
  $('#auth-sub').textContent = byKey ? 'Anahtarınla hesabına gir.' : 'Adını yaz, hemen başla.';
  $('#register-fields').classList.toggle('hidden', byKey);
  $('#key-fields').classList.toggle('hidden', !byKey);
  $('#auth-submit').textContent = byKey ? 'Gir' : 'Başla';
  $('#auth-switch').textContent = byKey ? 'Yeni hesap aç' : 'Hesabım var';
  $('#auth-error').textContent = '';
}
$('#auth-switch').addEventListener('click', () => { setAuthMode(!keyMode); (keyMode ? $('#auth-key') : $('#auth-name')).focus(); });
$('#auth-form').addEventListener('submit', async (e) => {
  e.preventDefault();
  const btn = $('#auth-submit'); const err = $('#auth-error');
  const fail = (m) => { err.textContent = m; void err.offsetWidth; err.classList.add('shake'); };
  err.textContent = ''; err.classList.remove('shake');
  btn.disabled = true;
  try {
    if (keyMode) {
      const key = $('#auth-key').value.trim();
      if (!key) return fail('Anahtarını yaz.');
      const r = await api('/api/recover', { method: 'POST', body: { key } });
      $('#auth-key').value = '';
      await enterAccount(r.token, key);
    } else {
      const name = $('#auth-name').value.trim();
      if (!name) return fail('Adını yaz.');
      const body = { name, color: $('#auth-colors').dataset.color };
      if (S.info?.inviteRequired) body.invite = $('#auth-invite').value.trim();
      const r = await api('/api/register', { method: 'POST', body });
      if (r.user?.name && r.user.name !== name) toast(`Bu ad alınmıştı, adın: ${r.user.name}`, 'info');
      S.keyTip = true;
      await enterAccount(r.token, r.recoveryKey);
    }
  } catch (x) { fail(errorText(x)); }
  finally { btn.disabled = false; }
});
// Kayıtlı anahtarla giriş: startSession anahtarı dener (429'da anahtar kalır).
$('#auth-saved').addEventListener('click', () => boot());
$('#auth-forget').addEventListener('click', async () => {
  if (!await confirmBox('Bu bilgisayardan unut', 'Anahtarını bir yere kaydetmediysen bu hesaba bir daha giremezsin.', 'Unut')) return;
  try { await sessions.clearKey(S.base); await sessions.clearToken(S.base); } catch (x) { toast(x.message); return; }
  S.recoveryKey = '';
  $('#saved-account').classList.add('hidden');
});
$('#auth-server-change').addEventListener('click', () => openServerDialog());
$('#splash-server').addEventListener('click', () => openServerDialog());

async function enterAccount(token, key) {
  bootRun++; clearTimeout(S.retryTimer); closeSocket();
  S.token = token; if (key) S.recoveryKey = key;
  S.me = null; S.view = 'friends'; S.convoId = null;
  try { await sessions.saveToken(S.base, token); if (key) await sessions.saveKey(S.base, key); } catch (x) { toast(x.message); }
  S.retry = 0; S.after4001 = false;
  splash(true, 'Bağlanılıyor…');
  connect();
}
async function logout(msg) {
  const t = S.token;
  bootRun++; clearTimeout(S.retryTimer); closeSocket();
  if (t) api('/api/logout', { method: 'POST', token: t }).catch(() => {});
  S.token = ''; S.me = null; S.view = 'friends'; S.convoId = null;
  try { await sessions.clearToken(S.base); } catch (x) { toast(x.message); }
  showLogin(msg);
}

// ================= Sunucu seçimi =================
function parseServerAddress(value) {
  const input = String(value || '').trim();
  if (!input) return { error: 'Bir sunucu adresi yaz.' };
  let url;
  try { url = new URL(/^[a-z][a-z\d+.-]*:\/\//i.test(input) ? input : 'https://' + input); } catch { return { error: 'Bu geçerli bir sunucu adresi değil.' }; }
  if (url.username || url.password || url.search || url.hash || (url.pathname !== '/' && url.pathname !== '')) return { error: 'Yalnızca sunucu adresini yaz; yol veya ek olmasın.' };
  if (/^(localhost|\[::1\]|127(?:\.\d{1,3}){3})$/.test(url.hostname)) return { error: 'Bu bilgisayardaki sunucu için "Bu bilgisayar"ı seç.' };
  if (url.protocol !== 'https:') return { error: 'Uzak sunucu adresi https:// ile başlamalı.' };
  return { base: url.origin };
}
// Splash, giriş ekranı ve Ayarlar → Sunucu adresi açar; onApply seçim kaydedilince çağrılır.
function openServerDialog({ onApply } = {}) {
  let saved = null;
  try { saved = localStorage.getItem(SERVER_KEY); } catch {}
  const input = h('input', { type: 'text', value: saved && saved !== LOCAL_SENTINEL ? saved : '', placeholder: 'https://sunucu.ornek.com', spellcheck: 'false', autocomplete: 'off' });
  const err = h('p', { class: 'form-error', role: 'alert' });
  const apply = (value) => {
    try { if (value == null) localStorage.removeItem(SERVER_KEY); else localStorage.setItem(SERVER_KEY, value); } catch {}
    onApply?.();
    boot();
  };
  const save = () => { const r = parseServerAddress(input.value); if (r.error) { err.textContent = r.error; return false; } apply(r.base); return true; };
  const close = modal({ title: 'Sunucu adresi', subtitle: 'Şu an: ' + hostLabel(),
    body: [h('label', {}, h('span', {}, 'Adres'), input), err],
    actions: [
      { label: 'Bu bilgisayar', onClick: () => apply(LOCAL_SENTINEL) },
      { label: 'Varsayılana dön', onClick: () => apply(null) },
      'spacer',
      { label: 'Vazgeç' },
      { label: 'Kaydet', kind: 'primary', onClick: save },
    ] });
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); if (save()) close(); } });
}

// ================= Açılış =================
// Sunucu: masaüstünde kayıtlı seçim (GhostChat kuralları), tarayıcıda sayfanın kendisi.
let bootRun = 0;
function currentBase() {
  if (!isTauri) return location.origin;
  let saved = null;
  try { saved = localStorage.getItem(SERVER_KEY); } catch {}
  return chooseServer(saved, S.localBase);
}
async function boot() {
  const run = ++bootRun;
  clearTimeout(S.retryTimer);
  closeSocket();
  const base = currentBase();
  if (base !== S.base) {
    S.base = base; S.me = null; S.view = 'friends'; S.convoId = null; S.recoveryKey = ''; S.info = null;
    S.users.clear(); S.friends.clear(); S.convos.clear(); S.messages.clear();
  }
  S.token = '';
  $('#splash-server').classList.add('hidden');
  if ($('#login').classList.contains('hidden')) splash(true, 'Bağlanılıyor…');
  const r = await startSession({ api, store: sessions, base });
  if (run !== bootRun) return;
  S.info = r.info || S.info;
  if (r.screen === 'app') {
    S.token = r.token; S.recoveryKey = r.recoveryKey || '';
    if (r.message) toast(r.message);
    splash(true, 'Bağlanılıyor…');
    // /api/me belirteci kabul ettiği hâlde soket 4001 ile kapattıysa döngüye
    // girmeyelim: init gelene kadar her denemede bekleme büyür.
    if (S.after4001) { S.retryTimer = setTimeout(() => { if (run === bootRun) connect(); }, backoff()); return; }
    S.retry = 0;
    connect();
    return;
  }
  S.after4001 = false;
  if (r.screen === 'login') {
    S.recoveryKey = r.recoveryKey || '';
    S.retry = 0; S.me = null; S.view = 'friends'; S.convoId = null;
    showLogin(r.message);
    return;
  }
  // 5.x sunucu (/api/info 404) ya da ulaşılamayan sunucu: kayıt formu gösterilmez.
  const old = r.screen === 'oldServer';
  $('#login').classList.add('hidden');
  splash(true, old ? 'Sunucu henüz Muhabbet\'e geçmedi. Güncellenince kendiliğinden bağlanacağım.' : 'Sunucuya ulaşılamıyor, yeniden deneniyor…');
  $('#splash-server').classList.toggle('hidden', !isTauri);
  S.retryTimer = setTimeout(() => { if (run === bootRun) boot(); }, old ? 30000 : backoff());
}
// ================= Olay bağlama =================
function rerenderAll() {
  renderConvoList(); renderMe();
  if (S.view === 'friends') renderFriends();
  else { renderTopbar(); renderSidePanel(); renderMessages({}); renderComposerState(); }
}
fill($('#nav-friends .nav-ico'), icon('friends', 24));
fill($('#friends-view .top-ico'), icon('friends', 24));
fill($('#new-group'), icon('plus', 18));
fill($('#attach-btn'), icon('plus', 20));
$('#nav-friends').addEventListener('click', () => showFriends());
$('#new-group').addEventListener('click', newGroupDialog);
$('#quick-switch').addEventListener('click', quickSwitcher);
for (const b of $$('#friend-tabs button')) b.addEventListener('click', () => { S.friendTab = b.dataset.tab; renderFriends(); });
$('#me-panel').addEventListener('click', (e) => statusMenu(e.currentTarget));
$('#btn-settings').addEventListener('click', () => openSettings());
$('#emoji-btn').addEventListener('click', (e) => openEmojiPicker(e.currentTarget, (em) => {
  const ta = $('#input'); const s = ta.selectionStart; ta.value = ta.value.slice(0, s) + em + ta.value.slice(ta.selectionEnd); ta.setSelectionRange(s + em.length, s + em.length); ta.focus(); autoGrow();
}, { keepOpen: false }));
$('#composer').addEventListener('submit', (e) => { e.preventDefault(); submitMessage(); });
$('#input').addEventListener('keydown', (e) => {
  if (mentionState) {
    if (e.key === 'ArrowDown') { e.preventDefault(); mentionState.sel = (mentionState.sel + 1) % mentionState.users.length; drawMentionPop(); return; }
    if (e.key === 'ArrowUp') { e.preventDefault(); mentionState.sel = (mentionState.sel - 1 + mentionState.users.length) % mentionState.users.length; drawMentionPop(); return; }
    if (e.key === 'Enter' || e.key === 'Tab') { e.preventDefault(); pickMention(mentionState.users[mentionState.sel]); return; }
    if (e.key === 'Escape') { e.preventDefault(); hideMentionPop(); return; }
  }
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); submitMessage(); return; }
  if (e.key === 'Escape' && S.replyTo) { S.replyTo = null; renderReplyBar(); return; }
  if (e.key === 'ArrowUp' && !e.target.value) {
    const mine = (S.messages.get(S.convoId) || []).filter((m) => m.userId === S.me.id && m.kind === 'text').pop();
    if (mine) { e.preventDefault(); startEdit(mine.id); }
  }
});
$('#input').addEventListener('input', () => {
  autoGrow(); updateMentionPop();
  if (Date.now() - S.lastTypingSent > 6000 && $('#input').value.trim()) { S.lastTypingSent = Date.now(); send({ type: 'typing', convoId: S.convoId }); }
});
$('#input').addEventListener('blur', () => setTimeout(hideMentionPop, 100));
$('#input').addEventListener('paste', (e) => { const f = [...(e.clipboardData?.files || [])]; if (f.length) { e.preventDefault(); addFiles(f); } });
$('#attach-btn').addEventListener('click', () => $('#file-input').click());
$('#file-input').addEventListener('change', (e) => { addFiles([...e.target.files]); e.target.value = ''; });
$('#messages').addEventListener('scroll', () => {
  const box = $('#messages');
  stickBottom = nearBottom();
  if (stickBottom && document.hasFocus() && !S.detached.has(S.convoId)) markRead(S.convoId);
  if (box.scrollTop < 200 && !S.loadingOlder && S.hasMore.get(S.convoId)) {
    const first = S.messages.get(S.convoId)?.[0];
    if (first) { S.loadingOlder = true; send({ type: 'history', convoId: S.convoId, before: first.id }); }
  }
});
window.addEventListener('focus', () => { if (S.view === 'convo' && nearBottom()) { markRead(S.convoId); renderConvoList(); updateTitle(); } });

let dragDepth = 0;
const chat = $('#chat');
chat.addEventListener('dragenter', (e) => { if (e.dataTransfer?.types.includes('Files') && !$('#composer').classList.contains('disabled')) { dragDepth++; $('#drop-hint').classList.remove('hidden'); } });
chat.addEventListener('dragleave', () => { if (--dragDepth <= 0) { dragDepth = 0; $('#drop-hint').classList.add('hidden'); } });
chat.addEventListener('dragover', (e) => e.preventDefault());
chat.addEventListener('drop', (e) => { e.preventDefault(); dragDepth = 0; $('#drop-hint').classList.add('hidden'); const f = [...(e.dataTransfer?.files || [])]; if (f.length && S.view === 'convo') addFiles(f); });

document.addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k' && S.me) { e.preventDefault(); quickSwitcher(); }
  if (e.key === 'Escape' && S.editingId) stopEdit(false);
  // yazmaya başlayınca kutuya odaklan
  if (S.view === 'convo' && !e.ctrlKey && !e.metaKey && !e.altKey && e.key.length === 1 && !/INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName) && !$('.modal-back') && !$('#settings-root').firstChild) $('#input').focus();
});

// Boşta algılama
let idleTimer = null, isIdle = false;
function activity() {
  if (isIdle) { isIdle = false; send({ type: 'idle', idle: false }); }
  clearTimeout(idleTimer);
  idleTimer = setTimeout(() => { isIdle = true; send({ type: 'idle', idle: true }); }, 10 * 60 * 1000);
}
for (const ev of ['mousemove', 'keydown', 'mousedown', 'wheel']) window.addEventListener(ev, activity, { passive: true });

// ================= Başlat =================
(async function start() {
  if (isTauri) {
    try { S.localBase = await invoke('api_base'); } catch { S.localBase = 'http://127.0.0.1:38241'; }
  }
  if (isTauri) await updateGate();
  boot();
  startUpdateChecks();
})();
