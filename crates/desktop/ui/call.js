// Each call owns its capture tracks, playback elements and SFU connection.
export function readCallLevels(stats) {
  let level = 0;
  let protocol;
  for (const value of stats.values()) {
    if (value.type === 'media-source' && value.kind === 'audio') level = value.audioLevel ?? 0;
    if (value.type === 'transport' && value.selectedCandidatePairId) {
      const pair = stats.get(value.selectedCandidatePairId);
      protocol = stats.get(pair?.remoteCandidateId)?.protocol;
    }
  }
  return { level, protocol };
}

export function applyCallAudio(session) {
  for (const track of session.stream?.getAudioTracks() ?? []) track.enabled = !session.muted;
  for (const player of session.players) player.muted = session.deafened;
}

export function remoteSource(participants, selfId, mid) {
  const local = participants.find(p => p.userId === selfId);
  const index = Number(mid) - 3;
  if (!local || !Number.isInteger(index) || index < 0 || index >= 27) return null;
  const offset = Math.floor(index / 3);
  const seat = offset < local.seat ? offset : offset + 1;
  const owner = participants.find(p => p.seat === seat);
  if (!owner) return null;
  const source = ['microphone', 'camera', 'screen'][index % 3];
  if (source !== 'microphone' && !owner[source]) return null;
  return { userId: owner.userId, source };
}

