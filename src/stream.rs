//! TV yayınını uygulama içinde izleme ("2nd TV" özelliği).
//!
//! Orijinal uygulamadaki akış (StreamingVideoView):
//!  1) TV'den `securedKey` alınır, sabit maske ile XOR'lanıp AES-128 anahtarı yapılır,
//!  2) telefonda 8060 portunda anahtarı (aes.key) sunan bir HTTP sunucusu açılır,
//!  3) `2ndTVStreaming start` komutu gönderilir, 2 sn'de bir `2ndTVState alive` olayı yollanır,
//!  4) `http://TV:8060/index.m3u8` adresindeki AES-128 şifreli HLS akışı oynatılır.
//!
//! Burada da aynısı yapılıyor; playlist yerel sunucudan geçirilerek anahtar adresi
//! kendi sunucumuza yönlendiriliyor, video/ses FFmpeg kütüphaneleriyle çözülüp
//! pencereye ve ses kartına gönderiliyor.

use crate::audio::AudioOut;
use crate::i18n::L;
use crate::roap::{LgTv, STREAM_PORT};
use ffmpeg_next as ffmpeg;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub struct VideoFrame {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

pub struct StreamShared {
    pub frame: Mutex<Option<VideoFrame>>,
    pub frame_seq: AtomicU64,
    /// Ses kartına yazılan örnek sayısı (tanı için)
    pub audio_samples: AtomicU64,
    pub status: Mutex<String>,
    pub running: AtomicBool,
    pub stop: AtomicBool,
    volume_bits: AtomicU32,
}

impl StreamShared {
    pub fn new() -> Arc<Self> {
        Arc::new(StreamShared {
            frame: Mutex::new(None),
            frame_seq: AtomicU64::new(0),
            audio_samples: AtomicU64::new(0),
            status: Mutex::new(L("Başlatılıyor…", "Starting…").into()),
            running: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            volume_bits: AtomicU32::new(1.0f32.to_bits()),
        })
    }
    pub fn set_status(&self, s: impl Into<String>) {
        *self.status.lock().unwrap() = s.into();
    }
    pub fn status(&self) -> String {
        self.status.lock().unwrap().clone()
    }
    pub fn set_volume(&self, v: f32) {
        self.volume_bits.store(v.to_bits(), Ordering::Relaxed);
    }
    fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// Yayını arka planda başlatır. Durdurmak için `shared.stop` true yapılır.
pub fn start(tv: LgTv, source: Option<i32>, shared: Arc<StreamShared>, repaint: Arc<dyn Fn() + Send + Sync>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        if let Err(e) = run(&tv, source, &shared, repaint.clone()) {
            shared.set_status(format!("⚠ {e}"));
        } else {
            shared.set_status(L("Yayın durdu", "Stream stopped"));
        }
        shared.running.store(false, Ordering::Relaxed);
        *shared.frame.lock().unwrap() = None;
        shared.frame_seq.fetch_add(1, Ordering::Relaxed);
        repaint();
    })
}

