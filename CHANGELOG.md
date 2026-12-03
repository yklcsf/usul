# Değişiklik Günlüğü

Bu projedeki önemli değişiklikler burada tutulur.
Biçim [Keep a Changelog](https://keepachangelog.com/tr-TR/1.1.0/) standardına dayanır. Sürüm numaraları yıl.sürüm.düzeltme düzenindedir (örneğin 27.1, 27.1.1).

## [Yayınlanmadı]

### Eklendi
- Mikrofon sesini gerçek zamanlı temizleyip VB-CABLE sanal mikrofonuna aktaran uygulama.
- Durumu renginden anlaşılan, Usul'a özel tepsi simgesi. Aynı simge Usul.exe dosyasında da görünür. Tıklayınca açılıp kapanır, sağ tıklayınca menü açılır.
- Kapalıyken ses kesilmez, temizlenmeden geçer.
- Konuşma sesi kısılmaz. Modelin sesi yarıya indirmesi telafi edilir.
- Mikrofon, sanal kablo ve bastırma gücü için ayar dosyası.
- Tepsi menüsünden mikrofon seçimi. Böylece sanal mikrofon Windows'un varsayılan mikrofonu yapılabilir.
- Usul aynı anda yalnızca bir kez açılabilir.
- Tek dosya: usul.exe dışında hiçbir şey gerekmez, Visual C++ paketi de kurulmasına gerek yok.
- Tepsi menüsünde "Windows açılışında başlat" seçeneği.
- Olup biteni kaydeden bir günlük dosyası. Tepsi menüsündeki "Günlüğü aç" ile açılır.
- Ses işleme beklenmedik bir hatayla durursa Usul kendini yeniden başlatır.
- Kulaklık çıkarılıp takılınca ya da sanal kablo bir süre kullanılamazsa Usul kendiliğinden toparlanır. Yeniden başlatmaya gerek kalmaz.
- Ekran paylaşımı ve kayıt programları sesini ikinci kez yakalamaz. Örneğin Discord'da tüm ekran paylaşılırken sesin karşı tarafa iki kez gitmez.
