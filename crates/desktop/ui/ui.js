// Ortak arayüz yardımcıları
export const $ = (sel, root = document) => root.querySelector(sel);
export const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

export function h(tag, props = {}, ...children) {
  const el = tag === 'svg' || props?.svg ? document.createElementNS('http://www.w3.org/2000/svg', tag) : document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false || k === 'svg') continue;
    if (k === 'class') el.setAttribute('class', v);
    else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), v);
    else if (k === 'style') el.style.cssText = v;
    else if (k === 'html') el.innerHTML = v; // yalnızca sabit simgeler için
    else el.setAttribute(k, v === true ? '' : v);
  }
  append(el, children);
  return el;
}
function append(el, children) {
  for (const c of children.flat(Infinity)) if (c != null && c !== false) el.append(c.nodeType ? c : String(c));
}
export function fill(el, ...children) { el.replaceChildren(); append(el, children); return el; }

export const store = {
  get(k, d) { try { const v = localStorage.getItem(k); return v ? JSON.parse(v) : d; } catch { return d; } },
  set(k, v) { try { localStorage.setItem(k, JSON.stringify(v)); } catch {} },
  del(k) { try { localStorage.removeItem(k); } catch {} },
};

// ---------- Simgeler (kendi çizimimiz) ----------
const P = {
  friends: '<path d="M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8Zm7 0a3.5 3.5 0 1 0-1.8-6.5 5.9 5.9 0 0 1 0 6A3.5 3.5 0 0 0 16 11ZM2 19.5C2 16.5 5 14 9 14s7 2.5 7 5.5V21H2v-1.5Zm15.6 1.5h4.4v-1.3c0-2.4-2.1-4.4-5.1-4.9a6.8 6.8 0 0 1 .7 3v3.2Z"/>',
  phone: '<path d="M6.6 10.8a15.1 15.1 0 0 0 6.6 6.6l2.2-2.2c.3-.3.7-.4 1-.2 1.1.4 2.3.6 3.6.6.6 0 1 .4 1 1V20c0 .6-.4 1-1 1A17 17 0 0 1 3 4c0-.6.4-1 1-1h3.5c.6 0 1 .4 1 1 0 1.3.2 2.5.6 3.6.1.3 0 .7-.2 1l-2.3 2.2Z"/>',
  video: '<path d="M4 6h11a2 2 0 0 1 2 2v1.5l3.4-2.3c.7-.4 1.6 0 1.6.8v8c0 .8-.9 1.2-1.6.8L17 14.5V16a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2Z"/>',
  pin: '<path d="M14.5 2.5 21.5 9.5l-2 .9-3.4 3.4.4 4.6-1.5 1.5-4.2-4.2L5 21.5 3.6 21 3 19.1l5.8-5.8-4.2-4.2L6 7.6l4.6.4L14 4.6l.5-2.1Z"/>',
  members: '<path d="M14 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM2 19c0-3 3-5.5 8-5.5s8 2.5 8 5.5v1H2v-1Zm16.5-8a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm1.3 2.6c1.9.6 3.2 2 3.2 3.9V19h-3.2c0-2.1-1-4-2.6-5.3l2.6-.1Z"/>',
  mic: '<path d="M12 2a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Zm-7 9h2a5 5 0 0 0 10 0h2a7 7 0 0 1-6 6.9V21h3v2H8v-2h3v-3.1A7 7 0 0 1 5 11Z"/>',
  micOff: '<path d="M12 2a3 3 0 0 0-3 3v5.2l6 6V5a3 3 0 0 0-3-3ZM3.3 2.3 2 3.7 9 10.6v.4a3 3 0 0 0 4.3 2.7l1.5 1.5A5 5 0 0 1 7 11H5a7 7 0 0 0 6 6.9V21H8v2h8v-2h-3v-3.1c1.1-.2 2.1-.6 3-1.2l4.3 4.3 1.4-1.4L3.3 2.3ZM19 11h-2c0 .8-.2 1.5-.5 2.2l1.5 1.5c.6-1.1 1-2.3 1-3.7Z"/>',
  headphones: '<path d="M12 3a9 9 0 0 0-9 9v6a3 3 0 0 0 3 3h2v-8H5v-1a7 7 0 0 1 14 0v1h-3v8h2a3 3 0 0 0 3-3v-6a9 9 0 0 0-9-9Z"/>',
  headphonesOff: '<path d="M3.3 2.3 2 3.7l2.4 2.4A8.9 8.9 0 0 0 3 12v6a3 3 0 0 0 3 3h2v-8H5v-1c0-1.3.3-2.5 1-3.6l9.8 9.8.2.2V21h2c.4 0 .8-.1 1.2-.3l1.1 1.1 1.4-1.4L3.3 2.3ZM12 5a7 7 0 0 1 7 7v1h-3v.2l4.8 4.8c.1-.3.2-.7.2-1V12A9 9 0 0 0 7.4 4.3l1.5 1.5A7 7 0 0 1 12 5Z"/>',
  gear: '<path d="M19.4 13a7.6 7.6 0 0 0 0-2l2.1-1.6-2-3.5-2.5 1a7.4 7.4 0 0 0-1.7-1L15 3.3h-4l-.4 2.6c-.6.3-1.2.6-1.7 1l-2.5-1-2 3.5L6.5 11a7.6 7.6 0 0 0 0 2l-2.1 1.6 2 3.5 2.5-1c.5.4 1.1.7 1.7 1l.4 2.6h4l.4-2.6c.6-.3 1.2-.6 1.7-1l2.5 1 2-3.5-2.1-1.6ZM13 15.5a3.5 3.5 0 1 1 0-7 3.5 3.5 0 0 1 0 7Z" transform="translate(-1 0)"/>',
  plus: '<path d="M11 4h2v7h7v2h-7v7h-2v-7H4v-2h7V4Z"/>',
  x: '<path d="m6.4 5 5.6 5.6L17.6 5 19 6.4 13.4 12l5.6 5.6-1.4 1.4-5.6-5.6L6.4 19 5 17.6l5.6-5.6L5 6.4 6.4 5Z"/>',
  smile: '<path d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20ZM8.5 8a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3Zm7 0a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3ZM12 18a6 6 0 0 1-5.2-3h10.4A6 6 0 0 1 12 18Z"/>',
  reply: '<path d="M10 9V5l-7 7 7 7v-4.1c5 0 8.5 1.6 11 5.1-1-5-4-10-11-11Z"/>',
  edit: '<path d="M3 17.3V21h3.7L17.8 9.9l-3.7-3.7L3 17.3ZM20.7 7a1 1 0 0 0 0-1.4l-2.3-2.3a1 1 0 0 0-1.4 0l-1.8 1.8 3.7 3.7L20.7 7Z"/>',
  trash: '<path d="M9 3h6l1 2h4v2H4V5h4l1-2Zm-3 6h12l-1 12H7L6 9Z"/>',
  search: '<path d="M10 2a8 8 0 0 1 6.3 12.9l5.4 5.4-1.4 1.4-5.4-5.4A8 8 0 1 1 10 2Zm0 2a6 6 0 1 0 0 12 6 6 0 0 0 0-12Z"/>',
  chat: '<path d="M4 3h16a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H8l-5 4V5a2 2 0 0 1 2-2Z"/>',
  check: '<path d="m9 16.2-4.2-4.2-1.4 1.4L9 19 21 7l-1.4-1.4L9 16.2Z"/>',
  more: '<path d="M6 10a2 2 0 1 1 0 4 2 2 0 0 1 0-4Zm6 0a2 2 0 1 1 0 4 2 2 0 0 1 0-4Zm6 0a2 2 0 1 1 0 4 2 2 0 0 1 0-4Z"/>',
  screen: '<path d="M3 4h18a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1h-7v2h3v2H7v-2h3v-2H3a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1Zm9 3-4 4h3v4h2v-4h3l-4-4Z"/>',
  hangup: '<path d="M12 9c-1.6 0-3.2.3-4.6.8v3.1c0 .4-.2.7-.6.9-1 .5-1.9 1.1-2.6 1.8-.2.2-.5.3-.7.3-.3 0-.5-.1-.7-.3L.3 13.1a1 1 0 0 1 0-1.4C3.3 8.8 7.5 7 12 7s8.7 1.8 11.7 4.7c.2.2.3.4.3.7 0 .3-.1.5-.3.7l-2.5 2.5c-.2.2-.4.3-.7.3-.3 0-.5-.1-.7-.3a11 11 0 0 0-2.6-1.8.9.9 0 0 1-.6-.9V9.8C15.2 9.3 13.6 9 12 9Z"/>',
  group: '<path d="M8 11a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm8 0a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM2 18c0-2.5 2.7-4.5 6-4.5s6 2 6 4.5V20H2v-2Zm12.8 2H22v-2c0-2.5-2.7-4.5-6-4.5-.9 0-1.7.1-2.4.4 1.3 1 2.2 2.4 2.2 4.1V20h-1Z"/>',
  bell: '<path d="M12 22a2 2 0 0 0 2-2h-4a2 2 0 0 0 2 2Zm6-6V11c0-3.1-1.6-5.6-4.5-6.3V4a1.5 1.5 0 0 0-3 0v.7C7.6 5.4 6 7.9 6 11v5l-2 2v1h16v-1l-2-2Z"/>',
  logout: '<path d="M10 3h9a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-9v-2h9V5h-9V3Zm1.6 5.4L13 7l5 5-5 5-1.4-1.4 2.6-2.6H3v-2h11.2l-2.6-2.6Z"/>',
  upload: '<path d="M11 16V7.8l-3.6 3.6L6 10l6-6 6 6-1.4 1.4L13 7.8V16h-2Zm-7 2h16v2H4v-2Z"/>',
  file: '<path d="M6 2h8l6 6v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2Zm7 1.5V9h5.5L13 3.5Z"/>',
  moon: '<path d="M20 15.3A8.5 8.5 0 0 1 8.7 4 8.5 8.5 0 1 0 20 15.3Z"/>',
  dnd: '<path d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm-5 9h10v2H7v-2Z"/>',
};
export function icon(name, size = 20) {
  return h('svg', { svg: true, viewBox: '0 0 24 24', width: size, height: size, fill: 'currentColor', 'aria-hidden': 'true', class: 'ico', html: P[name] || '' });
}

