//! LG ROAP protokolü (NetCast 2012-2013).
//!
//! Tüm ayrıntılar "LG TV Remote" 5.4 APK'sından (com.lge.tv.remoteapps) çıkarıldı:
//! URLMaker, ContentMaker, RemoteKeyIndex, StreamingVideoView, EtcUtil.

use crate::i18n::L;
use regex::Regex;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const ROAP_PORT: u16 = 8080;
pub const STREAM_PORT: u16 = 8060;
const XML_HEADER: &str = r#"<?xml version="1.0" encoding="utf-8"?>"#;
const CONTENT_TYPE: &str = "application/atom+xml";

/// StreamingVideoView.received_secured_key içindeki sabit maske.
pub const STREAM_KEY_MASK: [u8; 16] = [
    90, 161, 244, 17, 149, 95, 16, 74, 50, 41, 116, 85, 250, 253, 55, 24,
];

/// Tuş kodları (RemoteKeyIndex + LG ROAP tuş tablosu).
pub const KEYS: &[(&str, u32)] = &[
    ("POWER", 1),
    ("0", 2), ("1", 3), ("2", 4), ("3", 5), ("4", 6),
    ("5", 7), ("6", 8), ("7", 9), ("8", 10), ("9", 11),
    ("UP", 12), ("DOWN", 13), ("LEFT", 14), ("RIGHT", 15),
    ("OK", 20), ("HOME", 21), ("MENU", 22), ("BACK", 23),
    ("VOL_UP", 24), ("VOL_DOWN", 25), ("MUTE", 26),
    ("CH_UP", 27), ("CH_DOWN", 28),
    ("BLUE", 29), ("GREEN", 30), ("RED", 31), ("YELLOW", 32),
    ("PLAY", 33), ("PAUSE", 34), ("STOP", 35), ("FF", 36), ("REW", 37),
    ("SKIP_FWD", 38), ("SKIP_BACK", 39), ("REC", 40), ("REC_LIST", 41),
    ("REPEAT", 42), ("LIVE_TV", 43), ("GUIDE", 44), ("INFO", 45), ("RATIO", 46),
    ("INPUT", 47), ("PIP", 48), ("SUBTITLE", 49), ("CH_LIST", 50), ("TELETEXT", 51),
    ("3D", 400), ("DASH", 402), ("PREV_CH", 403), ("FAV", 404), ("QMENU", 405),
    ("NETCAST", 408), ("ENERGY", 409), ("AV_MODE", 410), ("SIMPLINK", 411),
    ("EXIT", 412), ("APPS", 417), ("DATA", 472),
];

pub fn key_code(name: &str) -> Option<u32> {
    let up = name.to_ascii_uppercase();
    KEYS.iter().find(|(n, _)| *n == up).map(|(_, c)| *c).or_else(|| up.parse().ok())
}

#[derive(Debug, Clone)]
pub enum RoapError {
    Network(String),
    NotPaired(String),
    Rejected(u16, String),
    Other(String),
}

impl fmt::Display for RoapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RoapError::Network(s) => write!(f, "{}", tr!("TV'ye ulaşılamadı: {s}", "Cannot reach the TV: {s}")),
            RoapError::NotPaired(s) => write!(f, "{}", tr!("Eşleştirme gerekli: {s}", "Pairing required: {s}")),
            RoapError::Rejected(c, s) => write!(f, "{}", tr!("TV isteği reddetti (HTTP {c}) {s}", "TV rejected the request (HTTP {c}) {s}")),
            RoapError::Other(s) => write!(f, "{s}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, RoapError>;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn unesc(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn node(tag: &str, value: impl fmt::Display) -> String {
    format!("<{tag}>{}</{tag}>", esc(&value.to_string()))
}

/// TV'den gelen `<data>` öğesi (alan adı -> değer).
pub type Item = HashMap<String, String>;

struct Auth {
    key: Option<String>,
    session: Option<i64>,
}

