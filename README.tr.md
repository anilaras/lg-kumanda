# LG Kumanda

Türkçe | **[English](README.md)**

**LG NetCast (2012–2013) Smart TV'ler** için **Linux ve Windows** kumanda ve canlı yayın izleme
programı. LG'nin desteğini kestiği ve uygulama mağazalarından kaldırdığı *LG TV Remote* Android
uygulamasının yerini tutar.

Rust ile yazılmıştır. Her şey tek pencerede çalışır; harici oynatıcı (mpv, VLC vb.) gerekmez.
Arayüz Türkçe ve İngilizce kullanılabilir.

## Özellikler

- **Otomatik TV bulma**: ağdaki LG TV'leri kendiliğinden bulur
- **Eşleştirme**: TV ekranında çıkan anahtarla bir kez eşleştirilir, sonra hatırlanır
- **Tam kumanda**: güç, kaynak, Home, menüler, yön tuşları, OK/Geri/Çıkış, ses, kanal,
  sayılar, renkli tuşlar ve medya tuşları
- **Fare alanı**: sürükleyince TV'deki imleç hareket eder, tıklayınca seçer, tekerlek kaydırır
- **Yazı gönderme**: TV'deki arama kutularına bilgisayar klavyesiyle yazı yazar
- **Kanal listesi**: listeden tıklayarak kanal değiştirme
- **TV yayınını izleme**: TV görüntüsü ve sesi uygulamanın içinde oynar (orijinal uygulamadaki
  "2nd TV" özelliği); tam ekran desteklenir
- **Klavye kısayolları**: kumanda tuşları klavyeden de kullanılabilir

## İndirme

Hazır derlenmiş sürümler **[Releases](../../releases)** sayfasında:

| Sistem | Dosya | Çalıştırma |
|---|---|---|
| Windows 10/11 (64 bit) | `lg-kumanda-windows-x86_64.zip` | Zip'i açıp `lg-kumanda.exe`'yi çalıştırın |
| Linux (64 bit) | `lg-kumanda-linux-x86_64.tar.gz` | Arşivi açıp `./lg-kumanda` komutunu çalıştırın |

Linux'ta, açtığınız klasörde `./install.sh` komutunu çalıştırırsanız **LG Kumanda** ikonuyla birlikte
uygulama menüsüne eklenir. Yalnızca sizin kullanıcınız için kurar, `sudo` gerekmez.

İki sürüm de kendi başına çalışır. Linux sürümünde FFmpeg programın içine gömülüdür, Windows
zip'inde ise FFmpeg DLL'leri hazır gelir.

> **Windows:** İlk açılışta Windows Güvenlik Duvarı ağ izni isteyebilir. *Özel ağlar* için izin
> verin; TV'yi bulmak ve yayını almak için bu gerekli.

## Desteklenen TV'ler

2012–2013 yılı LG NetCast Smart TV'ler, yani orijinal *LG TV Remote* uygulamasıyla çalışan
modeller (42LA640S ile denendi). webOS işletim sistemli TV'ler (2014 ve sonrası) farklı bir
protokol kullanır ve desteklenmez.

TV yayınını izleme özelliği yalnızca orijinal uygulamada bunu destekleyen modellerde çalışır.

## Kullanım

1. TV'yi açın; bilgisayar ve TV aynı ağda olmalı.
2. Programı açın. TV'yi kendisi arar; bulamazsa üstteki kutuya TV'nin IP adresini yazın.
3. **"TV'de anahtarı göster"** düğmesine basın, TV ekranında çıkan sayıyı yazıp **Eşleştir**'e basın.
4. Sağdaki kumandayı kullanın ya da alttaki **"▶ TV yayınını izle"** ile yayını açın.

