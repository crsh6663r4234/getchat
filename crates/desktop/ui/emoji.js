// Emoji seçici
import { h, icon, store, popover, closePopover } from './ui.js';

const RAW = {
  'Yüzler': `😀 gülen mutlu|😃 gülen|😄 gülen göz|😁 sırıtan|😆 kahkaha|😅 terli gülen|🤣 yerlere yatma kahkaha|😂 gözyaşı gülme|🙂 hafif gülümseme|🙃 ters|😉 göz kırpma|😊 utangaç gülümseme|😇 melek|🥰 kalpli aşk|😍 kalp göz aşık|🤩 yıldız göz|😘 öpücük|😗 öpme|😚 öpücük|😋 lezzetli dil|😛 dil|😜 göz kırpıp dil|🤪 çılgın|😝 dil|🤑 para|🤗 sarılma|🤭 elle ağız|🤫 sus|🤔 düşünen|🤐 fermuar|🤨 şüpheli kaş|😐 nötr|😑 ifadesiz|😶 ağızsız|😏 sinsi|😒 memnuniyetsiz|🙄 göz devirme|😬 dişler|😮‍💨 nefes|🤥 yalancı|😌 rahatlamış|😔 düşünceli üzgün|😪 uykulu|🤤 salya|😴 uyuyan|😷 maske hasta|🤒 ateş hasta|🤕 bandaj|🤢 mide bulantı|🤮 kusma|🥵 sıcak|🥶 soğuk|🥴 sersem|😵 baş dönmesi|🤯 kafa patlama|🤠 kovboy|🥳 parti kutlama|😎 güneş gözlüğü havalı|🤓 inek gözlük|🧐 monokl|😕 kafası karışık|😟 endişeli|🙁 hafif üzgün|😮 şaşkın|😯 sessiz şaşkın|😲 hayret|😳 kızarmış utanç|🥺 yalvaran|😦 kaşları çatık|😧 ıstıraplı|😨 korkmuş|😰 kaygılı ter|😥 hayal kırıklığı|😢 ağlayan|😭 hüngür ağlama|😱 çığlık korku|😖 şaşkın|😣 azimli|😞 hayal kırıklığı|😓 ter|😩 yorgun|😫 bitkin|🥱 esneme|😤 burnundan soluma|😡 kızgın|😠 öfkeli|🤬 küfür|😈 şeytan|👿 kızgın şeytan|💀 kafatası|💩 kaka|🤡 palyaço|👻 hayalet|👽 uzaylı|🤖 robot|😺 kedi|😹 kedi gülme|😻 kedi aşk`,
  'İnsanlar': `👋 el sallama selam|🤚 el|✋ dur|🖖 vulkan|👌 tamam|🤌 italyan|✌️ zafer barış|🤞 şans|🤟 seni seviyorum|🤘 rock|🤙 ara beni|👈 sol|👉 sağ|👆 yukarı|👇 aşağı|☝️ işaret|👍 beğen evet|👎 beğenme hayır|✊ yumruk|👊 yumruk|🤛 yumruk|👏 alkış|🙌 kutlama eller|👐 açık eller|🤲 avuç|🤝 tokalaşma anlaşma|🙏 lütfen teşekkür dua|✍️ yazan|💪 güç kas|🧠 beyin|👀 gözler bakış|👁️ göz|👅 dil|👄 ağız|💋 öpücük|👶 bebek|🧒 çocuk|👦 erkek çocuk|👧 kız çocuk|🧑 kişi|👨 adam|👩 kadın|🧓 yaşlı|👴 dede|👵 nine|🙋 el kaldıran|🙅 hayır|🙆 tamam|💁 bilgi|🤷 omuz silkme bilmem|🤦 avuç yüz|🙇 eğilme|🕺 dans eden adam|💃 dans eden kadın|🏃 koşan|🚶 yürüyen|🧘 yoga|🛌 yatak`,
  'Kalpler': `❤️ kırmızı kalp aşk|🧡 turuncu kalp|💛 sarı kalp|💚 yeşil kalp|💙 mavi kalp|💜 mor kalp|🖤 siyah kalp|🤍 beyaz kalp|🤎 kahverengi kalp|💔 kırık kalp|❣️ ünlem kalp|💕 iki kalp|💞 dönen kalp|💓 atan kalp|💗 büyüyen kalp|💖 parlayan kalp|💘 ok kalp|💝 hediye kalp|💯 yüz puan|💢 öfke|💥 patlama|💫 baş dönmesi yıldız|💦 su damla|💨 hız rüzgar|🔥 ateş|✨ parıltı|⭐ yıldız|🌟 parlayan yıldız|⚡ şimşek|🎉 parti konfeti|🎊 konfeti|🎈 balon|🎁 hediye|🏆 kupa|🥇 altın madalya|🎯 hedef|✅ tamam onay|❌ çarpı hayır|❗ ünlem|❓ soru|💤 uyku|🆗 tamam|🆒 havalı|🆕 yeni`,
  'Doğa': `🐶 köpek|🐱 kedi|🐭 fare|🐹 hamster|🐰 tavşan|🦊 tilki|🐻 ayı|🐼 panda|🐨 koala|🐯 kaplan|🦁 aslan|🐮 inek|🐷 domuz|🐸 kurbağa|🐵 maymun|🙈 görmedim maymun|🙉 duymadım maymun|🙊 söylemedim maymun|🐔 tavuk|🐧 penguen|🐦 kuş|🦅 kartal|🦉 baykuş|🐺 kurt|🐴 at|🦄 tekboynuz|🐝 arı|🦋 kelebek|🐢 kaplumbağa|🐍 yılan|🐙 ahtapot|🐬 yunus|🐳 balina|🦈 köpekbalığı|🌸 çiçek kiraz|🌹 gül|🌻 ayçiçeği|🌷 lale|🌱 fide|🌳 ağaç|🌴 palmiye|🍀 yonca şans|🍁 akçaağaç yaprak|🌈 gökkuşağı|☀️ güneş|🌙 ay|☁️ bulut|🌧️ yağmur|❄️ kar|⛄ kardan adam|🌊 dalga deniz`,
  'Yiyecek': `🍎 elma|🍊 portakal|🍋 limon|🍌 muz|🍉 karpuz|🍇 üzüm|🍓 çilek|🍒 kiraz|🍑 şeftali|🥭 mango|🍍 ananas|🥥 hindistan cevizi|🥝 kivi|🍅 domates|🍆 patlıcan|🥑 avokado|🌽 mısır|🌶️ biber acı|🥒 salatalık|🥕 havuç|🍞 ekmek|🥐 kruvasan|🧀 peynir|🥚 yumurta|🍳 sahanda yumurta|🥓 pastırma|🍔 hamburger|🍟 patates kızartması|🍕 pizza|🌭 sosisli|🥪 sandviç|🌮 tako|🥙 döner dürüm|🧆 falafel|🍝 makarna|🍜 çorba|🍣 suşi|🍚 pilav|🍰 pasta|🎂 doğum günü pastası|🧁 kek|🍩 donut|🍪 kurabiye|🍫 çikolata|🍬 şeker|🍭 lolipop|🍦 dondurma|☕ kahve çay|🍵 çay|🧃 meyve suyu|🥤 içecek|🍺 bira|🍷 şarap|🥂 kadeh şerefe|🧋 baloncuk çay`,
  'Etkinlik': `⚽ futbol top|🏀 basketbol|🏈 amerikan futbolu|⚾ beyzbol|🎾 tenis|🏐 voleybol|🏉 ragbi|🎱 bilardo|🏓 masa tenisi|🏸 badminton|🥊 boks|🥋 dövüş|⛳ golf|⛸️ paten|🎣 balık tutma|🎿 kayak|🏋️ ağırlık|🚴 bisiklet|🏊 yüzme|🎮 oyun konsol|🕹️ joystick|🎲 zar|♟️ satranç|🧩 yapboz|🎨 resim boya|🎬 film|🎤 mikrofon şarkı|🎧 kulaklık müzik|🎸 gitar|🎹 piyano|🥁 davul|🎺 trompet|🎻 keman|🎵 nota müzik|🎶 notalar`,
  'Nesneler': `📱 telefon|💻 bilgisayar|🖥️ masaüstü|⌨️ klavye|🖱️ fare|📷 kamera|📸 fotoğraf|🎥 video kamera|📺 televizyon|📻 radyo|⏰ alarm saat|⌛ kum saati|💡 fikir ampul|🔦 fener|💰 para çanta|💵 dolar|💳 kart|🔑 anahtar|🔒 kilit|🔨 çekiç|🛠️ alet|⚙️ ayar|📦 kutu paket|✉️ zarf mektup|📩 mesaj|📌 raptiye|📎 ataş|✏️ kalem|📝 not|📚 kitaplar|📖 kitap|🗓️ takvim|📈 grafik artış|📉 grafik düşüş|🚗 araba|🚕 taksi|🚌 otobüs|🚀 roket|✈️ uçak|🚢 gemi|🏠 ev|🏢 bina|🏖️ plaj tatil|⛺ çadır kamp|🌍 dünya|🗺️ harita|🇹🇷 türkiye bayrak`,
};
export const CATEGORIES = Object.entries(RAW).map(([name, s]) => ({
  name, items: s.split('|').map((x) => { const i = x.indexOf(' '); return { e: x.slice(0, i), k: x.slice(i + 1) }; }),
}));
const ALL = CATEGORIES.flatMap((c) => c.items);
const CAT_ICON = { 'Yüzler': '😀', 'İnsanlar': '👋', 'Kalpler': '❤️', 'Doğa': '🐶', 'Yiyecek': '🍕', 'Etkinlik': '⚽', 'Nesneler': '💡' };
export const QUICK = ['👍', '❤️', '😂', '😮', '😢', '🔥'];

