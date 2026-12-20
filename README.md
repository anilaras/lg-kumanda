# LG Kumanda

LG'nin desteğini kestiği ve uygulama mağazalarından kaldırdığı **LG TV Remote** Android
uygulamasının Linux için sıfırdan yazılmış hâli. **LG NetCast (2012–2013) Smart TV'leri**
(ör. 42LA640S) bilgisayardan kontrol etmenizi ve TV yayınını bilgisayarda izlemenizi sağlar.

Rust ile yazılmıştır; her şey tek pencerede çalışır, harici oynatıcı (mpv, VLC vb.) gerekmez.

## Özellikler

- **Otomatik TV bulma** — ağdaki LG TV'leri kendiliğinden bulur
- **Eşleştirme** — TV ekranında çıkan anahtarla bir kez eşleştirilir, sonra hatırlanır
- **Tam kumanda** — güç, kaynak, Home, menü, yön tuşları, OK/Geri/Çıkış, ses, kanal, sayılar,
  renkli tuşlar, medya tuşları
- **Fare alanı** — sürükleyince TV'deki imleç hareket eder, tıklayınca seçer, tekerlek kaydırır
- **Yazı gönderme** — TV'de açık arama kutusuna bilgisayar klavyesiyle yazı yazar
- **Kanal listesi** — listeden tıklayarak kanal değiştirme
- **TV yayınını izleme** — TV görüntüsü ve sesi uygulamanın içinde oynar (orijinal uygulamadaki
  "2nd TV" özelliği); tam ekran desteklenir
- **Klavye kısayolları** — kumandayı klavyeyle kullanabilirsiniz

## Desteklenen TV'ler

2012–2013 yılı LG NetCast Smart TV'ler (orijinal "LG TV Remote" uygulamasıyla çalışan modeller).
webOS işletim sistemli (2014 ve sonrası) TV'ler farklı bir protokol kullanır ve desteklenmez.

TV yayınını izleme özelliği, orijinal uygulamada da yalnızca bunu destekleyen modellerde vardı.

## Kurulum

### Gereken paketler (Ubuntu / Debian)

```bash
sudo apt install cargo libclang-dev pkg-config \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev
```

Ses için PulseAudio veya PipeWire (yoksa ALSA) kullanılır; bunlar masaüstü sistemlerde zaten kuruludur.

### Derleme

```bash
git clone <bu-repo-adresi>
cd lg-kumanda
cargo build --release
```

Çalıştırılabilir dosya: `target/release/lg-kumanda`

## Kullanım

```bash
./target/release/lg-kumanda
```

1. TV'yi açın; bilgisayar ve TV aynı ağda olmalı.
2. Program TV'yi otomatik arar. Bulamazsa üstteki kutuya TV'nin IP adresini yazın.
3. **"TV'de anahtarı göster"** düğmesine basın, TV ekranında çıkan sayıyı yazıp **Eşleştir**'e basın.
4. Artık sağdaki kumandayı kullanabilir, alttaki **"▶ TV yayınını izle"** ile yayını açabilirsiniz.

Eşleştirme bilgisi `~/.config/lg-kumanda/config.json` dosyasında saklanır; sonraki açılışlarda
tekrar sorulmaz. Başka bir TV'ye geçmek için üstteki **"TV değiştir / yeniden eşleştir"**'e basın.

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
./target/release/lg-kumanda --kesif    # ağdaki LG TV'leri listeler
```

## Nasıl çalışır?

Orijinal Android uygulamasının (`com.lge.tv.remoteapps`, sürüm 5.4) kullandığı ağ protokolü
incelenip aynen yeniden uygulanmıştır. TV ile iletişim tamamen yerel ağda olur; internete
veya LG sunucularına hiçbir bağlantı yapılmaz.

| İş | Protokol |
|---|---|
| TV bulma | UDP yayını → TV:9740. Paket: `[crc32][sürüm=1][uzunluk][MAC][“_lg_roap”][“Android”]` (big-endian). TV model adı ve MAC adresiyle cevap verir |
| Anahtarı göster | `POST :8080/roap/api/auth` → `<auth><type>AuthKeyReq</type></auth>` |
| Eşleştirme | `<auth><type>AuthReq</type><value>ANAHTAR</value></auth>` → cevapta `<session>` |
| Tuş gönderme | `POST /roap/api/command` → `<command><name>HandleKeyInput</name><value>KOD</value></command>` |
| İmleç / tıklama / tekerlek | `HandleTouchMove` (x, y), `HandleTouchClick`, `HandleTouchWheel` (up/down) komutları |
| Yazı | `POST /roap/api/event` → `<event><name>TextEdited</name><state>EditEnd</state><value>…</value></event>` |
| Veri okuma | `GET /roap/api/data?target=cur_channel`, `channel_list`, `caps`, `securedKey` |
| Kanal değiştirme | `HandleChannelChange` (major, minor, sourceIndex, physicalNum) |

### TV yayını

1. TV'den `securedKey` alınır; sabit bir maskeyle XOR'lanarak 16 baytlık AES-128 anahtarı elde edilir.
2. `2ndTVStreaming` komutu (`value=start`, `duration=3000`, `fileNum=2`) gönderilir.
3. Yayın sürdüğü müddetçe 2 saniyede bir `2ndTVState / alive` olayı gönderilir.
4. TV, `http://TV:8060/index.m3u8` adresinden AES-128 ile şifrelenmiş bir HLS akışı sunar.
5. Program bu akışı kendi içindeki küçük bir sunucudan geçirerek şifresini çözer; video ve ses
   FFmpeg kütüphaneleriyle çözülüp pencerede ve hoparlörde oynatılır.

### Kod yapısı

| Dosya | İçerik |
|---|---|
| `src/main.rs` | Arayüz (egui) ve arka plan işçisi |
| `src/roap.rs` | TV ile konuşan protokol katmanı, tuş kodları |
| `src/discovery.rs` | TV bulma |
| `src/stream.rs` | Yayın: anahtar sunucusu, HLS çözme, görüntü/ses zamanlaması |
| `src/audio.rs` | Ses çıkışı (PulseAudio/PipeWire veya ALSA) |

## Sorun giderme

- **TV bulunamıyor:** TV açık mı, bilgisayarla aynı ağda mı? IP adresini TV'nin ağ ayarlarından
  bakıp elle girebilirsiniz.
- **Eşleştirme olmuyor:** TV'de *Ağ → LG Uygulamaları / Akıllı Telefon Kumandası* gibi bir
  ayar varsa açık olmalı.
- **Yayın açılmıyor:** Programı terminalden başlatıp çıkan mesajlara bakın. Model bu özelliği
  desteklemiyorsa "index.m3u8 yok" hatası görünür.

## Yasal not

Bu proje LG Electronics ile bağlantılı değildir ve LG tarafından desteklenmez. "LG" LG Electronics'in
ticari markasıdır. Program, desteği sona ermiş cihazlarla birlikte çalışabilirlik amacıyla
yazılmıştır; orijinal uygulamadan herhangi bir kod, görsel veya dosya içermez.

Gömülü yazı tipi (Noto Sans Symbols 2) SIL Open Font License 1.1 ile lisanslıdır — bkz.
`assets/FONT-LICENSE.txt`.