// ---------- Biçim ----------
export function fmtTime(ts) { return new Date(ts).toLocaleTimeString('tr-TR', { hour: '2-digit', minute: '2-digit' }); }
export function sameDay(a, b) { return new Date(a).toDateString() === new Date(b).toDateString(); }
export function fmtDay(ts) {
  const d = new Date(ts), t = new Date();
  const y = new Date(t); y.setDate(t.getDate() - 1);
  if (sameDay(d, t)) return 'Bugün';
  if (sameDay(d, y)) return 'Dün';
  return d.toLocaleDateString('tr-TR', { day: 'numeric', month: 'long', year: 'numeric' });
}
export function fmtStamp(ts) {
  const d = new Date(ts), t = new Date();
  const y = new Date(t); y.setDate(t.getDate() - 1);
  if (sameDay(d, t)) return 'Bugün ' + fmtTime(ts);
  if (sameDay(d, y)) return 'Dün ' + fmtTime(ts);
  return d.toLocaleDateString('tr-TR') + ' ' + fmtTime(ts);
}
export function fmtSize(n) {
  if (n < 1024) return n + ' B';
  if (n < 1024 * 1024) return (n / 1024).toFixed(0) + ' KB';
  return (n / 1024 / 1024).toFixed(1) + ' MB';
}
export function fmtDuration(sec) {
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
  if (h) return `${h} sa ${m} dk`;
  if (m) return `${m} dk ${s ? s + ' sn' : ''}`.trim();
  return `${s} sn`;
}
export function initials(name) { return (name || '?').trim().slice(0, 1).toLocaleUpperCase('tr'); }

