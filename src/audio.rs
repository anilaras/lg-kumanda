//! Ses çıkışı: PulseAudio/PipeWire (libpulse-simple), yoksa ALSA (libasound).
//! Kütüphaneler çalışma anında yüklenir; derleme için başlık dosyası gerekmez.

use libloading::Library;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CString};

#[repr(C)]
struct PaSampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct PaBufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

type PaNew = unsafe extern "C" fn(
    *const c_char, *const c_char, c_int, *const c_char, *const c_char,
    *const PaSampleSpec, *const c_void, *const PaBufferAttr, *mut c_int,
) -> *mut c_void;
type PaWrite = unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_int) -> c_int;
type PaFree = unsafe extern "C" fn(*mut c_void);

type AlsaOpen = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
type AlsaSetParams = unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
type AlsaWritei = unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong) -> c_long;
type AlsaRecover = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
type AlsaClose = unsafe extern "C" fn(*mut c_void) -> c_int;

enum Backend {
    Pulse { h: *mut c_void, write: PaWrite, free: PaFree },
    Alsa { pcm: *mut c_void, writei: AlsaWritei, recover: AlsaRecover, close: AlsaClose },
}

pub struct AudioOut {
    _lib: Library,
    backend: Backend,
    pub rate: u32,
    pub channels: u16,
}

// Tanıtıcılar yalnızca ses iş parçacığında kullanılır.
unsafe impl Send for AudioOut {}

impl AudioOut {
    pub fn open(rate: u32, channels: u16) -> Result<Self, String> {
        Self::open_pulse(rate, channels).or_else(|e1| {
            Self::open_alsa(rate, channels).map_err(|e2| format!("ses açılamadı: pulse: {e1}; alsa: {e2}"))
        })
    }

    fn open_pulse(rate: u32, channels: u16) -> Result<Self, String> {
        unsafe {
            let lib = Library::new("libpulse-simple.so.0").map_err(|e| e.to_string())?;
            let new: PaNew = *lib.get::<PaNew>(b"pa_simple_new\0").map_err(|e| e.to_string())?;
            let write: PaWrite = *lib.get::<PaWrite>(b"pa_simple_write\0").map_err(|e| e.to_string())?;
            let free: PaFree = *lib.get::<PaFree>(b"pa_simple_free\0").map_err(|e| e.to_string())?;
            let spec = PaSampleSpec { format: 3 /* PA_SAMPLE_S16LE */, rate, channels: channels as u8 };
            let bytes_per_sec = rate * channels as u32 * 2;
            let attr = PaBufferAttr {
                maxlength: u32::MAX,
                tlength: bytes_per_sec / 5, // ~200 ms
                prebuf: u32::MAX,
                minreq: u32::MAX,
                fragsize: u32::MAX,
            };
            let name = CString::new("LG Kumanda").unwrap();
            let sname = CString::new("TV yayını").unwrap();
            let mut err: c_int = 0;
            let h = new(
                std::ptr::null(), name.as_ptr(), 1 /* PA_STREAM_PLAYBACK */, std::ptr::null(),
                sname.as_ptr(), &spec, std::ptr::null(), &attr, &mut err,
            );
            if h.is_null() {
                return Err(format!("pa_simple_new hata {err}"));
            }
            Ok(AudioOut { _lib: lib, backend: Backend::Pulse { h, write, free }, rate, channels })
        }
    }

    fn open_alsa(rate: u32, channels: u16) -> Result<Self, String> {
        unsafe {
            let lib = Library::new("libasound.so.2").map_err(|e| e.to_string())?;
            let open: AlsaOpen = *lib.get::<AlsaOpen>(b"snd_pcm_open\0").map_err(|e| e.to_string())?;
            let set: AlsaSetParams = *lib.get::<AlsaSetParams>(b"snd_pcm_set_params\0").map_err(|e| e.to_string())?;
            let writei: AlsaWritei = *lib.get::<AlsaWritei>(b"snd_pcm_writei\0").map_err(|e| e.to_string())?;
            let recover: AlsaRecover = *lib.get::<AlsaRecover>(b"snd_pcm_recover\0").map_err(|e| e.to_string())?;
            let close: AlsaClose = *lib.get::<AlsaClose>(b"snd_pcm_close\0").map_err(|e| e.to_string())?;
            let dev = CString::new("default").unwrap();
            let mut pcm: *mut c_void = std::ptr::null_mut();
            let r = open(&mut pcm, dev.as_ptr(), 0 /* PLAYBACK */, 0);
            if r < 0 {
                return Err(format!("snd_pcm_open {r}"));
            }
            // SND_PCM_FORMAT_S16_LE = 2, SND_PCM_ACCESS_RW_INTERLEAVED = 3
            let r = set(pcm, 2, 3, channels as c_uint, rate, 1, 200_000);
            if r < 0 {
                close(pcm);
                return Err(format!("snd_pcm_set_params {r}"));
            }
            Ok(AudioOut { _lib: lib, backend: Backend::Alsa { pcm, writei, recover, close }, rate, channels })
        }
    }

    /// Örnekleri yazar; cihaz arabelleği doluysa bekler (doğal zamanlama).
    pub fn write(&mut self, samples: &[i16]) -> Result<(), String> {
        unsafe {
            match &self.backend {
                Backend::Pulse { h, write, .. } => {
                    let mut err = 0;
                    if write(*h, samples.as_ptr() as *const c_void, samples.len() * 2, &mut err) < 0 {
                        return Err(format!("pa_simple_write {err}"));
                    }
                }
                Backend::Alsa { pcm, writei, recover, .. } => {
                    let ch = self.channels.max(1) as usize;
                    let mut off = 0usize;
                    let frames = samples.len() / ch;
                    while off < frames {
                        let r = writei(*pcm, samples[off * ch..].as_ptr() as *const c_void, (frames - off) as c_ulong);
                        if r < 0 {
                            if recover(*pcm, r as c_int, 1) < 0 {
                                return Err(format!("snd_pcm_writei {r}"));
                            }
                        } else {
                            off += r as usize;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Drop for AudioOut {
    fn drop(&mut self) {
        unsafe {
            match &self.backend {
                Backend::Pulse { h, free, .. } => free(*h),
                Backend::Alsa { pcm, close, .. } => {
                    close(*pcm);
                }
            }
        }
    }
}