export function createCallMedia(send, notify, displayName = String, authorize = async () => true) {
  let active;
  let wanted;
  let revision = 0;

  function close() {
    wanted = undefined;
    const previous = active;
    active = undefined;
    if (!previous) return;
    clearInterval(previous.monitor);
    clearTimeout(previous.deadline);
    clearTimeout(previous.subscriptionDeadline);
    previous.peer.close();
    previous.stream?.getTracks().forEach(track => track.stop());
    for (const sender of Object.values(previous.video)) sender.track?.stop();
    previous.stage?.remove();
    for (const player of previous.players) { player.srcObject = null; player.remove(); }
  }

  function fail(session, message) {
    if (active !== session) return;
    close();
    send({ type: 'callLeave', convoId: session.convoId, callId: session.id });
    notify(message);
  }

  async function update(convoId, call, me, capacity) {
    if (active?.convoId === convoId && (!call || active.id !== call.id || !call.participants.some(p => p.userId === me))) close();
    if (active?.convoId === convoId && active.id === call?.id) {
      active.roster = call.participants;
      for (const refresh of active.refreshVideo.values()) refresh();
      subscribe(active);
    }
    if (wanted !== convoId || active || !call?.participants.some(p => p.userId === me)) return;
    const peer = new RTCPeerConnection({ iceServers: [], bundlePolicy: 'max-bundle' });
    const session = { peer, convoId, id: call.id, revision: ++revision, players: [], muted: false, deafened: false, video: {}, changing: new Set() };
    active = session;
    session.roster = call.participants;
    session.me = me;
    session.receiverTracks = new Set();
    session.refreshVideo = new Map();
    try {
      peer.ontrack = ({ track, transceiver }) => {
        if (active !== session) return;
        if (session.receiverTracks.has(track)) return;
        session.receiverTracks.add(track);
        if (track.kind === 'video') {
          let video;
          let label;
          const hide = () => { if (video) { video.srcObject = null; video.remove(); label.remove(); video = undefined; } };
          const show = () => {
            const owner = remoteSource(session.roster, me, transceiver.mid);
            if (!owner || track.muted || track.readyState === 'ended' || active !== session) { hide(); return; }
            const title = displayName(owner.userId) + (owner.source === 'screen' ? ' · Ekran paylaşımı' : ' · Kamera');
            if (video) { label.textContent = title; return; }
            if (!session.stage) {
              session.stage = document.createElement('section');
              session.stage.className = 'call-video-stage';
              session.stage.setAttribute('aria-label', 'Görüşme görüntüleri');
              document.body.append(session.stage);
            }
            video = document.createElement('video');
            video.autoplay = true;
            video.playsInline = true;
            video.controls = true;
            video.muted = true;
            video.srcObject = new MediaStream([track]);
            label = document.createElement('span');
            label.textContent = title;
            session.stage.append(label, video);
          };
          session.refreshVideo.set(transceiver.mid, show);
          track.onunmute = show;
          track.onmute = hide;
          track.onended = hide;
          if (!track.muted) show();
          return;
        }
        const player = document.createElement('audio');
        player.srcObject = new MediaStream([track]);
        session.players.push(player);
        applyCallAudio(session);
        document.body.append(player);
        player.play().catch(() => { if (active === session) notify('Görüşme sesi oynatılamadı.'); });
      };
      session.monitor = setInterval(async () => {
        if (session.polling || peer.connectionState !== 'connected') return;
        session.polling = true;
        try {
          const { level, protocol } = readCallLevels(await peer.getStats());
          if (active !== session) return;
          if (protocol === 'tcp' && !session.tcp) notify('Yedek bağlantı etkin. Ses ve ekran paylaşılabilir. Kamera kapalı.');
          session.tcp = protocol === 'tcp';
          if (session.tcp && session.video.camera?.track) await toggleVideo(convoId, 'camera');
          if (active !== session) return;
          const speaking = !session.muted && level > (session.speaking ? 0.015 : 0.035);
          if (speaking !== Boolean(session.speaking)) {
            session.speaking = speaking;
            send({ type: 'callMediaState', convoId, callId: session.id, speaking });
          }
        } catch { /* A closing peer can reject an outstanding stats request. */ }
        finally { session.polling = false; }
      }, 400);
      let stream;
      try {
        if (await authorize('microphone') && active === session) {
          stream = await navigator.mediaDevices.getUserMedia({ audio: true });
        }
      }
      catch { if (active === session) notify('Mikrofon kullanılamıyor. Dinleyici olarak katıldın.'); }
      if (active !== session) { stream?.getTracks().forEach(track => track.stop()); return; }
      session.stream = stream;
      const track = stream?.getAudioTracks()[0];
      if (!track) setAudio(convoId, 'muted', true);
      applyCallAudio(session);
      peer.addTransceiver(track || 'audio', track ? { direction: 'sendonly', streams: [stream] } : { direction: 'sendonly' });
      for (const source of ['camera', 'screen']) session.video[source] = peer.addTransceiver('video', { direction: 'sendonly' }).sender;
      for (let i = 1; i < capacity; i++) {
        peer.addTransceiver('audio', { direction: 'recvonly' });
        peer.addTransceiver('video', { direction: 'recvonly' });
        peer.addTransceiver('video', { direction: 'recvonly' });
      }
      // Match the SFU codecs on every slot. A full browser codec list on
      // thirty transceivers exceeds the signalling size limit in groups.
      for (const transceiver of peer.getTransceivers()) {
        const kind = transceiver.receiver.track.kind;
        const supported = kind === 'audio' ? ['audio/opus'] : ['video/vp8', 'video/rtx'];
        const codecs = RTCRtpReceiver.getCapabilities(kind).codecs
          .filter(codec => supported.includes(codec.mimeType.toLowerCase()));
        transceiver.setCodecPreferences(codecs);
      }
      await peer.setLocalDescription(await peer.createOffer());
      if (active !== session) return;
      const failed = () => fail(session, 'Ses bağlantısı kurulamadı. Sunucunun medya bağlantısını kontrol edip tekrar katıl.');
      session.deadline = setTimeout(failed, 30000);
      peer.onconnectionstatechange = () => {
        if (active !== session) return;
        if (peer.connectionState === 'connected') clearTimeout(session.deadline);
        if (peer.connectionState === 'disconnected') {
          clearTimeout(session.deadline);
          session.deadline = setTimeout(failed, 30000);
        }
        if (peer.connectionState === 'failed') failed();
      };
      if (active === session) send({ type: 'callOffer', convoId, callId: call.id, revision: session.revision, sdp: peer.localDescription.sdp });
    } catch { fail(session, 'Ses bağlantısı kurulamadı.'); }
  }

  async function answer(event) {
    const session = active;
    if (!session || session.id !== event.callId || session.convoId !== event.convoId || session.revision !== event.revision) return;
    try {
      await session.peer.setRemoteDescription({ type: 'answer', sdp: event.sdp });
      if (active === session) { session.negotiated = true; subscribe(session); }
    }
    catch { fail(session, 'Sunucunun ses yanıtı uygulanamadı.'); }
  }

  function subscribe(session) {
    if (!session.negotiated || session.pendingRevision) return;
    const topology = JSON.stringify(session.roster.filter(p => p.userId !== session.me)
      .map(p => [p.userId, p.seat, p.camera, p.screen]));
    if (session.topology === topology) return;
    session.topology = topology;
    session.pendingRevision = ++revision;
    session.subscriptionDeadline = setTimeout(() => fail(session, 'Görüşme güncellenemedi. Tekrar katılabilirsin.'), 30000);
    send({ type: 'callSubscribe', convoId: session.convoId, callId: session.id, revision });
  }

  async function subscription(event) {
    const session = active;
    if (!session || session.id !== event.callId || session.convoId !== event.convoId || event.revision !== session.pendingRevision) return;
    try {
      if (event.type === 'callSubscriptionFailed') throw Error('negotiation');
      if (event.type === 'callSubscriptionOffer' && event.sdp) {
        await session.peer.setRemoteDescription({ type: 'offer', sdp: event.sdp });
        await session.peer.setLocalDescription(await session.peer.createAnswer());
        if (active === session) send({ type: 'callSubscriptionAnswer', convoId: session.convoId, callId: session.id, revision: event.revision, sdp: session.peer.localDescription.sdp });
        return;
      }
      clearTimeout(session.subscriptionDeadline);
      session.pendingRevision = 0;
      subscribe(session);
    } catch {
      if (active === session) {
        send({ type: 'callLeave', convoId: session.convoId, callId: session.id });
        close(); notify('Medya bağlantısı yenilenemedi. Çağrıya tekrar katılabilirsin.');
      }
    }
  }

  function setAudio(convoId, key, value) {
    if (!active || active.convoId !== convoId || !['muted', 'deafened'].includes(key)) return;
    if (key === 'muted' && !value && !active.stream?.getAudioTracks().some(track => track.readyState === 'live')) {
      notify('Kullanılabilir mikrofon yok.');
      return;
    }
    active[key] = value;
    applyCallAudio(active);
    send({ type: 'callMediaState', convoId, callId: active.id, [key]: value });
  }

  async function toggleVideo(convoId, source) {
    const session = active;
    const sender = session?.video[source];
    if (!sender || session.convoId !== convoId || session.changing.has(source)) return;
    if (source === 'camera' && session.tcp && !sender.track) {
      notify('Yedek bağlantıda yalnız ses ve ekran paylaşılabilir.');
      return;
    }
    session.changing.add(source);
    let capture;
    try {
      if (sender.track) {
        const old = sender.track;
        await sender.replaceTrack(null);
        old.stop();
        if (active === session) send({ type: 'callMediaState', convoId, callId: session.id, [source]: false });
        return;
      }
      if (!await authorize(source) || active !== session) return;
      capture = source === 'camera' ? await navigator.mediaDevices.getUserMedia({ video: true }) : await navigator.mediaDevices.getDisplayMedia({ video: true, audio: false });
      const video = capture.getVideoTracks()[0];
      if (active !== session || !video) return;
      await sender.replaceTrack(video);
      if (active === session) send({ type: 'callMediaState', convoId, callId: session.id, [source]: true });
      video.onended = () => {
        if (active !== session || sender.track !== video) return;
        send({ type: 'callMediaState', convoId, callId: session.id, [source]: false });
        sender.replaceTrack(null).catch(() => {});
      };
      if (active === session) capture = undefined;
    } catch { if (active === session) notify('Görüntü kaynağı açılamadı.'); }
    finally { capture?.getTracks().forEach(track => track.stop()); session.changing.delete(source); }
  }

  return { update, answer, subscription, close, setAudio, toggleVideo, request(convoId) { if (!active) wanted = convoId; } };
}
