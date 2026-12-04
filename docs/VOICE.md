# Muhabbet çağrıları

DM veya grup başlığındaki **Ara** düğmesi davet gönderir. Davetli **Kabul et** veya **Reddet** seçeneklerinden birini kullanır. Çağrı sürerken sohbet başlığından katılmak mümkündür. DM iki, grup en fazla on katılımcı alır.

Mikrofon izni verilirse uygulama ses parçasını sunucuya gönderir. Cihaz bulunamazsa dinleyici olarak bağlantı kurmayı dener. **Mikrofonu kapat** yerel mikrofon parçasını devre dışı bırakır; **Sesi kapat** gelen seslerin bu cihazda oynatılmasını susturur. İkisi bağımsızdır. Aramadan ayrılınca yerel kayıt parçaları durdurulur.

Bağımsız sunucuda `GHOSTCHAT_MEDIA_ADVERTISE_IP` istemcilerin erişebildiği sunucu IP adresidir. `GHOSTCHAT_MEDIA_UDP_PORT` varsayılan olarak `38242` değerini alır. Her istemci ayrı bir WebRTC bağlantısıyla bu sunucuya bağlanır. Sunucu medya paketlerine erişebildiği için bu model uçtan uca şifreleme sağlamaz.

Görüşme sırasında kamerayı ve ekranı ayrı ayrı açıp kapatabilirsiniz. Paylaşımı sonlandırdığınızda o görüntü diğer katılımcıların ekranından kalkar. Konuşan kişinin profil resmi vurgulanır. UDP kullanılamadığında uygulama, medya portuna TCP üzerinden bağlanabiliyorsa ses ve ekran paylaşımını sürdürür. TCP yedeğinde kamera kapalıdır.

Windows’ta mikrofon veya kamera açılmıyorsa Ayarlar içindeki gizlilik izinlerinde masaüstü uygulamalarının cihaza erişebildiğini kontrol edin. Ekran paylaşırken yalnızca göstermek istediğiniz pencereyi veya ekranı seçin.

Sunucu yeniden başladığında açık görüşmeler kapanır. Yeniden bağlandıktan sonra sohbetten yeni bir çağrı başlatabilirsiniz. Sunucu kurulumu için [dağıtım kılavuzuna](DEPLOYMENT.md), kullanılan cihazlar ve test koşulları için [çağrı raporuna](superpowers/plans/CALLS_REPORT.md) bakın.
