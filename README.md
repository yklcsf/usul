# Usul

**Sadece sesin.**

Usul, Windows için bir mikrofon gürültü bastırma uygulaması. Klavye tıkırtısını, fan ve klima uğultusunu, ortamdaki konuşmaları ayıklar. Karşı tarafa yalnızca senin sesin ulaşır.

Temizlenen ses tek bir sanal mikrofona aktarılır. Discord, Zoom, Teams, OBS ya da oyunlarda bu mikrofonu bir kez seçmen yeterli.

## Neden Usul?

AMD Software'in gürültü bastırma özelliği iyi çalışır, ama ona güvenmek zordur. Açık mı kapalı mı anlaşılmaz, kulaklık takılınca ayarlar sıfırlanır, bazı sürücü güncellemelerinde özellik hiç gelmez. Usul aynı modeli kendi başına, sade ve kararlı bir şekilde çalıştırır.

## Özellikler

- Durumunu simgesinin rengiyle gösterir: yeşil çalışıyor, sarı kapalı, kırmızı bir sorun var.
- Her cihazın ayarını ayrı hatırlar. Kulaklık takıldığında kendiliğinden ona geçer.
- İşlemcide çalışır, ekran kartı gerektirmez.
- Arka planda başka hiçbir şey çalıştırmaz.

## Ölçümler

Geliştirme sürümüyle, AMD Ryzen 5 5600 işlemcili bir masaüstünde ölçüldü.

| | |
|---|---|
| İşlemci kullanımı | Tek çekirdeğin yaklaşık %9'u |
| Bellek | 58 MB |
| Modelin işlem süresi | Her 8 ms'lik ses parçası için ortalama 0,33 ms |
| Gecikme | Yaklaşık 80 ms (hesaplanan) |
| Konuşma seviyesi | Korunur. AMD Software'de yaklaşık 6 dB kısılır. |
| Konuşma aralarındaki gürültü | Gerçek bir kayıtta yaklaşık 13 dB azaldı |
| Ses kalitesi (SI-SDR) | Yapay gürültülü bir kayıtta 5,1 dB'den 12,1 dB'ye çıktı |

SI-SDR, temizlenen sesin gürültüsüz orijinale ne kadar benzediğini ölçer. Yüksek olan daha iyidir.

### Model

| | |
|---|---|
| Ad | AMD STLN v2 (açık kaynaklı DTLN modelinin geliştirilmiş hali) |
| Boyut | 2,71 milyon parametre, 10,4 MB |
| Yapı | 3 katmanlı LSTM, katman başına 280 birim |
| Ses | 16 kHz, 32 ms pencere, 8 ms adım |

## Gereksinimler

- Windows 10 veya 11
- [VB-CABLE](https://vb-audio.com/Cable/) sanal ses sürücüsü

## Durum

Geliştiriliyor. İlk sürüm 27.1 olacak.

## Atıf

Usul'un kullandığı gürültü bastırma modeli AMD Software: Adrenalin Edition'ın bir parçasıdır ve telif hakkı Advanced Micro Devices, Inc.'e aittir. Model, kişisel ve ticari olmayan kullanım için değiştirilmeden yer alır. Usul'un AMD ile bir bağlantısı yoktur. Ayrıntılar için: [models/amd/NOTICE.md](models/amd/NOTICE.md)