Eşleştirme anahtarı kullanıcı ayar klasöründe saklanır (Linux'ta
`~/.config/lg-kumanda/config.json`, Windows'ta `%APPDATA%\lg-kumanda\config.json`), yani bir kez
eşleştirmek yeterli. Başka bir TV'ye geçmek için **"TV değiştir / yeniden eşleştir"** düğmesine
basın. Sağ üstteki 🌐 düğmesi dili değiştirir.

### Klavye kısayolları

| Tuş | İşlev |
|---|---|
| Ok tuşları | Yön |
| Enter | OK |
| Backspace | Geri |
| Esc | Çıkış (tam ekrandayken tam ekrandan çıkar) |
| `+` / `−` | Ses aç / kıs |
| M | Sessiz |
| Page Up / Page Down | Kanal + / − |
| H | Home |
| 0–9 | Sayılar |
| F / F11 / videoya çift tıklama | Tam ekran |

### Komut satırı

```bash
lg-kumanda --kesif    # ağdaki LG TV'leri listeler
```

## Kaynaktan derleme

### Linux (Ubuntu / Debian)

```bash
sudo apt install cargo libclang-dev pkg-config \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev
cargo build --release
```

Program `target/release/lg-kumanda` olarak oluşur. Ses PulseAudio / PipeWire üzerinden, onlar
yoksa ALSA üzerinden çalınır.

### Windows

Rust (MSVC), LLVM (`libclang` için) ve başlık dosyaları ile import kütüphaneleri içeren bir FFmpeg 8
*shared* derlemesi gerekir (örneğin [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds)).

```powershell
$env:FFMPEG_DIR = "C:\yol\ffmpeg-n8.x-win64-lgpl-shared"
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cargo build --release
```

FFmpeg'in `bin\*.dll` dosyalarını `lg-kumanda.exe`'nin yanına kopyalayın.

Release'lerin tam olarak nasıl derlendiği
[`.github/workflows/release.yml`](.github/workflows/release.yml) dosyasında.

## Nasıl çalışır?

Program, orijinal Android uygulamasının (`com.lge.tv.remoteapps`, sürüm 5.4) yerel ağda
kullandığı protokolün aynısını kullanır. Yalnızca yerel ağdaki TV ile konuşur; internete veya LG
sunucularına bağlanmaz.

| İş | Protokol |
|---|---|
| TV bulma | UDP yayını → TV:9740. Paket: `[crc32][sürüm=1][uzunluk][MAC]["_lg_roap"]["Android"]` (big-endian). TV model adı ve MAC adresiyle cevap verir |
| Anahtarı göster | `POST :8080/roap/api/auth` → `<auth><type>AuthKeyReq</type></auth>` |
| Eşleştirme | `<auth><type>AuthReq</type><value>ANAHTAR</value></auth>`; cevapta `<session>` gelir |
| Tuş gönderme | `POST /roap/api/command` → `<command><name>HandleKeyInput</name><value>KOD</value></command>` |
| İmleç, tıklama, tekerlek | `HandleTouchMove` (x, y), `HandleTouchClick` ve `HandleTouchWheel` (up/down) komutları |
| Yazı | `POST /roap/api/event` → `<event><name>TextEdited</name><state>EditEnd</state><value>…</value></event>` |
| Veri okuma | `GET /roap/api/data?target=cur_channel`, `channel_list`, `caps` veya `securedKey` |
| Kanal değiştirme | `HandleChannelChange` (major, minor, sourceIndex, physicalNum) |

### TV yayını

1. TV'den `securedKey` alınır ve sabit bir maskeyle (`5aa1f411955f104a32297455fafd3718`)
   XOR'lanarak 16 baytlık AES-128 anahtarı elde edilir.
2. `2ndTVStreaming` komutu (`value=start`, `duration=3000`, `fileNum=2`) gönderilir.
3. Yayın sürdüğü müddetçe 2 saniyede bir `2ndTVState` / `alive` olayı gönderilir.
4. TV, `http://TV:8060/index.m3u8` adresinden AES-128 ile şifrelenmiş bir HLS akışı sunar.
5. Program, şifre anahtarını veren küçük bir iç sunucu üzerinden bu akışı alır. Video ve ses
   FFmpeg ile çözülüp pencerede ve hoparlörde oynatılır.

### Kod yapısı

| Dosya | İçerik |
|---|---|
| `src/main.rs` | Arayüz (egui) ve arka plan işçisi |
| `src/roap.rs` | TV ile konuşan protokol katmanı ve tuş kodları |
| `src/discovery.rs` | TV bulma |
| `src/stream.rs` | Yayın: anahtar sunucusu, HLS çözme, görüntü/ses zamanlaması |
| `src/audio.rs` | Linux ses çıkışı (PulseAudio/PipeWire veya ALSA) |
| `src/audio_windows.rs` | Windows ses çıkışı (WASAPI) |
| `src/i18n.rs` | Türkçe / İngilizce metinler |
| `assets/make_icon.py` | Uygulama ikonunu (`icon.png`, `icon.ico`) üretir |

## Sorun giderme

- **TV bulunamıyor:** TV açık mı, bilgisayarla aynı ağda mı? IP adresini TV'nin ağ ayarlarından
  bakıp elle girebilirsiniz. Windows'ta programın güvenlik duvarından geçmesine izin verildiğinden
  emin olun.
- **Eşleştirme olmuyor:** TV'de *Ağ → LG Uygulamaları / Akıllı Telefon Kumandası* gibi bir ayar
  varsa açık olmalı.
- **Yayın açılmıyor:** Programı terminalden başlatıp çıkan mesajlara bakın. Model bu özelliği
  desteklemiyorsa "index.m3u8 yok" hatası görünür.

## Lisans

[MIT](LICENSE).

Windows sürümü, LGPL lisanslı FFmpeg DLL'lerini içerir; Linux sürümü LGPL lisanslı bir FFmpeg
derlemesini statik olarak içerir ([ffmpeg.org](https://ffmpeg.org)). Gömülü simge yazı tipi
(Noto Sans Symbols 2) SIL Open Font License 1.1 ile lisanslıdır; bkz. `assets/FONT-LICENSE.txt`.

## Yasal not

Bu proje LG Electronics ile bağlantılı değildir ve LG tarafından desteklenmez. "LG", LG
Electronics'in ticari markasıdır. Program, desteği sona ermiş cihazların günümüz bilgisayarlarıyla
çalışmaya devam etmesi için yazılmıştır; orijinal uygulamadan herhangi bir kod, görsel veya dosya
içermez.