fn run(tv: &LgTv, source: Option<i32>, shared: &Arc<StreamShared>, repaint: Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
    shared.set_status(L("Akış anahtarı alınıyor…", "Getting stream key…"));
    let key = match tv.stream_key() {
        Ok(k) => Some(k),
        Err(e) => {
            eprintln!("uyarı: {e}");
            None
        }
    };

    let tv_playlist = format!("http://{}:{}/index.m3u8", tv.ip, STREAM_PORT);
    let server = KeyServer::start(key, tv_playlist.clone())?;

    shared.set_status(L("TV'ye yayın komutu gönderiliyor…", "Sending stream command to TV…"));
    tv.stream_control("start", source).map_err(|e| e.to_string())?;

    // Canlılık olayı (TVController.SendAliveEventThread: 2 sn aralıkla)
    let alive = {
        let tv = tv.clone();
        let sh = shared.clone();
        thread::spawn(move || {
            while !sh.stopping() {
                let _ = tv.send_alive();
                for _ in 0..20 {
                    if sh.stopping() {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        })
    };

    let result = (|| {
        shared.set_status(L("TV yayını hazırlıyor…", "TV is preparing the stream…"));
        let deadline = Instant::now() + Duration::from_secs(50);
        loop {
            if shared.stopping() {
                return Ok(());
            }
            if ureq::get(&tv_playlist).timeout(Duration::from_secs(3)).call().is_ok() {
                break;
            }
            if Instant::now() > deadline {
                return Err(L("TV yayını başlatmadı (index.m3u8 yok). Bu model canlı yayını desteklemiyor olabilir.", "TV did not start the stream (no index.m3u8). This model may not support live streaming.").to_string());
            }
            thread::sleep(Duration::from_millis(250));
        }
        let url = format!("http://127.0.0.1:{}/live.m3u8", server.port);
        let mut failures = 0;
        while !shared.stopping() {
            shared.set_status(L("Bağlanıyor…", "Connecting…"));
            match play(&url, shared, &repaint) {
                Ok(()) => failures = 0,
                Err(e) => {
                    failures += 1;
                    eprintln!("oynatma hatası: {e}");
                    if failures >= 5 {
                        return Err(tr!("oynatılamadı: {e}", "playback failed: {e}"));
                    }
                    shared.set_status(tr!("Yeniden bağlanılıyor… ({e})", "Reconnecting… ({e})"));
                }
            }
            for _ in 0..20 {
                if shared.stopping() {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
        Ok(())
    })();

    shared.stop.store(true, Ordering::Relaxed);
    let _ = alive.join();
    let _ = tv.stream_control("stop", source);
    server.stop();
    result
}

/// Geliştirici testi: verilen playlist'i yerel anahtar sunucusu üzerinden oynatır,
/// belirtilen süre sonunda gösterilen video kare sayısını döndürür.
pub fn test_play(playlist: &str, key: Vec<u8>, dur: Duration) -> Result<(u64, u64), String> {
    let server = KeyServer::start(Some(key), playlist.to_string())?;
    let shared = StreamShared::new();
    let url = format!("http://127.0.0.1:{}/live.m3u8", server.port);
    let sh = shared.clone();
    let stopper = thread::spawn(move || {
        thread::sleep(dur);
        sh.stop.store(true, Ordering::Relaxed);
    });
    let res = play(&url, &shared, &(Arc::new(|| {}) as Arc<dyn Fn() + Send + Sync>));
    let _ = stopper.join();
    server.stop();
    res.map(|_| (shared.frame_seq.load(Ordering::Relaxed), shared.audio_samples.load(Ordering::Relaxed)))
}

// ---------------------------------------------------------------------------
// Yerel anahtar/playlist sunucusu
// ---------------------------------------------------------------------------

struct KeyServer {
    server: Arc<tiny_http::Server>,
    handle: Option<thread::JoinHandle<()>>,
    port: u16,
}

impl KeyServer {
    fn start(key: Option<Vec<u8>>, tv_playlist: String) -> Result<Self, String> {
        // TV'nin playlist'i anahtarı "bu cihaz:8060/aes.key" adresinden isteyebilir; önce 8060.
        let server = tiny_http::Server::http(("0.0.0.0", STREAM_PORT))
            .or_else(|_| tiny_http::Server::http("0.0.0.0:0"))
            .map_err(|e| tr!("yerel sunucu açılamadı: {e}", "could not open local server: {e}"))?;
        let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(STREAM_PORT);
        let server = Arc::new(server);
        let srv = server.clone();
        let handle = thread::spawn(move || {
            for req in srv.incoming_requests() {
                let url = req.url().to_string();
                let (path, query) = url.split_once('?').unwrap_or((&url, ""));
                let resp = if path.ends_with("aes.key") {
                    tiny_http::Response::from_data(key.clone().unwrap_or_default())
                } else if path == "/live.m3u8" {
                    playlist_response(&tv_playlist, port)
                } else if path == "/pl.m3u8" {
                    let target = query.strip_prefix("u=").map(pct_decode).unwrap_or_default();
                    playlist_response(&target, port)
                } else {
                    tiny_http::Response::from_string("not found").with_status_code(404)
                };
                let _ = req.respond(resp);
            }
        });
        Ok(KeyServer { server, handle: Some(handle), port })
    }

    fn stop(mut self) {
        self.server.unblock();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn playlist_response(url: &str, port: u16) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    let text = match ureq::get(url).timeout(Duration::from_secs(10)).call() {
        Ok(r) => r.into_string().unwrap_or_default(),
        Err(e) => return tiny_http::Response::from_string(e.to_string()).with_status_code(502),
    };
    let is_master = text.contains("#EXT-X-STREAM-INF");
    let key_url = format!("http://127.0.0.1:{port}/aes.key");
    let key_re = regex::Regex::new(r#"URI="[^"]*""#).unwrap();
    let out: Vec<String> = text
        .lines()
        .map(|line| {
            let s = line.trim();
            if s.starts_with("#EXT-X-KEY") {
                key_re.replace(line, format!("URI=\"{key_url}\"").as_str()).into_owned()
            } else if !s.is_empty() && !s.starts_with('#') {
                let abs = join_url(url, s);
                if is_master || s.contains(".m3u8") {
                    format!("http://127.0.0.1:{port}/pl.m3u8?u={}", pct_encode(&abs))
                } else {
                    abs // segmentler doğrudan TV'den alınır
                }
            } else {
                line.to_string()
            }
        })
        .collect();
    let mut resp = tiny_http::Response::from_string(out.join("\n") + "\n");
    if let Ok(h) = tiny_http::Header::from_bytes("Content-Type", "application/vnd.apple.mpegurl") {
        resp.add_header(h);
    }
    resp
}

fn join_url(base: &str, rel: &str) -> String {
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    if rel.starts_with('/') {
        let host_end = base[scheme_end..].find('/').map(|i| i + scheme_end).unwrap_or(base.len());
        return format!("{}{}", &base[..host_end], rel);
    }
    let dir_end = base.split('?').next().unwrap_or(base).rfind('/').map(|i| i + 1).unwrap_or(base.len());
    format!("{}{}", &base[..dir_end], rel)
}

fn pct_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// Oynatıcı: FFmpeg ile çöz, zaman damgasına göre göster/çal
// ---------------------------------------------------------------------------

/// Akış zaman damgasını duvar saatine bağlar (kanal değişiminde yeniden bağlanır).
struct Clock {
    anchor: Option<(Instant, f64)>,
}

impl Clock {
    fn wall_for(&mut self, pts: f64) -> Instant {
        let now = Instant::now();
        if let Some((t0, p0)) = self.anchor {
            let d = pts - p0;
            if d > -1.0 {
                let t = t0 + Duration::from_secs_f64(d.max(0.0));
                let late = now.saturating_duration_since(t).as_secs_f64();
                let early = t.saturating_duration_since(now).as_secs_f64();
                if late < 3.0 && early < 5.0 {
                    return t;
                }
            }
        }
        // İlk kare ya da zaman sıçraması: 300 ms tampon ile yeniden bağla
        let t0 = now + Duration::from_millis(300);
        self.anchor = Some((t0, pts));
        t0
    }
}

fn play(url: &str, shared: &Arc<StreamShared>, repaint: &Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
    ffmpeg::init().map_err(|e| e.to_string())?;
    ffmpeg::util::log::set_level(ffmpeg::util::log::Level::Error);

    let mut opts = ffmpeg::Dictionary::new();
    opts.set("extension_picky", "0");
    opts.set("rw_timeout", "15000000");
    opts.set("live_start_index", "-2");
    let mut ictx = ffmpeg::format::input_with_dictionary(&url.to_string(), opts).map_err(|e| tr!("akış açılamadı: {e}", "could not open stream: {e}"))?;

    let (vidx, vtb, mut vdec) = {
        let st = ictx.streams().best(ffmpeg::media::Type::Video).ok_or(L("akışta video yok", "no video in stream"))?;
        let tb = st.time_base();
        let ctx = ffmpeg::codec::context::Context::from_parameters(st.parameters()).map_err(|e| e.to_string())?;
        let dec = ctx.decoder().video().map_err(|e| e.to_string())?;
        (st.index(), tb.numerator() as f64 / tb.denominator().max(1) as f64, dec)
    };
    let audio = match ictx.streams().best(ffmpeg::media::Type::Audio) {
        Some(st) => {
            let tb = st.time_base();
            let idx = st.index();
            ffmpeg::codec::context::Context::from_parameters(st.parameters())
                .ok()
                .and_then(|c| c.decoder().audio().ok())
                .map(|d| (idx, tb.numerator() as f64 / tb.denominator().max(1) as f64, d))
        }
        None => None,
    };
    let (aidx, atb, mut adec) = match audio {
        Some((i, t, d)) => (Some(i), t, Some(d)),
        None => (None, 1.0, None),
    };

    let clock = Arc::new(Mutex::new(Clock { anchor: None }));
    let (vtx, vrx) = sync_channel::<(f64, VideoFrame)>(12);
    let (atx, arx) = sync_channel::<(f64, u32, u16, Vec<i16>)>(48);

    let presenter = {
        let (sh, clk, rp) = (shared.clone(), clock.clone(), repaint.clone());
        thread::spawn(move || present_video(vrx, sh, clk, rp))
    };
    let audio_thread = {
        let (sh, clk) = (shared.clone(), clock.clone());
        thread::spawn(move || play_audio(arx, sh, clk))
    };

    shared.set_status(L("Yayında", "Live"));
    let mut scaler: Option<(ffmpeg::software::scaling::context::Context, ffmpeg::format::Pixel, u32, u32)> = None;
    let mut packet = ffmpeg::Packet::empty();
    let mut vframe = ffmpeg::frame::Video::empty();
    let mut aframe = ffmpeg::frame::Audio::empty();
    let mut result = Ok(());

    'outer: while !shared.stopping() {
        match packet.read(&mut ictx) {
            Ok(()) => {}
            Err(ffmpeg::Error::Eof) => break,
            Err(e) => {
                result = Err(tr!("okuma hatası: {e}", "read error: {e}"));
                break;
            }
        }
        if packet.stream() == vidx {
            if vdec.send_packet(&packet).is_err() {
                continue;
            }
            while vdec.receive_frame(&mut vframe).is_ok() {
                let (w, h, fmt) = (vframe.width(), vframe.height(), vframe.format());
                if w == 0 || h == 0 {
                    continue;
                }
                if scaler.as_ref().map(|s| (s.1, s.2, s.3) != (fmt, w, h)).unwrap_or(true) {
                    match ffmpeg::software::scaling::context::Context::get(
                        fmt, w, h, ffmpeg::format::Pixel::RGBA, w, h,
                        ffmpeg::software::scaling::flag::Flags::BILINEAR,
                    ) {
                        Ok(s) => scaler = Some((s, fmt, w, h)),
                        Err(_) => continue,
                    }
                }
                let mut rgb = ffmpeg::frame::Video::empty();
                if scaler.as_mut().unwrap().0.run(&vframe, &mut rgb).is_err() {
                    continue;
                }
                let (w, h) = (w as usize, h as usize);
                let stride = rgb.stride(0);
                let data = rgb.data(0);
                let mut buf = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    buf.extend_from_slice(&data[y * stride..y * stride + w * 4]);
                }
                let pts = vframe.timestamp().or(vframe.pts()).unwrap_or(0) as f64 * vtb;
                if vtx.send((pts, VideoFrame { w, h, rgba: buf })).is_err() {
                    break 'outer;
                }
            }
        } else if Some(packet.stream()) == aidx {
            let dec = adec.as_mut().unwrap();
            if dec.send_packet(&packet).is_err() {
                continue;
            }
            while dec.receive_frame(&mut aframe).is_ok() {
                if let Some((ch, samples)) = audio_to_i16(&aframe) {
                    let pts = aframe.timestamp().or(aframe.pts()).unwrap_or(0) as f64 * atb;
                    if atx.send((pts, aframe.rate(), ch, samples)).is_err() {
                        break 'outer;
                    }
                }
            }
        }
    }
    drop(vtx);
    drop(atx);
    let _ = presenter.join();
    let _ = audio_thread.join();
    result
}

fn present_video(rx: Receiver<(f64, VideoFrame)>, shared: Arc<StreamShared>, clock: Arc<Mutex<Clock>>, repaint: Arc<dyn Fn() + Send + Sync>) {
    let mut last_shown = Instant::now();
    while let Ok((pts, frame)) = rx.recv() {
        if shared.stopping() {
            break;
        }
        let target = clock.lock().unwrap().wall_for(pts);
        let now = Instant::now();
        if target > now {
            thread::sleep((target - now).min(Duration::from_secs(1)));
        } else if now - target > Duration::from_millis(250) && last_shown.elapsed() < Duration::from_millis(500) {
            continue; // geç kalan kareyi at
        }
        *shared.frame.lock().unwrap() = Some(frame);
        shared.frame_seq.fetch_add(1, Ordering::Relaxed);
        last_shown = Instant::now();
        repaint();
    }
}

fn play_audio(rx: Receiver<(f64, u32, u16, Vec<i16>)>, shared: Arc<StreamShared>, clock: Arc<Mutex<Clock>>) {
    let mut out: Option<AudioOut> = None;
    let mut warned = false;
    let mut started = false;
    while let Ok((pts, rate, ch, mut samples)) = rx.recv() {
        if shared.stopping() {
            break;
        }
        if out.as_ref().map(|o| o.rate != rate || o.channels != ch).unwrap_or(true) {
            out = match AudioOut::open(rate, ch) {
                Ok(o) => Some(o),
                Err(e) => {
                    if !warned {
                        eprintln!("{e}");
                        shared.set_status(tr!("Yayında (ses açılamadı: {e})", "Live (audio unavailable: {e})"));
                        warned = true;
                    }
                    None
                }
            };
            started = false;
        }
        let Some(o) = out.as_mut() else { continue };
        let target = clock.lock().unwrap().wall_for(pts);
        let now = Instant::now();
        if !started && target > now {
            thread::sleep((target - now).min(Duration::from_secs(1)));
        } else if now > target + Duration::from_millis(400) {
            continue; // çok geride kalmış ses: atla ki gecikme birikmesin
        }
        started = true;
        let vol = shared.volume();
        if (vol - 1.0).abs() > 0.001 {
            for s in samples.iter_mut() {
                *s = (*s as f32 * vol).clamp(-32768.0, 32767.0) as i16;
            }
        }
        let n = samples.len() as u64;
        if o.write(&samples).is_ok() {
            shared.audio_samples.fetch_add(n, Ordering::Relaxed);
        } else {
            out = None;
        }
    }
}

/// Çözülmüş ses karesini 16 bit, araya girmeli (en fazla 2 kanal) örneklere çevirir.
fn audio_to_i16(frame: &ffmpeg::frame::Audio) -> Option<(u16, Vec<i16>)> {
    use ffmpeg::format::sample::Type;
    use ffmpeg::format::Sample;
    let n = frame.samples();
    let ch = frame.channels() as usize;
    if n == 0 || ch == 0 {
        return None;
    }
    let out_ch = ch.min(2);
    let (size, planar, kind) = match frame.format() {
        Sample::U8(t) => (1, t == Type::Planar, 0),
        Sample::I16(t) => (2, t == Type::Planar, 1),
        Sample::I32(t) => (4, t == Type::Planar, 2),
        Sample::F32(t) => (4, t == Type::Planar, 3),
        Sample::F64(t) => (8, t == Type::Planar, 4),
        _ => return None,
    };
    // Not: ffmpeg-next'in frame.data(i) işlevi i. düzlemin uzunluğunu linesize[i]'den alır;
    // FFmpeg ise planar seste yalnızca linesize[0]'ı doldurur (tüm düzlemler aynı boyda).
    // Bu yüzden düzlemleri linesize[0] ile kendimiz okuyoruz.
    let raw = unsafe { frame.as_ptr() };
    let plane_len = unsafe { (*raw).linesize[0] } as usize;
    let nplanes = if planar { out_ch } else { 1 };
    let mut planes: Vec<&[u8]> = Vec::with_capacity(nplanes);
    for c in 0..nplanes {
        let ptr = unsafe { (*raw).data[c] };
        if ptr.is_null() {
            return None;
        }
        planes.push(unsafe { std::slice::from_raw_parts(ptr, plane_len) });
    }
    let mut out = Vec::with_capacity(n * out_ch);
    for s in 0..n {
        for c in 0..out_ch {
            let (plane, idx) = if planar { (planes[c], s) } else { (planes[0], s * ch + c) };
            let o = idx * size;
            let Some(b) = plane.get(o..o + size) else { return None };
            let v: f32 = match kind {
                0 => (b[0] as f32 - 128.0) / 128.0,
                1 => i16::from_ne_bytes([b[0], b[1]]) as f32 / 32768.0,
                2 => i32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2147483648.0,
                3 => f32::from_ne_bytes([b[0], b[1], b[2], b[3]]),
                _ => f64::from_ne_bytes(b.try_into().ok()?) as f32,
            };
            out.push((v.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
    Some((out_ch as u16, out))
}
