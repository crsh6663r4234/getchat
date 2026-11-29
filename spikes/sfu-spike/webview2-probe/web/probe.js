// WebView2 probe page logic (throwaway). Roles: publisher | subscriber.
// Query: ?engine=<label>&name=<id>&secs=<run seconds>
'use strict';
const q = new URLSearchParams(location.search);
const ROLE = document.body.dataset.role;
const ENGINE = q.get('engine') || 'unknown';
const NAME = q.get('name') || (ROLE === 'publisher' ? 'p1' : 's1');
const SECS = Number(q.get('secs') || 40);
const T0 = Date.now();
const out = document.getElementById('log');

function log(ev, data = {}) {
  const rec = { engine: ENGINE, role: ROLE, name: NAME, ev, t: Date.now(), dt: Date.now() - T0, ...data };
  const line = JSON.stringify(rec);
  out.textContent = line + '\n' + out.textContent.slice(0, 6000);
  fetch('/log', { method: 'POST', body: line }).catch(() => {});
}

window.addEventListener('error', (e) => log('page-error', { msg: String(e.message) }));
window.addEventListener('unhandledrejection', (e) => log('page-error', { msg: String(e.reason && (e.reason.stack || e.reason)) }));

function waitGathering(pc, ms) {
  return new Promise((resolve) => {
    if (pc.iceGatheringState === 'complete') return resolve('complete');
    const t = setTimeout(() => resolve('timeout'), ms);
    pc.addEventListener('icegatheringstatechange', () => {
      if (pc.iceGatheringState === 'complete') { clearTimeout(t); resolve('complete'); }
    });
  });
}

async function selectedPair(pc) {
  const s = await pc.getStats();
  let pair = null;
  s.forEach((r) => { if (r.type === 'transport' && r.selectedCandidatePairId) pair = s.get(r.selectedCandidatePairId); });
  if (!pair) s.forEach((r) => { if (r.type === 'candidate-pair' && r.nominated && r.state === 'succeeded') pair = r; });
  if (!pair) return null;
  const l = s.get(pair.localCandidateId), r = s.get(pair.remoteCandidateId);
  return {
    local: l && `${l.candidateType} ${l.address || l.ip}:${l.port} ${l.protocol}`,
    remote: r && `${r.candidateType} ${r.address || r.ip}:${r.port} ${r.protocol}`,
    rtt: pair.currentRoundTripTime,
  };
}

