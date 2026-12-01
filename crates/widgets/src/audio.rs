//! Real-time spectral analysis of the speaker output.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

pub const RATE: usize = 44_100;
pub const FFT: usize = 4096;
pub const HOP: usize = 1024;
const F_MIN: f32 = 40.0;
const F_MAX: f32 = 16_000.0;
const DB_FLOOR: f32 = -72.0;
const DB_CEIL: f32 = -14.0;

#[derive(Default)]
struct Levels {
    bands: usize,
    values: Vec<f32>,
    energy: f32,
}

pub struct AudioEngine {
    levels: Mutex<Levels>,
    life: Mutex<Life>,
    wake: Condvar,
    bands_want: AtomicU64,
}

#[derive(Default)]
struct Life {
    gen: u64,
    refs: u32,
    running: bool,
}

impl AudioEngine {
    pub fn new() -> Arc<Self> {
        Arc::new(AudioEngine {
            levels: Mutex::new(Levels {
                bands: 56,
                values: vec![0.0; 56],
                energy: 0.0,
            }),
            life: Mutex::new(Life::default()),
            wake: Condvar::new(),
            bands_want: AtomicU64::new(56),
        })
    }

    pub fn set_bands(&self, bands: usize) {
        let bands = bands.clamp(3, 512);
        self.bands_want.store(bands as u64, Ordering::Relaxed);
        let mut l = self.levels.lock().unwrap_or_else(|e| e.into_inner());
        if l.bands != bands {
            l.bands = bands;
            l.values = vec![0.0; bands];
        }
    }

    #[cfg(test)]
    pub fn set_test_levels(&self, values: &[f32], energy: f32) {
        let mut l = self.levels.lock().unwrap_or_else(|e| e.into_inner());
        l.bands = values.len();
        l.values = values.to_vec();
        l.energy = energy;
    }

    pub fn snapshot(&self) -> (Vec<f32>, f32) {
        let l = self.levels.lock().unwrap_or_else(|e| e.into_inner());
        (l.values.clone(), l.energy)
    }

    pub fn acquire(self: &Arc<Self>) {
        let mut life = self.life.lock().unwrap_or_else(|e| e.into_inner());
        life.refs += 1;
        if !life.running {
            life.gen += 1;
            life.running = true;
            let gen = life.gen;
            let me = Arc::clone(self);
            std::thread::Builder::new()
                .name("cw-audio".into())
                .spawn(move || me.run(gen))
                .ok();
        }
    }

    pub fn release(self: &Arc<Self>) {
        let mut life = self.life.lock().unwrap_or_else(|e| e.into_inner());
        life.refs = life.refs.saturating_sub(1);
        if life.refs == 0 && life.running {
            life.gen += 1;
            life.running = false;
            self.wake.notify_all();
        }
    }

    fn current(&self, gen: u64) -> bool {
        self.life.lock().map(|l| l.gen == gen).unwrap_or(false)
    }