#[derive(Clone)]
pub struct LgTv {
    pub ip: String,
    auth: Arc<Mutex<Auth>>,
    agent: ureq::Agent,
}

impl LgTv {
    pub fn new(ip: &str, pairing_key: Option<String>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(4))
            .timeout(Duration::from_secs(8))
            .build();
        LgTv {
            ip: ip.to_string(),
            auth: Arc::new(Mutex::new(Auth { key: pairing_key, session: None })),
            agent,
        }
    }

    pub fn pairing_key(&self) -> Option<String> {
        self.auth.lock().unwrap().key.clone()
    }

    fn session(&self) -> Option<i64> {
        self.auth.lock().unwrap().session
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}:{}{}", self.ip, ROAP_PORT, path)
    }

    /// İsteği yapar; bağlantı hiç kurulamadıysa (TV'ye bir şey gitmediyse) bir kez daha dener.
    fn request(&self, make: impl Fn() -> std::result::Result<ureq::Response, ureq::Error>) -> Result<(u16, String)> {
        let mut attempt = 0;
        loop {
            match make() {
                Ok(r) => return Ok((r.status(), r.into_string().unwrap_or_default())),
                Err(ureq::Error::Status(code, r)) => return Ok((code, r.into_string().unwrap_or_default())),
                Err(ureq::Error::Transport(t)) if attempt == 0 && t.kind() == ureq::ErrorKind::ConnectionFailed => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(300));
                }
                Err(e) => return Err(RoapError::Network(e.to_string())),
            }
        }
    }

    fn post(&self, path: &str, body: &str) -> Result<(u16, String)> {
        let url = self.url(path);
        let body = format!("{XML_HEADER}{body}");
        self.request(|| {
            self.agent
                .post(&url)
                .set("Content-Type", CONTENT_TYPE)
                .set("Connection", "Close")
                .send_string(&body)
        })
    }

    fn get(&self, path: &str) -> Result<(u16, String)> {
        let url = self.url(path);
        self.request(|| self.agent.get(&url).set("Connection", "Close").call())
    }

    // ---------------- Eşleştirme ----------------

    /// TV ekranında eşleştirme anahtarını gösterir (AuthKeyReq).
    pub fn request_pairing_key(&self) -> Result<()> {
        let mut last = (0, String::new());
        // Uygulamanın iki ayrı modülü <type> ve <name> kullanıyor; ikisini de dene.
        for tag in ["type", "name"] {
            last = self.post("/roap/api/auth", &format!("<auth>{}</auth>", node(tag, "AuthKeyReq")))?;
            if last.0 == 200 {
                return Ok(());
            }
        }
        Err(RoapError::Rejected(last.0, short(&last.1)))
    }

    /// AuthReq: anahtarı doğrular, oturum numarası alır.
    pub fn pair(&self, key: Option<&str>) -> Result<i64> {
        let key = match key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
            Some(k) => k,
            None => self.pairing_key().ok_or_else(|| RoapError::NotPaired(L("anahtar yok", "no key").into()))?,
        };
        let mut last = (0, String::new());
        for tag in ["type", "name"] {
            last = self.post(
                "/roap/api/auth",
                &format!("<auth>{}{}</auth>", node(tag, "AuthReq"), node("value", &key)),
            )?;
            if last.0 == 200 {
                let session = Regex::new(r"<session>\s*(-?\d+)\s*</session>")
                    .unwrap()
                    .captures(&last.1)
                    .and_then(|c| c[1].parse().ok())
                    .unwrap_or(0);
                let mut a = self.auth.lock().unwrap();
                a.key = Some(key);
                a.session = Some(session);
                return Ok(session);
            }
        }
        Err(RoapError::NotPaired(tr!("anahtar kabul edilmedi (HTTP {})", "key was not accepted (HTTP {})", last.0)))
    }

    fn ensure_session(&self) -> Result<()> {
        if self.session().is_none() {
            self.pair(None)?;
        }
        Ok(())
    }

    fn invalidate(&self) {
        self.auth.lock().unwrap().session = None;
    }

    // ---------------- Komutlar ----------------

    fn send(&self, path: &str, inner: &str) -> Result<String> {
        self.ensure_session()?;
        let (mut code, mut body) = self.post(path, inner)?;
        if code == 401 {
            // Oturum düşmüş: kayıtlı anahtarla yeniden eşleş ve tekrar dene.
            self.invalidate();
            self.ensure_session()?;
            (code, body) = self.post(path, inner)?;
        }
        if code != 200 {
            return Err(RoapError::Rejected(code, short(&body)));
        }
        Ok(body)
    }

    fn command(&self, inner: &str) -> Result<String> {
        self.send("/roap/api/command", &format!("<command>{inner}</command>"))
    }

    fn event(&self, inner: &str) -> Result<String> {
        self.send("/roap/api/event", &format!("<event>{inner}</event>"))
    }

    pub fn key(&self, name: &str) -> Result<()> {
        let code = key_code(name).ok_or_else(|| RoapError::Other(tr!("bilinmeyen tuş {name}", "unknown key {name}")))?;
        self.command(&(node("name", "HandleKeyInput") + &node("value", code))).map(|_| ())
    }

    pub fn touch_move(&self, dx: i32, dy: i32) -> Result<()> {
        self.command(&(node("name", "HandleTouchMove") + &node("x", dx) + &node("y", dy))).map(|_| ())
    }

    pub fn touch_click(&self) -> Result<()> {
        self.command(&(node("name", "HandleTouchClick") + &node("value", 20))).map(|_| ())
    }

    pub fn touch_wheel(&self, up: bool) -> Result<()> {
        self.command(&(node("name", "HandleTouchWheel") + &node("value", if up { "up" } else { "down" })))
            .map(|_| ())
    }

    pub fn cursor_visible(&self, visible: bool) -> Result<()> {
        self.event(&(node("name", "CursorVisible") + &node("value", visible) + &node("mode", "Auto"))).map(|_| ())
    }

    pub fn text(&self, text: &str, finished: bool) -> Result<()> {
        let state = if finished { "EditEnd" } else { "Editing" };
        self.event(&(node("name", "TextEdited") + &node("state", state) + &node("value", text))).map(|_| ())
    }

    pub fn change_channel(&self, ch: &Item) -> Result<()> {
        let g = |k: &str| ch.get(k).cloned().unwrap_or_default();
        self.command(
            &(node("name", "HandleChannelChange")
                + &node("major", g("major"))
                + &node("minor", g("minor"))
                + &node("sourceIndex", g("sourceIndex"))
                + &node("physicalNum", g("physicalNum"))),
        )
        .map(|_| ())
    }

    // ---------------- Veri ----------------

    pub fn data(&self, target: &str) -> Result<String> {
        self.ensure_session()?;
        let path = format!("/roap/api/data?target={target}");
        let (mut code, mut body) = self.get(&path)?;
        if code == 401 {
            self.invalidate();
            self.ensure_session()?;
            (code, body) = self.get(&path)?;
        }
        if code != 200 {
            return Err(RoapError::Rejected(code, tr!("'{target}' verisi alınamadı", "could not read '{target}'")));
        }
        Ok(body)
    }

    pub fn data_items(&self, target: &str) -> Result<Vec<Item>> {
        let xml = self.data(target)?;
        let data_re = Regex::new(r"(?s)<data>(.*?)</data>").unwrap();
        let field_re = Regex::new(r"<([A-Za-z0-9_]+)>([^<]*)</[A-Za-z0-9_]+>").unwrap();
        Ok(data_re
            .captures_iter(&xml)
            .map(|c| {
                field_re
                    .captures_iter(&c[1])
                    .map(|f| (f[1].to_string(), unesc(f[2].trim())))
                    .collect::<Item>()
            })
            .filter(|i| !i.is_empty())
            .collect())
    }

    pub fn current_channel(&self) -> Result<Item> {
        Ok(self.data_items("cur_channel")?.into_iter().next().unwrap_or_default())
    }

    pub fn capabilities(&self) -> Vec<String> {
        let Ok(xml) = self.data("caps") else { return vec![] };
        Regex::new(r"<name>\s*([^<]+?)\s*</name>")
            .unwrap()
            .captures_iter(&xml)
            .map(|c| c[1].to_string())
            .collect()
    }

    // ---------------- Canlı yayın (2nd TV) ----------------

    /// securedKey -> 16 baytlık AES-128 anahtarı (uygulamadaki aes.key dosyası).
    pub fn stream_key(&self) -> Result<Vec<u8>> {
        let xml = self.data("securedKey")?;
        let mut hex = Regex::new(r"<securedKey>\s*([^<]+?)\s*</securedKey>")
            .unwrap()
            .captures(&xml)
            .map(|c| c[1].to_string())
            .ok_or_else(|| RoapError::Other(L("TV akış anahtarı (securedKey) göndermedi", "TV did not send a stream key (securedKey)").into()))?;
        if self.capabilities().iter().any(|c| c.eq_ignore_ascii_case("encryptedKey")) {
            hex = self.decrypt_message(&hex)?;
        }
        let raw = hex_to_bytes(hex.trim()).ok_or_else(|| RoapError::Other(L("geçersiz akış anahtarı", "invalid stream key").into()))?;
        Ok(raw.iter().take(16).enumerate().map(|(i, b)| b ^ STREAM_KEY_MASK[i]).collect())
    }

    /// EtcUtil.getDecryptMessage: eşleştirme anahtarı + oturumdan türetilen 4 baytlık XOR.
    fn decrypt_message(&self, hex: &str) -> Result<String> {
        let key = self.pairing_key().unwrap_or_default();
        let pk = key.as_bytes();
        if pk.len() < 6 {
            return Err(RoapError::Other(L("şifreli anahtar için 6 haneli eşleştirme anahtarı gerekli", "a 6-digit pairing key is required for the encrypted key").into()));
        }
        let mut v: i32 = 0x7F00_0000;
        for (i, shift) in [(5, 20), (4, 16), (3, 12), (2, 8), (1, 4), (0, 0)] {
            v = v.wrapping_add(((pk[i] as i32) - 48) << shift);
        }
        let v = (v ^ self.session().unwrap_or(0) as i32) as u32;
        let kb = v.to_be_bytes();
        let enc = hex_to_bytes(hex).ok_or_else(|| RoapError::Other(L("geçersiz şifreli anahtar", "invalid encrypted key").into()))?;
        let dec: Vec<u8> = enc.iter().enumerate().map(|(i, b)| !(b ^ kb[i % 4])).collect();
        Ok(String::from_utf8_lossy(&dec).into_owned())
    }

    /// 2ndTVStreaming komutu (action: "start" / "stop").
    pub fn stream_control(&self, action: &str, source_index: Option<i32>) -> Result<()> {
        let mut inner = node("name", "2ndTVStreaming")
            + &node("device", "Android")
            + &node("value", action)
            + &node("duration", "3000")
            + &node("fileNum", "2");
        if let Some(i) = source_index {
            inner += &node("inputSourceIdx", i);
        }
        self.command(&inner).map(|_| ())
    }

    /// Yayın sırasında 2 saniyede bir gönderilen canlılık olayı.
    pub fn send_alive(&self) -> Result<()> {
        self.event(&(node("name", "2ndTVState") + &node("state", "alive"))).map(|_| ())
    }
}

pub fn hex_to_bytes(s: &str) -> Option<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

fn short(s: &str) -> String {
    let t: String = s.chars().take(160).collect();
    t.replace('\n', " ")
}
