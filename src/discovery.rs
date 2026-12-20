//! TV keşfi: LG'nin RODP protokolü (UDP 9740, DeviceScanner / RODPQueryParam).
//! Cevap gelmezse yerel /24 ağında 8080 portu taranır.

use crate::roap::ROAP_PORT;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

pub const DISCOVERY_PORT: u16 = 9740;

#[derive(Debug, Clone)]
pub struct Device {
    pub ip: String,
    pub model: String,
    pub mac: String,
}

pub fn local_ip() -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.168.0.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip().to_string();
    (ip != "0.0.0.0").then_some(ip)
}

fn local_mac() -> String {
    if let Ok(dir) = std::fs::read_dir("/sys/class/net") {
        let mut names: Vec<_> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for n in names.into_iter().filter(|n| n != "lo") {
            let mac = std::fs::read_to_string(format!("/sys/class/net/{n}/address")).unwrap_or_default();
            let up = std::fs::read_to_string(format!("/sys/class/net/{n}/operstate")).unwrap_or_default();
            let mac = mac.trim();
            if up.trim() == "up" && mac.len() == 17 && mac != "00:00:00:00:00:00" {
                return mac.to_string();
            }
        }
    }
    "02:00:00:00:00:01".into()
}

/// [crc32][ver=1][len][mac 17]["_lg_roap"]["Android"] (big-endian, uzunluk önekli dizgiler)
fn query_packet() -> Vec<u8> {
    let mut data = Vec::new();
    let mut mac = local_mac().into_bytes();
    mac.resize(17, b'0');
    data.extend_from_slice(&mac);
    for s in ["_lg_roap", "Android"] {
        data.extend_from_slice(&(s.len() as u32).to_be_bytes());
        data.extend_from_slice(s.as_bytes());
    }
    let mut pkt = Vec::new();
    pkt.extend_from_slice(&crc32fast::hash(&data).to_be_bytes());
    pkt.push(1);
    pkt.extend_from_slice(&(data.len() as u32).to_be_bytes());
    pkt.extend_from_slice(&data);
    pkt
}

/// RODPResponseParam: crc, ver, len, mac(17), uuid(12), proto, model, authType, roapType, portlar
fn parse_response(buf: &[u8], ip: String) -> Option<Device> {
    let mut o = 9usize;
    let take = |o: &mut usize, n: usize| -> Option<&[u8]> {
        let s = buf.get(*o..*o + n)?;
        *o += n;
        Some(s)
    };
    let mac = String::from_utf8_lossy(take(&mut o, 17)?).trim_matches(char::from(0)).to_string();
    take(&mut o, 12)?;
    let n = u32::from_be_bytes(take(&mut o, 4)?.try_into().ok()?) as usize;
    take(&mut o, n)?;
    let n = u32::from_be_bytes(take(&mut o, 4)?.try_into().ok()?) as usize;
    let model = String::from_utf8_lossy(take(&mut o, n)?).to_string();
    Some(Device { ip, model, mac })
}

pub fn discover(timeout: Duration) -> Vec<Device> {
    let mut found: Vec<Device> = Vec::new();
    let me = local_ip();
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        let _ = sock.set_broadcast(true);
        let _ = sock.set_read_timeout(Some(Duration::from_millis(300)));
        let pkt = query_packet();
        let mut targets = vec!["255.255.255.255".to_string()];
        if let Some(ip) = &me {
            if let Some((net, _)) = ip.rsplit_once('.') {
                targets.push(format!("{net}.255"));
            }
        }
        let end = Instant::now() + timeout;
        let mut next_send = Instant::now();
        let mut buf = [0u8; 2048];
        while Instant::now() < end {
            if Instant::now() >= next_send {
                for t in &targets {
                    let _ = sock.send_to(&pkt, (t.as_str(), DISCOVERY_PORT));
                }
                next_send = Instant::now() + Duration::from_secs(1);
            }
            if let Ok((n, addr)) = sock.recv_from(&mut buf) {
                let ip = addr.ip().to_string();
                if Some(&ip) == me.as_ref() || found.iter().any(|d| d.ip == ip) {
                    continue;
                }
                if let Some(d) = parse_response(&buf[..n], ip) {
                    found.push(d);
                }
            }
        }
    }
    if found.is_empty() {
        found = port_scan(me.as_deref());
    }
    found
}

fn port_scan(me: Option<&str>) -> Vec<Device> {
    let Some(me) = me else { return vec![] };
    let Some((net, _)) = me.rsplit_once('.') else { return vec![] };
    let hosts: Vec<String> = (1..255).map(|h| format!("{net}.{h}")).filter(|h| h != me).collect();
    let mut found = Vec::new();
    for chunk in hosts.chunks(64) {
        let handles: Vec<_> = chunk
            .iter()
            .cloned()
            .map(|h| {
                std::thread::spawn(move || {
                    let addr: SocketAddr = format!("{h}:{ROAP_PORT}").parse().ok()?;
                    TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok()?;
                    let url = format!("http://{h}:{ROAP_PORT}/roap/api/data?target=cur_channel");
                    let looks_lg = match ureq::get(&url).timeout(Duration::from_secs(2)).call() {
                        Ok(_) => true,
                        Err(ureq::Error::Status(code, r)) => {
                            let body = r.into_string().unwrap_or_default();
                            code == 401 || code == 400 || body.contains("ROAP")
                        }
                        Err(_) => false,
                    };
                    looks_lg.then(|| Device { ip: h, model: "LG TV (port taraması)".into(), mac: String::new() })
                })
            })
            .collect();
        found.extend(handles.into_iter().filter_map(|h| h.join().ok().flatten()));
    }
    found
}