    fn run(self: Arc<Self>, gen: u64) {
        let window: Vec<f32> = (0..FFT)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (FFT as f32 - 1.0)).cos())
            .collect();
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT);

        let mut buf = vec![0.0f32; FFT];
        let mut gain = 1.0f32;

        while self.current(gen) {
            if let Err(()) = self.capture_loop(gen, &window, &*fft, &mut buf, &mut gain) {
                if let Ok(mut l) = self.levels.lock() {
                    l.values.fill(0.0);
                    l.energy = 0.0;
                }
            }
            if !self.current(gen) {
                break;
            }
            let life = self.life.lock().unwrap_or_else(|e| e.into_inner());
            let (life, _) = self
                .wake
                .wait_timeout(life, Duration::from_secs(2))
                .unwrap_or_else(|e| e.into_inner());
            drop(life);
        }
    }

    fn capture_loop(
        &self,
        gen: u64,
        window: &[f32],
        fft: &dyn rustfft::Fft<f32>,
        buf: &mut [f32],
        gain: &mut f32,
    ) -> Result<(), ()> {
        use std::process::{Command, Stdio};

        let monitor = default_monitor();
        let mut child = Command::new("parec")
            .args([
                "--format=s16le",
                &format!("--rate={RATE}"),
                "--channels=2",
                "--latency-msec=25",
                "-d",
                &monitor,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|_| ())?;

        let mut stdout = child.stdout.take().ok_or(())?;
        let nbytes = HOP * 2 * 2;
        let mut raw = vec![0u8; nbytes];

        let mut edges = band_edges(current_bands(self));
        let mut smoothed = vec![0.0f32; edges.len().saturating_sub(1)];

        let result = (|| -> Result<(), ()> {
            while self.current(gen) {
                if read_full(&mut stdout, &mut raw).is_err() {
                    return Err(());
                }
                let want = current_bands(self);
                if want + 1 != edges.len() {
                    edges = band_edges(want);
                    smoothed = vec![0.0f32; want];
                }
                self.process(&raw, window, fft, buf, &edges, &mut smoothed, gain);
            }
            Ok(())
        })();

        let _ = child.kill();
        let _ = child.wait();
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn process(
        &self,
        raw: &[u8],
        window: &[f32],
        fft: &dyn rustfft::Fft<f32>,
        buf: &mut [f32],
        edges: &[usize],
        smoothed: &mut [f32],
        gain: &mut f32,
    ) {
        let bands = smoothed.len();
        let frames = raw.len() / 4;
        let mut mono = Vec::with_capacity(frames);
        for f in 0..frames {
            let l = i16::from_le_bytes([raw[f * 4], raw[f * 4 + 1]]) as f32;
            let r = i16::from_le_bytes([raw[f * 4 + 2], raw[f * 4 + 3]]) as f32;
            mono.push((l + r) * (0.5 / 32768.0));
        }
        buf.copy_within(HOP.., 0);
        let tail = FFT - HOP;
        for (i, m) in mono.iter().take(HOP).enumerate() {
            buf[tail + i] = *m;
        }

        let mut spectrum: Vec<Complex<f32>> = buf
            .iter()
            .zip(window)
            .map(|(s, w)| Complex::new(s * w, 0.0))
            .collect();
        fft.process(&mut spectrum);
        let scale = 2.0 / FFT as f32;
        let mag: Vec<f32> = spectrum[..FFT / 2]
            .iter()
            .map(|c| c.norm() * scale)
            .collect();

        let mut norm = vec![0.0f32; bands];
        for i in 0..bands {
            let a = edges[i].min(mag.len().saturating_sub(1));
            let b = edges[i + 1].min(mag.len());
            let seg_max = if b > a {
                mag[a..b].iter().copied().fold(0.0f32, f32::max)
            } else {
                mag[a]
            };
            let db = 20.0 * (seg_max + 1e-9).log10();
            let mut n = ((db - DB_FLOOR) / (DB_CEIL - DB_FLOOR)).clamp(0.0, 1.0);
            let tilt = 1.0 + 0.45 * (i as f32 / (bands.max(2) - 1) as f32);
            n = (n * tilt).clamp(0.0, 1.0);
            norm[i] = n;
        }

        let peak = norm.iter().copied().fold(0.0f32, f32::max);
        let target = (1.0 / peak.max(0.18)).min(2.6);
        let k = if target < *gain { 0.05 } else { 0.01 };
        *gain += (target - *gain) * k;
        for n in &mut norm {
            *n = (*n * *gain).clamp(0.0, 1.0);
        }

        if bands >= 5 {
            let src = norm.clone();
            for i in 0..bands {
                let l = src[i.saturating_sub(1)];
                let c = src[i];
                let r = src[(i + 1).min(bands - 1)];
                norm[i] = (l + 2.0 * c + r) * 0.25;
            }
        }

        for i in 0..bands {
            let k = if norm[i] > smoothed[i] { 0.62 } else { 0.16 };
            smoothed[i] += (norm[i] - smoothed[i]) * k;
        }
        let mean = smoothed.iter().sum::<f32>() / bands.max(1) as f32;

        if let Ok(mut l) = self.levels.lock() {
            if l.values.len() == bands {
                l.values.copy_from_slice(smoothed);
            } else {
                l.values = smoothed.to_vec();
            }
            l.energy = (mean * 1.8).clamp(0.0, 1.0);
        }
    }
}

fn current_bands(engine: &AudioEngine) -> usize {
    engine.bands_want.load(Ordering::Relaxed) as usize
}

fn read_full(r: &mut impl std::io::Read, buf: &mut [u8]) -> std::io::Result<()> {
    let mut done = 0;
    while done < buf.len() {
        match r.read(&mut buf[done..]) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "parec stream closed",
                ))
            }
            Ok(n) => done += n,
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn band_edges(bands: usize) -> Vec<usize> {
    let bands = bands.max(1);
    let lo = F_MIN.log10();
    let hi = F_MAX.log10();
    let nyq = FFT / 2;
    let mut idx = Vec::with_capacity(bands + 1);
    for i in 0..=bands {
        let f = 10f32.powf(lo + (hi - lo) * (i as f32 / bands as f32));
        let bin = (f * FFT as f32 / RATE as f32).round() as i64;
        idx.push(bin.clamp(1, nyq as i64) as usize);
    }
    for i in 1..idx.len() {
        if idx[i] <= idx[i - 1] {
            idx[i] = (idx[i - 1] + 1).min(nyq);
        }
    }
    idx
}

fn default_monitor() -> String {
    if let Ok(out) = common::process::run("pactl", &["get-default-sink"], Duration::from_secs(3)) {
        let sink = out.stdout.trim();
        if !sink.is_empty() {
            return format!("{sink}.monitor");
        }
    }
    "@DEFAULT_MONITOR@".to_string()
}
