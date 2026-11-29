// Summarize one probe run:  node summarize.cjs out/<label>
'use strict';
const fs = require('fs');
const path = require('path');
const dir = process.argv[2];
const recs = fs.readFileSync(path.join(dir, 'bridge.log'), 'utf8').split('\n')
  .filter((l) => l.includes(' PAGE {')).map((l) => JSON.parse(l.slice(l.indexOf('{'))));
const ev = (role, name) => recs.find((r) => r.role === role && r.ev === name);
const P = (role, name, f) => { const r = ev(role, name); return r ? (f ? f(r) : r) : null; };

console.log('== events');
for (const r of recs.filter((r) => r.ev !== 'stats' && r.ev !== 'start')) {
  const { engine, t, ...rest } = r;
  let s = JSON.stringify(rest);
  if (r.ev === 'gum-ok') s = JSON.stringify({ role: r.role, ev: r.ev, gumMs: r.gumMs, tracks: r.tracks.map((t) => `${t.kind}:${t.label} ${t.settings.width || ''}x${t.settings.height || ''} ${t.settings.sampleRate || ''}`) });
  console.log(' ', s.slice(0, 600));
}
console.log('== publisher stats (every 5 s)');
for (const r of recs.filter((r) => r.role === 'publisher' && r.ev === 'stats' && (r.n === 1 || r.n % 5 === 0))) {
  console.log(`  n=${r.n} ${r.pc} audio bytesSent=${r.out_audio?.bytesSent} pkts=${r.out_audio?.packetsSent} | video bytesSent=${r.out_video?.bytesSent} framesEncoded=${r.out_video?.framesEncoded} fps=${r.out_video?.fps} ${r.out_video?.w}x${r.out_video?.h} ${r.out_video?.enc} pliRecv=${r.out_video?.pli} | mic level=${r.mic?.audioLevel?.toFixed(3)}`);
}
console.log('== subscriber stats (every 5 s)');
for (const r of recs.filter((r) => r.role === 'subscriber' && r.ev === 'stats' && (r.n === 1 || r.n % 5 === 0))) {
  const a = r.in_audio || {}, v = r.in_video || {};
  console.log(`  n=${r.n} ${r.pc} video framesDecoded=${v.framesDecoded} key=${v.keyFramesDecoded} fps=${v.fps} ${v.w}x${v.h} dec=${v.dec} bytes=${v.bytesReceived} lost=${v.packetsLost} pliSent=${v.pliSent} | audio bytes=${a.bytesReceived} pkts=${a.packetsReceived} lost=${a.packetsLost} level=${a.audioLevel?.toFixed(3)} energy=${a.totalAudioEnergy?.toFixed(3)} jbDelay/emitted=${a.jitterBufferDelay && (a.jitterBufferDelay / a.jitterBufferEmittedCount * 1000).toFixed(1)}ms concealed=${a.concealedSamples}`);
}
for (const r of recs.filter((r) => r.ev === 'stats' && r.pair)) if (r.n === 1) console.log(`  ${r.role} selected pair: local ${r.pair.local} -> remote ${r.pair.remote}`);

console.log('== timing');
const gum = P('publisher', 'gum-call'), first = P('subscriber', 'first-frame-decoded');
const pubStart = P('publisher', 'start'), subStart = P('subscriber', 'start');
const conn = (role) => recs.find((r) => r.role === role && r.ev === 'connectionState' && r.state === 'connected');
const gat = (role) => P(role, 'gathering');
const ans = (role) => P(role, 'answer');
for (const role of ['publisher', 'subscriber']) {
  console.log(`  ${role}: gathering ${gat(role)?.ms}ms (${gat(role)?.result}), offer->answer ${ans(role)?.ms}ms, offer->connected ${conn(role)?.sinceOffer}ms`);
}
if (gum) console.log(`  publisher getUserMedia call -> resolved: ${P('publisher', 'gum-ok')?.gumMs}ms`);
if (gum && first) console.log(`  publisher getUserMedia call -> subscriber first decoded frame: ${first.t - gum.t}ms (subscriber page started ${subStart.t - gum.t}ms after gUM call)`);
if (first) console.log(`  subscriber offer -> first decoded frame: ${first.sinceOffer}ms`);
const fr = P('subscriber', 'first-video-frame-rendered'); if (fr && subStart) console.log(`  subscriber first rendered frame (rVFC) ${fr.w}x${fr.h} at +${fr.t - subStart.t}ms after page start`);

console.log('== candidates offered by the browser');
for (const role of ['publisher', 'subscriber']) {
  const c = gat(role)?.candidates || [];
  const types = {};
  for (const x of c) { const m = x.match(/ (udp|tcp) \d+ (\S+) (\d+) typ (\w+)/); if (m) { const k = `${m[4]} ${m[1]} ${m[2].endsWith('.local') ? '<mDNS .local>' : m[2]}`; types[k] = (types[k] || 0) + 1; } }
  console.log(`  ${role}:`, JSON.stringify(types));
}

console.log('== leak check: does the subscriber answer contain any publisher address?');
const pubOffer = fs.readFileSync(path.join(dir, 'p1-offer.sdp'), 'utf8');
const subAnswer = fs.readFileSync(path.join(dir, 's1-answer.sdp'), 'utf8');
const pubAddrs = new Set();
for (const m of pubOffer.matchAll(/a=candidate:\S+ \d+ (?:udp|tcp) \d+ (\S+) (\d+) typ/g)) { pubAddrs.add(m[1]); if (m[2] !== '9') pubAddrs.add(m[2]); }
const pubPair = recs.find((r) => r.role === 'publisher' && r.pair)?.pair?.local?.split(' ')[1];
if (pubPair) { const [ip, port] = [pubPair.slice(0, pubPair.lastIndexOf(':')), pubPair.slice(pubPair.lastIndexOf(':') + 1)]; pubAddrs.add(ip); pubAddrs.add(port); }
const tokens = new Set(subAnswer.split(/[\s:]+/));
pubAddrs.delete('');
const hits = [...pubAddrs].filter((a) => (/^\d+$/.test(a) ? tokens.has(a) : subAnswer.includes(a)));
const tokensIp = (s) => [...new Set(s.match(/\b\d{1,3}(?:\.\d{1,3}){3}\b|[\w-]+\.local\b/g) || [])];
console.log(`  publisher addresses/ports checked: ${[...pubAddrs].join(', ')}`);
console.log(`  IP-like tokens in subscriber answer: ${tokensIp(subAnswer).join(', ')}`);
console.log(`  hits: ${hits.length ? hits.join(', ') : 'none'}`);
