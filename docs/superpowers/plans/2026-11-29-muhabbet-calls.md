# Muhabbet Faz 2 — Çağrılar

Durum: taslak. Çalışma dalı `muhabbet/calls`, taban `b215380`. Yayın ve uzak dal güncellemesi kapsam dışı.

## 1. Keşif ve sözleşme

- [ ] Keşif dalındaki SFU ve WebView2 probunu, çağrı spesifikasyonunu ve mevcut WebSocket oturum akışını incele.
- [ ] `docs/PROTOCOL.md` çağrı bölümünde yaşam döngüsünü, üyelik ve yetki kurallarını, SDP yeniden tekliflerini, MID/MSID eşleşmesini, medya durumunu ve çağrı geçmişini tanımla.

## 2. Sunucu

- [ ] `crates/server/src/tests/calls.rs` ile çağrı yaşam döngüsü, DM/grup sınırları, yetkisiz istekler ve parça eşlemesi için önce başarısız test yaz.
- [ ] Axum WebSocket üzerinden kimlik ve üyelik kontrolünü, eylem sınırını ve yeniden bağlantıyı uygula. Oda durumunu bellekte tut.
- [ ] str0m `=0.26.0` ile tek UDP soketinde bağlantı başına RTC, STUN adres eşleşmesi, paket sırası ve 500 ms PLI/FIR sınırını uygula. Paket alımını ayrı iş parçacığına al.
- [ ] UDP yedeğini ve zaman aşımını sözleşmeye kaydet. Yedek modda kamera kapalı; kimlik bilgilerini URL’ye koyma.

## 3. Arayüz ve WebView2

- [ ] `scripts/test-muhabbet-ui.cjs` ile saf çağrı yardımcılarını, DOM kimliklerini ve pencere katmanlarını test et.
- [ ] `crates/desktop/ui/call.js` ve ilgili arayüzde gelen çağrı, katılımcı kartları, mikrofon, hoparlör, kamera ve ekran paylaşımı kontrollerini Türkçe ekle.
- [ ] Tauri WebView2 izin olayını yalnızca uygulama kökenine bağla. Mevcut GhostChat kayıtlarına dokunma.

## 4. Doğrulama ve teslim

- [ ] Yerel Chrome ve WebView2 probunda bir yayıncı ve bir izleyiciyi çalıştır. Ses alımını, artan `framesDecoded` değerini ve paket kaybını ölç. Test soketleri yalnızca loopback.
- [ ] Her commit öncesinde format, kilitli sunucu ve masaüstü testleri, Node testleri ve sözdizimi, `cargo audit` ve `git diff --check` çalıştır.
- [ ] VOICE, DEPLOYMENT, SECURITY, README ve Türkçe sürüm notlarını güncelle. Üretilmiş masaüstü şemalarını commit dışında bırak.
- [ ] `CALLS_REPORT.md` içinde test çıktıları, gerçek cihaz ve NAT sınırlamaları ve yayın öncesi işler yer alsın.
