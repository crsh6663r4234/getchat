// Each call owns its capture tracks, playback elements and SFU connection.
export function applyCallAudio(session) {
  for (const track of session.stream?.getAudioTracks() ?? []) track.enabled = !session.muted;
  for (const player of session.players) player.muted = session.deafened;
}

export function createCallMedia(send, notify) {
  let active;
  let wanted;
  let revision = 0;

  function close() {
    wanted = undefined;
    const previous = active;
    active = undefined;
    if (!previous) return;
    previous.peer.close();
    previous.stream?.getTracks().forEach(track => track.stop());
    for (const player of previous.players) { player.srcObject = null; player.remove(); }
  }

  async function update(convoId, call, me, capacity) {
    if (active?.convoId === convoId && (!call || active.id !== call.id || !call.participants.some(p => p.userId === me))) close();
    if (wanted !== convoId || active || !call?.participants.some(p => p.userId === me)) return;
    const peer = new RTCPeerConnection({ iceServers: [], bundlePolicy: 'max-bundle' });
    const session = { peer, convoId, id: call.id, revision: ++revision, players: [], muted: false, deafened: false };
    active = session;
    try {
      peer.ontrack = ({ track }) => {
        if (active !== session) return;
        const player = document.createElement('audio');
        player.srcObject = new MediaStream([track]);
        session.players.push(player);
        applyCallAudio(session);
        document.body.append(player);
        player.play().catch(() => { if (active === session) notify('Görüşme sesi oynatılamadı.'); });
      };
      let stream;
      try { stream = await navigator.mediaDevices.getUserMedia({ audio: true }); }
      catch { if (active === session) notify('Mikrofon kullanılamıyor. Dinleyici olarak katıldın.'); }
      if (active !== session) { stream?.getTracks().forEach(track => track.stop()); return; }
      session.stream = stream;
      const track = stream?.getAudioTracks()[0];
      if (!track) setAudio(convoId, 'muted', true);
      applyCallAudio(session);
      if (track) peer.addTransceiver(track, { direction: 'sendonly', streams: [stream] });
      for (let i = 1; i < capacity; i++) peer.addTransceiver('audio', { direction: 'recvonly' });
      await peer.setLocalDescription(await peer.createOffer());
      if (active === session) send({ type: 'callOffer', convoId, callId: call.id, revision: session.revision, sdp: peer.localDescription.sdp });
    } catch { if (active === session) { close(); notify('Ses bağlantısı kurulamadı.'); } }
  }

  async function answer(event) {
    const session = active;
    if (!session || session.id !== event.callId || session.convoId !== event.convoId || session.revision !== event.revision) return;
    try { await session.peer.setRemoteDescription({ type: 'answer', sdp: event.sdp }); }
    catch { if (active === session) { close(); notify('Sunucunun ses yanıtı uygulanamadı.'); } }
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

  return { update, answer, close, setAudio, request(convoId) { if (!active) wanted = convoId; } };
}
