# Usul

**Sadece sesin.**

![Usul'un simgesi: açık, kapalı ve sorun var durumlarında](assets/status-icons.png)

Usul, Windows için bir mikrofon gürültü bastırma uygulaması. Klavye tıkırtısını, fan ve klima uğultusunu, sokak sesini ve evdeki konuşmaları ayıklar. Karşı tarafa yalnızca senin sesin ulaşır.

Temizlenen ses bir sanal mikrofona gider. Discord, Zoom, Teams, OBS ya da oyunlarda bu mikrofonu bir kez seçmen yeterli.

## Neden Usul?

AMD Software'in gürültü bastırma özelliği iyi çalışır, ama ona güvenmek zordur. Açık mı kapalı mı anlaşılmaz, kulaklık çıkarılıp takılınca çalışmayı bırakabilir, bazı sürücü güncellemelerinde hiç gelmez. Usul aynı modeli kendi başına, sade ve kararlı bir şekilde çalıştırır. AMD ekran kartı gerekmez.

## Özellikler

- **Her programda çalışır.** Temiz ses tek bir sanal mikrofondan çıkar; görüşme, kayıt ve oyun programlarının hepsi onu normal bir mikrofon gibi görür.
- **Saatin yanında sessizce durur.** Simgenin rengi durumu gösterir: yeşil açık, sarı kapalı, kırmızı bir sorun var. Tek tıkla açılıp kapanır.
- **Mikrofonunu sen seçersin.** Takılı mikrofonlar menüde listelenir.
- **Kendi başına idare eder.** Kulaklığı çıkarıp taktığında ya da bilgisayar uykudan uyandığında birkaç saniye içinde kaldığı yerden devam eder. İstersen Windows açılışında kendiliğinden başlar.
- **Hafiftir.** İşlemcide çalışır, ekran kartı gerektirmez. Tek bir dosyadır, kurulum gerektirmez.

## Gereksinimler

- Windows 10 veya 11
- [VB-CABLE](https://vb-audio.com/Cable/) sanal ses sürücüsü (ücretsiz)

## Kurulum

1. VB-CABLE'ı kur ve bilgisayarı yeniden başlat.
2. Usul.exe'yi bilgisayarında kalıcı bir klasöre koy, örneğin `Belgeler\Usul`.
3. Usul.exe'yi çalıştır. Simgesi saatin yanında, gizli simgelerin arasında belirir.

## Kullanım

1. Usul'un simgesine sağ tıkla ve **Mikrofon** menüsünden gerçek mikrofonunu seç.
2. Konuştuğun programda (Discord, Zoom, OBS...) mikrofon olarak **CABLE Output**'u seç.
3. Mikrofon seçtirmeyen programlar için Windows ses ayarlarında **CABLE Output**'u varsayılan mikrofon ve varsayılan iletişim cihazı yap.

Simgeye sol tıklamak gürültü bastırmayı açıp kapatır. Sağ tıklama menüsünde şunlar var:

![Usul'un sağ tıklama menüsü](assets/tray-menu.png)

| | |
|---|---|
| Gürültü bastırma | Açar ya da kapatır |
| Mikrofon | Dinlenecek mikrofonu seçer |
| Windows açılışında başlat | Usul'u her açılışta kendiliğinden başlatır |
| Yeniden başlat | Ses cihazlarını yeniden açar |
| Ayarları aç | Ayar dosyasını açar |
| Günlüğü aç | Usul'un olup biteni kaydettiği dosyayı açar |
| Çıkış | Usul'u kapatır |

Simge kırmızıysa üzerine gelince sebebini yazar. Ayrıntılar "Günlüğü aç" ile açılan dosyadadır.

## Ayarlar

Ayarlar `%APPDATA%\Usul\config.toml` dosyasında durur. Usul'un menüsünden açılır. Değişiklikler "Yeniden başlat" ile uygulanır.

| Ayar | Ne işe yarar | Varsayılan |
|---|---|---|
| `input_device` | Dinlenecek mikrofonun adı. Boşsa Windows'un varsayılan mikrofonu. Menüden seçince kendiliğinden yazılır. | Boş |
| `output_device` | Temiz sesin gönderildiği VB-CABLE girişinin adı. Windows'ta adını değiştirirsen burayı da değiştir. | `CABLE Input` |
| `strength` | Bastırma gücü. Yüksek değer aralardaki gürültüyü daha çok bastırır. | `2.0` |

## Ölçümler

AMD Ryzen 5 5600 işlemcili bir masaüstünde, USB-C EarPods ile ölçüldü.

| | |
|---|---|
| İşlemci kullanımı | Tek çekirdeğin yaklaşık %9'u |
| Bellek | 43 MB |
| Modelin işlem süresi | Her 8 ms'lik ses parçası için ortalama 0,20 ms |
| Gecikme | 70–85 ms (mikrofondan sanal mikrofona, VB-CABLE'ın yaklaşık 50 ms'si dahil) |
| Konuşma seviyesi | Korunur |
| Konuşma aralarındaki gürültü | Gerçek bir kayıtta yaklaşık 11 dB azaldı |
| Ses kalitesi (SI-SDR) | Yapay gürültülü bir kayıtta 5,1 dB'den 12,1 dB'ye çıktı |

SI-SDR, temizlenen sesin gürültüsüz orijinale ne kadar benzediğini ölçer. Yüksek olan daha iyidir.

### Model

| | |
|---|---|
| Ad | AMD STLN v2 (açık kaynaklı DTLN modelinin geliştirilmiş hali) |
| Boyut | 2,71 milyon parametre, 10,4 MB |
| Yapı | 3 katmanlı LSTM, katman başına 280 birim |
| Ses | 16 kHz, 32 ms pencere, 8 ms adım |

## Ne yapmaz?

- **Yalnızca konuşma için yapılmıştır.** Müzik, şarkı ya da enstrüman sesini de gürültü sayıp bastırabilir.
- **Ses telefon kalitesinin üstünde, stüdyo kalitesinin altındadır.** Model 16 kHz'de çalışır, yani 8 kHz'in üstündeki sesleri taşımaz. Konuşma için bu fark edilmez, ama müzik kaydı için uygun değildir.
- **Yalnızca mikrofonu temizler.** Karşı taraftan gelen sesi temizlemez.
- **Yalnızca Windows'ta çalışır.**

## Atıf

Usul'un kullandığı gürültü bastırma modeli AMD Software: Adrenalin Edition'ın bir parçasıdır ve telif hakkı Advanced Micro Devices, Inc.'e aittir. Model, kişisel ve ticari olmayan kullanım için değiştirilmeden yer alır. Usul'un AMD ile bir bağlantısı yoktur. Ayrıntılar için: [models/amd/NOTICE.md](models/amd/NOTICE.md)