async function main() {
  log('start', { ua: navigator.userAgent });
  const pc = new RTCPeerConnection({ iceServers: [] });
  window.pc = pc;
  const cands = [];
  pc.onicecandidate = (e) => { if (e.candidate) cands.push(e.candidate.candidate); };
  let tOffer = 0;
  pc.onconnectionstatechange = () => log('connectionState', { state: pc.connectionState, sinceOffer: Date.now() - tOffer });
  pc.oniceconnectionstatechange = () => log('iceConnectionState', { state: pc.iceConnectionState, sinceOffer: Date.now() - tOffer });

  let tGum = 0;
  if (ROLE === 'publisher') {
    tGum = Date.now();
    log('gum-call');
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true, video: true });
    log('gum-ok', {
      gumMs: Date.now() - tGum,
      tracks: stream.getTracks().map((t) => ({ kind: t.kind, label: t.label, settings: t.getSettings() })),
    });
    document.getElementById('local').srcObject = stream;
    for (const t of stream.getTracks()) pc.addTrack(t, stream);
  } else {
    pc.addTransceiver('audio', { direction: 'recvonly' });
    pc.addTransceiver('video', { direction: 'recvonly' });
    pc.ontrack = (e) => {
      log('ontrack', { kind: e.track.kind, mid: e.transceiver.mid, streams: e.streams.length });
      const ms = e.streams[0] || new MediaStream([e.track]);
      if (e.track.kind === 'video') {
        const v = document.getElementById('remote');
        v.srcObject = ms;
        const onFrame = (now, meta) => log('first-video-frame-rendered', { w: meta.width, h: meta.height });
        if (v.requestVideoFrameCallback) v.requestVideoFrameCallback(onFrame);
        v.play().catch((err) => log('play-error', { msg: String(err) }));
      } else {
        const a = document.getElementById('remoteAudio');
        a.srcObject = ms;
        a.play().catch((err) => log('play-error', { msg: String(err) }));
      }
    };
  }

  tOffer = Date.now();
  const offer = await pc.createOffer();
  await pc.setLocalDescription(offer);
  const g = await waitGathering(pc, 5000);
  log('gathering', { result: g, ms: Date.now() - tOffer, candidates: cands });
  const res = await fetch('/offer', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ role: ROLE, name: NAME, sdp: pc.localDescription.sdp }),
  });
  if (!res.ok) throw new Error('offer failed: ' + res.status + ' ' + (await res.text()));
  const ans = await res.json();
  log('answer', { ms: Date.now() - tOffer, candidates: ans.sdp.split(/\r?\n/).filter((l) => l.startsWith('a=candidate')) });
  await pc.setRemoteDescription({ type: 'answer', sdp: ans.sdp });

  let firstDecoded = false;
  // Fast poll for the first decoded frame (subscriber), then 1 s stats reports.
  if (ROLE === 'subscriber') {
    const fast = setInterval(async () => {
      const s = await pc.getStats();
      s.forEach((r) => {
        if (!firstDecoded && r.type === 'inbound-rtp' && r.kind === 'video' && r.framesDecoded > 0) {
          firstDecoded = true;
          clearInterval(fast);
          log('first-frame-decoded', { framesDecoded: r.framesDecoded, sinceOffer: Date.now() - tOffer });
        }
      });
    }, 20);
  }

  let n = 0;
  const timer = setInterval(async () => {
    n++;
    const s = await pc.getStats();
    const rep = {};
    s.forEach((r) => {
      if (r.type === 'outbound-rtp') {
        rep['out_' + r.kind] = r.kind === 'video'
          ? { bytesSent: r.bytesSent, packetsSent: r.packetsSent, framesEncoded: r.framesEncoded, fps: r.framesPerSecond, w: r.frameWidth, h: r.frameHeight, enc: r.encoderImplementation, pli: r.pliCount, nack: r.nackCount }
          : { bytesSent: r.bytesSent, packetsSent: r.packetsSent };
      }
      if (r.type === 'media-source' && r.kind === 'audio') rep.mic = { audioLevel: r.audioLevel, totalAudioEnergy: r.totalAudioEnergy };
      if (r.type === 'inbound-rtp') {
        rep['in_' + r.kind] = r.kind === 'video'
          ? { bytesReceived: r.bytesReceived, packetsReceived: r.packetsReceived, packetsLost: r.packetsLost, framesDecoded: r.framesDecoded, keyFramesDecoded: r.keyFramesDecoded, framesDropped: r.framesDropped, fps: r.framesPerSecond, w: r.frameWidth, h: r.frameHeight, dec: r.decoderImplementation, pliSent: r.pliCount, nackSent: r.nackCount }
          : { bytesReceived: r.bytesReceived, packetsReceived: r.packetsReceived, packetsLost: r.packetsLost, audioLevel: r.audioLevel, totalAudioEnergy: r.totalAudioEnergy, totalSamplesReceived: r.totalSamplesReceived, concealedSamples: r.concealedSamples, jitterBufferDelay: r.jitterBufferDelay, jitterBufferEmittedCount: r.jitterBufferEmittedCount };
      }
    });
    if (n === 1 || n % 10 === 0) rep.pair = await selectedPair(pc);
    log('stats', { n, pc: pc.connectionState, ...rep });
    if (n >= SECS) {
      clearInterval(timer);
      log('done');
      pc.close();
    }
  }, 1000);
}

main().catch((e) => log('fatal', { msg: String(e && (e.stack || e)) }));