export const STATUS_LABEL = { online: 'Çevrimiçi', idle: 'Boşta', dnd: 'Rahatsız Etmeyin', invisible: 'Görünmez', offline: 'Çevrimdışı' };

// ---------- Bildirim balonu ----------
export function toast(text, kind = 'error') {
  const t = h('div', { class: 'toast ' + kind }, text);
  $('#toasts').append(t);
  setTimeout(() => { t.classList.add('out'); setTimeout(() => t.remove(), 250); }, 3800);
}

// ---------- Pencere ----------
export function modal({ title, subtitle, body, actions = [], wide, className }) {
  const back = h('div', { class: 'modal-back' });
  let closed = false;
  const close = () => {
    if (closed) return; closed = true;
    back.classList.add('closing');
    document.removeEventListener('keydown', onKey);
    setTimeout(() => back.remove(), 160);
  };
  const footer = actions.length ? h('footer') : null;
  for (const a of actions) {
    if (a === 'spacer') { footer.append(h('div', { class: 'spacer' })); continue; }
    footer.append(h('button', {
      class: 'btn ' + (a.kind || 'ghost'), type: 'button',
      onclick: async (e) => { const b = e.currentTarget; b.disabled = true; const r = await a.onClick?.(close); b.disabled = false; if (r !== false) close(); },
    }, a.label));
  }
  back.append(h('div', { class: 'modal' + (wide ? ' wide' : '') + (className ? ' ' + className : ''), role: 'dialog', 'aria-modal': 'true' },
    title ? h('header', {}, h('h3', {}, title), subtitle ? h('p', {}, subtitle) : null,
      h('button', { class: 'icon-btn close', type: 'button', 'aria-label': 'Kapat', onclick: close }, icon('x', 22))) : null,
    h('div', { class: 'mbody' }, body),
    footer,
  ));
  back.addEventListener('mousedown', (e) => { if (e.target === back) close(); });
  const onKey = (e) => { if (e.key === 'Escape') { e.stopPropagation(); close(); } };
  document.addEventListener('keydown', onKey);
  $('#modal-root').append(back);
  requestAnimationFrame(() => back.querySelector('input:not([type=file]),textarea')?.focus());
  return close;
}

