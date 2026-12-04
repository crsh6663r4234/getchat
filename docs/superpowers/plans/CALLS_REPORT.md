# Muhabbet 6.0.0 — Faz 2 çağrı raporu

5 Aralık 2026. Windows üzerinde yerel ürün sunucusu, ürünün çağrı modülü ve geçici hesaplar kullanıldı. Chrome ve Tauri/WebView2 testleri yapay mikrofon, kamera ve hareketli ekran kaynağıyla çalıştı. WebView2 uygulama kökeninde izin verilmeden mikrofon açma denemesi reddedildi.

| İstemci ve taşıma | Alınan ses örnekleri (iki alıcı) | İzleyicide çözülen video kareleri | Kayıp paket |
| --- | --- | --- | --- |
| Chrome UDP | 38.880 / 38.400 | iki akışta 6 ve 4 | 0 |
| Chrome TCP | 80.160 / 81.600 | ekranda 4 | 0 |
| WebView2 UDP | 31.680 / 30.720 | iki akışta 4 ve 7 | 0 |
| WebView2 TCP | 84.000 / 84.960 | ekranda 4 | 0 |

Her koşuda paylaşımı durdurunca alıcının ekran videosu kalktı. Ayrılınca bağlantılar, oynatıcılar ve yakalama parçaları kapandı. Üç kişilik Chrome grubunda herkes diğer iki sesi aldı. İkinci kişi ayrıldıktan sonra üçüncü kişinin kamera/ekran sayaçları 5/15 kareden 15/28 kareye çıktı.

İki hata giderildi. Chromium alıcı eşlemesini korumak için boş medya kanalları hazır tutuluyor. Sunucu üyelik ve kaynak değişiminde yeni parça eşlemesini teklif ediyor. Kanal yönü değişmediyse SDP tekrar gönderilmiyor. TCP okumalarında birden fazla paket geldiğinde her paket arasında str0m çıktısı işleniyor.

## Kontroller

- Rust masaüstü ve sunucu testleri seri koşuda 171 geçti. Ayrı Redis gerektiren 1 test atlandı.
- Node arayüz testleri 40/40, yayın testleri 8/8 geçti. Kimlik, sürüm eşleşmesi, PyYAML ve tüm arayüz JavaScript sözdizimi kontrolleri geçti.
- Rust biçimlendirme ve Git fark kontrolü geçti. Cargo audit başarılı, 10 uyarı bildirdi.
- Medya testini yinelemek için geçici veritabanıyla yerel sunucuyu başlatın. node scripts/probe-call-browser.mjs PORT komutuna TCP için --tcp, Windows için --webview2 ekleyin. Windows test penceresini cargo build --locked -p ghostchat-desktop --example call_webview_probe ile derleyin.

## Sınırlar

Kısa yerel ölçümler gerçek kamera, fiziksel ekran seçicisi, iki farklı bilgisayar, NAT, uzun görüşme veya internet kalitesini doğrulamıyor. On kişilik sınır birim testinde kontrol edildi. Canlı VDS üzerinde medya adresi ve 38242 UDP/TCP erişimi ayrıca doğrulanmalı. TCP yedeğinde kamera kapalıdır. Medya sunucuda çözülür. Eski GhostChat verileri diskte kalır ve Muhabbet hesaplarına aktarılmaz.
