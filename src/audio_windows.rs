//! Windows ses çıkışı (WASAPI, cpal üzerinden).
//!
//! Linux sürümüyle aynı arayüz: `AudioOut::open(rate, channels)` ve engelleyen `write()`.
//! Windows paylaşımlı modda cihazın kendi örnekleme hızı kullanıldığı için gerekirse
//! doğrusal yeniden örnekleme yapılır.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct AudioOut {
    _stream: cpal::Stream,
    buf: Arc<Mutex<VecDeque<f32>>>,
    pub rate: u32,
    pub channels: u16,
    dev_rate: u32,
    dev_ch: usize,
    pos: f64,
    prev: Vec<f32>,
}

impl AudioOut {
    pub fn open(rate: u32, channels: u16) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("ses çıkış aygıtı bulunamadı")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let dev_rate = config.sample_rate.0;
        let dev_ch = config.channels as usize;
        let buf: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::new()));
        let err = |e| eprintln!("ses hatası: {e}");

        let b = buf.clone();
        let stream = match format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    let mut q = b.lock().unwrap();
                    for x in data.iter_mut() {
                        *x = q.pop_front().unwrap_or(0.0);
                    }
                },
                err,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    let mut q = b.lock().unwrap();
                    for x in data.iter_mut() {
                        *x = (q.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_output_stream(
                &config,
                move |data: &mut [u16], _| {
                    let mut q = b.lock().unwrap();
                    for x in data.iter_mut() {
                        *x = ((q.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16;
                    }
                },
                err,
                None,
            ),
            other => return Err(format!("desteklenmeyen ses biçimi: {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;

        Ok(AudioOut {
            _stream: stream,
            buf,
            rate,
            channels,
            dev_rate,
            dev_ch,
            pos: 0.0,
            prev: vec![0.0; channels.max(1) as usize],
        })
    }

    /// 16 bit araya girmeli örnekleri kuyruğa ekler; kuyruk ~250 ms'yi aşarsa bekler.
    pub fn write(&mut self, samples: &[i16]) -> Result<(), String> {
        let ch = self.channels.max(1) as usize;
        let frames: Vec<&[i16]> = samples.chunks_exact(ch).collect();
        if frames.is_empty() {
            return Ok(());
        }
        let to_f = |v: i16| v as f32 / 32768.0;
        let mut out: Vec<f32> = Vec::with_capacity(frames.len() * self.dev_ch * 2);
        let mut push = |frame: &[f32], out: &mut Vec<f32>| {
            for c in 0..self.dev_ch {
                out.push(if ch == 1 { frame[0] } else if c < ch.min(2) { frame[c] } else { 0.0 });
            }
        };

        if self.dev_rate == self.rate {
            for f in &frames {
                let ff: Vec<f32> = f.iter().map(|v| to_f(*v)).collect();
                push(&ff, &mut out);
            }
        } else {
            // Önceki parçanın son karesi + bu parça üzerinde doğrusal ara değerleme
            let mut ext: Vec<Vec<f32>> = Vec::with_capacity(frames.len() + 1);
            ext.push(self.prev.clone());
            ext.extend(frames.iter().map(|f| f.iter().map(|v| to_f(*v)).collect::<Vec<f32>>()));
            let step = self.rate as f64 / self.dev_rate as f64;
            let last = (ext.len() - 1) as f64;
            let mut t = self.pos;
            let mut tmp = vec![0.0f32; ch];
            while t < last {
                let i = t.floor() as usize;
                let a = t - i as f64;
                for c in 0..ch {
                    tmp[c] = ext[i][c] + (ext[i + 1][c] - ext[i][c]) * a as f32;
                }
                push(&tmp, &mut out);
                t += step;
            }
            self.pos = t - last;
            self.prev = ext.pop().unwrap();
        }

        let limit = (self.dev_rate as usize * self.dev_ch) / 4;
        loop {
            {
                let mut q = self.buf.lock().unwrap();
                if q.len() < limit {
                    q.extend(out);
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