const RECENT_KEY = 'muhabbet.recentEmoji';
function recent() { return store.get(RECENT_KEY, []); }
function pushRecent(e) { store.set(RECENT_KEY, [e, ...recent().filter((x) => x !== e)].slice(0, 16)); }

export function openEmojiPicker(anchor, onPick, opts = {}) {
  const search = h('input', { type: 'text', class: 'emoji-search', placeholder: 'Emoji ara…' });
  const grid = h('div', { class: 'emoji-grid' });
  const hover = h('div', { class: 'emoji-hover' }, h('span', { class: 'big' }, '😀'), h('span', {}, 'Bir emoji seç'));
  const tabs = h('div', { class: 'emoji-tabs' });

  const cell = (it) => h('button', {
    class: 'emoji-cell', type: 'button', title: it.k.split(' ')[0],
    onmouseenter: () => { hover.firstChild.textContent = it.e; hover.lastChild.textContent = it.k.split(' ')[0]; },
    onclick: (ev) => { pushRecent(it.e); onPick(it.e); if (!ev.shiftKey && !opts.keepOpen) closePopover(); },
  }, it.e);

  function draw(filter) {
    grid.replaceChildren();
    if (filter) {
      const f = filter.toLocaleLowerCase('tr');
      const found = ALL.filter((it) => it.k.includes(f));
      grid.append(found.length ? h('div', { class: 'emoji-cat' }, found.map(cell)) : h('div', { class: 'emoji-empty' }, 'Bulunamadı 🤷'));
      return;
    }
    const rec = recent();
    if (rec.length) grid.append(h('div', { class: 'emoji-title', 'data-cat': 'Son kullanılanlar' }, 'Son kullanılanlar'),
      h('div', { class: 'emoji-cat' }, rec.map((e) => cell(ALL.find((x) => x.e === e) || { e, k: e }))));
    for (const c of CATEGORIES) grid.append(h('div', { class: 'emoji-title', 'data-cat': c.name }, c.name), h('div', { class: 'emoji-cat' }, c.items.map(cell)));
  }
  for (const c of CATEGORIES) tabs.append(h('button', { class: 'emoji-tab', type: 'button', title: c.name, onclick: () => {
    search.value = ''; draw();
    grid.querySelector(`[data-cat="${c.name}"]`)?.scrollIntoView({ block: 'start', behavior: 'smooth' });
  } }, CAT_ICON[c.name]));
  search.addEventListener('input', () => draw(search.value.trim()));
  draw();
  const el = popover(anchor, h('div', { class: 'emoji-picker' }, h('div', { class: 'emoji-top' }, search), h('div', { class: 'emoji-main' }, tabs, grid), hover),
    { place: opts.place || 'top', align: opts.align || 'end', className: 'emoji-pop' });
  setTimeout(() => search.focus(), 30);
  return el;
}

export { icon };
