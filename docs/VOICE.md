# Muhabbet çağrıları — Faz 2 geliştirme dalı

DM veya grup başlığındaki **Ara** düğmesi davet gönderir. Davetli **Kabul et** veya **Reddet** seçeneklerinden birini kullanır. Çağrı sürerken sohbet başlığından katılmak mümkündür. DM iki, grup en fazla on katılımcı alır.

Mikrofon izni verilirse uygulama ses parçasını sunucuya gönderir. Cihaz bulunamazsa dinleyici olarak bağlantı kurmayı dener. **Mikrofonu kapat** yerel mikrofon parçasını devre dışı bırakır; **Sesi kapat** gelen seslerin bu cihazda oynatılmasını susturur. İkisi bağımsızdır. Aramadan ayrılınca yerel kayıt parçaları durdurulur.

Bağımsız sunucuda `GHOSTCHAT_MEDIA_ADVERTISE_IP` istemcilerin erişebildiği sunucu IP adresidir. `GHOSTCHAT_MEDIA_UDP_PORT` varsayılan olarak `38242` değerini alır. Her istemci ayrı bir WebRTC bağlantısıyla bu sunucuya bağlanır. Sunucu medya paketlerine erişebildiği için bu model uçtan uca şifreleme sağlamaz.

Bu dal henüz yayın kabulünden geçmedi. Gerçek istemcilerde çift yönlü ses ölçümü, kamera ve ekran paylaşımı, WebView2 izin arayüzü ve UDP engellendiğinde yedek aktarım açık işlerdir. Test kapsamı için [çağrı raporuna](superpowers/plans/CALLS_REPORT.md) bakın.