export function confirmBox(title, text, okLabel = 'Evet', kind = 'danger') {
  return new Promise((resolve) => {
    let answered = false;
    const close = modal({ title, body: h('p', { class: 'muted-text' }, text), actions: [
      { label: 'Vazgeç', onClick: () => { answered = true; resolve(false); } },
      { label: okLabel, kind, onClick: () => { answered = true; resolve(true); } },
    ] });
    const obs = new MutationObserver(() => { if (!answered && !document.contains(document.querySelector('.modal-back'))) { obs.disconnect(); resolve(false); } });
    obs.observe($('#modal-root'), { childList: true });
    void close;
  });
}

// ---------- Açılır menü ----------
let openPop = null;
export function closePopover() {
  if (!openPop) return;
  const p = openPop; openPop = null;
  p.el.classList.add('closing');
  setTimeout(() => p.el.remove(), 120);
  document.removeEventListener('mousedown', p.onDown, true);
  document.removeEventListener('keydown', p.onKey, true);
  p.onClose?.();
}
export function popover(anchor, content, { place = 'top', align = 'start', className = '', onClose } = {}) {
  closePopover();
  const el = h('div', { class: 'popover ' + className }, content);
  document.body.append(el);
  const r = anchor.getBoundingClientRect();
  const w = el.offsetWidth, hh = el.offsetHeight, m = 8;
  let x, y;
  if (place === 'top') { y = r.top - hh - m; x = align === 'end' ? r.right - w : r.left; }
  else if (place === 'bottom') { y = r.bottom + m; x = align === 'end' ? r.right - w : r.left; }
  else if (place === 'right') { x = r.right + m; y = r.top; }
  else { x = r.left - w - m; y = r.top; }
  x = Math.max(8, Math.min(x, innerWidth - w - 8));
  y = Math.max(8, Math.min(y, innerHeight - hh - 8));
  el.style.left = x + 'px'; el.style.top = y + 'px';
  el.dataset.place = place;
  const onDown = (e) => { if (!el.contains(e.target) && !anchor.contains(e.target)) closePopover(); };
  const onKey = (e) => { if (e.key === 'Escape') { e.stopPropagation(); closePopover(); } };
  document.addEventListener('mousedown', onDown, true);
  document.addEventListener('keydown', onKey, true);
  openPop = { el, onDown, onKey, onClose };
  return el;
}

export function menu(anchor, items, opts) {
  const list = h('div', { class: 'menu' }, items.filter(Boolean).map((it) => it === '-' ? h('div', { class: 'menu-sep' }) :
    h('button', { class: 'menu-item' + (it.danger ? ' danger' : ''), type: 'button', onclick: () => { closePopover(); it.onClick(); } },
      h('span', {}, it.label), it.icon ? icon(it.icon, 18) : null)));
  return popover(anchor, list, { place: 'bottom', align: 'end', ...opts });
}

// ---------- Tooltip ----------
let tipEl = null, tipTimer = 0;
document.addEventListener('mouseover', (e) => {
  const t = e.target.closest?.('[data-tip]');
  if (!t) return;
  clearTimeout(tipTimer);
  tipTimer = setTimeout(() => {
    tipEl?.remove();
    tipEl = h('div', { class: 'tip' }, t.dataset.tip);
    document.body.append(tipEl);
    const r = t.getBoundingClientRect();
    const below = t.dataset.tipPlace === 'bottom';
    const x = Math.max(6, Math.min(r.left + r.width / 2 - tipEl.offsetWidth / 2, innerWidth - tipEl.offsetWidth - 6));
    tipEl.style.left = x + 'px';
    tipEl.style.top = (below ? r.bottom + 8 : r.top - tipEl.offsetHeight - 8) + 'px';
    tipEl.classList.toggle('below', below);
  }, 350);
});
document.addEventListener('mouseout', (e) => {
  if (e.target.closest?.('[data-tip]')) { clearTimeout(tipTimer); tipEl?.remove(); tipEl = null; }
});
document.addEventListener('mousedown', () => { clearTimeout(tipTimer); tipEl?.remove(); tipEl = null; }, true);
