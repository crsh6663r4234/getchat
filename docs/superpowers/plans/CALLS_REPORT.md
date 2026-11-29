# Faz 2 çağrı doğrulaması — ara kayıt

Çalışma dalı `muhabbet/calls`. Bu kayıt yayın kabulü değildir.

| Kontrol | Gözlem |
| --- | --- |
| Sunucu testleri | İmza kitaplığı değişiminden sonra seri koşuda 162 geçti, 1 atlandı. Paralel koşuda `a_huge_user_list_is_capped` iki saniye sınırını aştı. |
| Masaüstü Rust | 5 test geçti. |
| İki WebSocket oturumu | DM zili, ret, geçersiz çağrı kimliği, çalışan çağrıya katılma, ayrılma ve yinelenmeyen geçmiş kaydı doğrulandı. |
| Medya birim testleri | Hatalı SDP, yayıncıya recvonly yanıtı ve yalnızca sunucu adayı, loopback UDP okuyucusunun kapanması: 3 geçti. |
| Bağımlılıklar | Yeni kilit dosyası 675 bağımlılık içeriyor. 1589 kayıtlı bildirimle `cargo audit --no-fetch` başarılı. Sekiz uyarı kaldı. |
| Masaüstü JS | UI testleri 37/37. Yayın testleri 8/8; PyYAML ile çalışan alt kontroller atlandı. |

## Yayın öncesi açık işler

- Oda ve kaynak bazında RTP aktarımı, yeniden teklif, PLI/FIR, yeniden iletim sıralaması ve medya erişiminin iptali.
- İstemcide mikrofon, kamera ve ekran yakalama; WebView2 köken ve kullanıcı onayı; UDP engellendiğinde ses ve ekran yedeği.
- Ürün sürümünde Chrome ve WebView2 ile ses ve çözülen kare sayısı ölçümü. Keşif dalındaki ölçümler bu ürünün ölçümü değildir.
- Gerçek kamera, iki ayrı bilgisayar ve NAT üzerinden doğrulama yapılmadı.
