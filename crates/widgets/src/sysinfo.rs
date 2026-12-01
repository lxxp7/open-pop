//! System gauges: CPU, RAM, network and GPU, read from procfs/sysfs.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default)]
pub struct Readings {
    pub cpu: f32,      // %
    pub ram: f32,      // %
    pub gpu: f32,      // %
    pub gpu_temp: f32, // °C
    pub rx: f32,       // MB/s
    pub tx: f32,       // MB/s
    pub net_peak: f32,
    pub has_gpu: bool,
}

pub struct SysStats {
    cur: Mutex<Readings>,
    life: Mutex<Life>,
    wake: Condvar,
    running: AtomicU64,
}

#[derive(Default)]
struct Life {
    refs: u32,
    gen: u64,
}

impl SysStats {
    pub fn new() -> Arc<Self> {
        Arc::new(SysStats {
            cur: Mutex::new(Readings::default()),
            life: Mutex::new(Life::default()),
            wake: Condvar::new(),
            running: AtomicU64::new(0),
        })
    }

    pub fn snapshot(&self) -> Readings {
        *self.cur.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn acquire(self: &Arc<Self>) {
        let mut life = self.life.lock().unwrap_or_else(|e| e.into_inner());
        life.refs += 1;
        if self.running.load(Ordering::SeqCst) == 0 {
            life.gen += 1;
            let gen = life.gen;
            self.running.store(gen, Ordering::SeqCst);
            let me = Arc::clone(self);
            std::thread::Builder::new()
                .name("cw-sys".into())
                .spawn(move || me.run(gen))
                .ok();
        }
    }

    pub fn release(self: &Arc<Self>) {
        let mut life = self.life.lock().unwrap_or_else(|e| e.into_inner());
        life.refs = life.refs.saturating_sub(1);
        if life.refs == 0 {
            self.running.store(0, Ordering::SeqCst);
            self.wake.notify_all();
        }
    }

    fn run(self: Arc<Self>, gen: u64) {
        let mut last_cpu = read_cpu_times();
        let mut last_net = read_net_bytes();
        let mut last_t = Instant::now();
        let mut ticks: u64 = 0;
        let sysfs_gpu = gpu_busy().is_some() || gpu_temp().is_some();
        let mut nvidia = !sysfs_gpu && nvidia_smi().is_some();
        {
            let mut r = self.cur.lock().unwrap_or_else(|e| e.into_inner());
            r.has_gpu = sysfs_gpu || nvidia;
            r.net_peak = 1.0;
        }

        while self.running.load(Ordering::SeqCst) == gen {
            std::thread::sleep(Duration::from_millis(1000));
            if self.running.load(Ordering::SeqCst) != gen {
                break;
            }
            let now = Instant::now();
            let dt = (now - last_t).as_secs_f32().max(1e-3);
            last_t = now;

            let cpu_now = read_cpu_times();
            let cpu = cpu_percent(last_cpu, cpu_now);
            last_cpu = cpu_now;

            let ram = ram_percent();

            let net_now = read_net_bytes();
            let rx = (net_now.0.saturating_sub(last_net.0)) as f32 / dt / 1e6;
            let tx = (net_now.1.saturating_sub(last_net.1)) as f32 / dt / 1e6;
            last_net = net_now;

            let mut r = self.cur.lock().unwrap_or_else(|e| e.into_inner());
            r.cpu = cpu;
            r.ram = ram;
            r.rx = rx;
            r.tx = tx;
            r.net_peak = (rx + tx).max(r.net_peak * 0.984).max(0.1);
            if ticks.is_multiple_of(2) {
                if let Some(g) = gpu_busy() {
                    r.gpu = g;
                    r.has_gpu = true;
                }
                if let Some(t) = gpu_temp() {
                    r.gpu_temp = t;
                    r.has_gpu = true;
                }
                if nvidia {
                    match nvidia_smi() {
                        Some((util, temp)) => {
                            r.gpu = util;
                            r.gpu_temp = temp;
                            r.has_gpu = true;
                        }
                        None => nvidia = false,
                    }
                }
            }
            ticks += 1;
        }
    }
}

fn read_file(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn nvidia_smi() -> Option<(f32, f32)> {
    let out = common::process::run(
        "nvidia-smi",
        &[
            "--query-gpu=utilization.gpu,temperature.gpu",
            "--format=csv,noheader,nounits",
        ],
        std::time::Duration::from_secs(3),
    )
    .ok()?;
    if !out.ok() {
        return None;
    }
    let line = out.stdout.lines().next()?;
    let mut it = line.split(',');
    let util: f32 = it.next()?.trim().parse().ok()?;
    let temp: f32 = it.next()?.trim().parse().ok()?;
    Some((util.clamp(0.0, 100.0), temp))
}

fn read_cpu_times() -> (u64, u64) {
    let content = read_file("/proc/stat").unwrap_or_default();
    let line = content.lines().next().unwrap_or("");
    let nums: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse().ok())
        .collect();
    if nums.len() < 4 {
        return (0, 0);
    }
    let idle = nums[3] + nums.get(4).copied().unwrap_or(0);
    let total: u64 = nums.iter().sum();
    (idle, total)
}

fn cpu_percent(prev: (u64, u64), now: (u64, u64)) -> f32 {
    let d_idle = now.0.saturating_sub(prev.0) as f32;
    let d_total = now.1.saturating_sub(prev.1) as f32;
    if d_total <= 0.0 {
        return 0.0;
    }
    (100.0 * (1.0 - d_idle / d_total)).clamp(0.0, 100.0)
}

fn ram_percent() -> f32 {
    let content = read_file("/proc/meminfo").unwrap_or_default();
    let mut total = 0.0f32;
    let mut avail = 0.0f32;
    for line in content.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("MemTotal:") => total = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0),
            Some("MemAvailable:") => avail = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0),
            _ => {}
        }
    }
    if total <= 0.0 {
        return 0.0;
    }
    (100.0 * (1.0 - avail / total)).clamp(0.0, 100.0)
}

fn read_net_bytes() -> (u64, u64) {
    let content = read_file("/proc/net/dev").unwrap_or_default();
    let mut rx = 0u64;
    let mut tx = 0u64;
    for line in content.lines() {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface == "lo" || iface.is_empty() {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();
        if cols.len() >= 9 {
            rx += cols[0];
            tx += cols[8];
        }
    }
    (rx, tx)
}

fn gpu_busy() -> Option<f32> {
    let entries = std::fs::read_dir("/sys/class/drm").ok()?;
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let p = e.path().join("device/gpu_busy_percent");
        if let Some(txt) = read_file(&p.to_string_lossy()) {
            if let Ok(v) = txt.trim().parse::<f32>() {
                return Some(v.clamp(0.0, 100.0));
            }
        }
    }
    None
}

fn gpu_temp() -> Option<f32> {
    let entries = std::fs::read_dir("/sys/class/hwmon").ok()?;
    for e in entries.flatten() {
        let base = e.path();
        let hwname = read_file(&base.join("name").to_string_lossy())
            .unwrap_or_default()
            .trim()
            .to_string();
        if !matches!(
            hwname.as_str(),
            "amdgpu" | "nouveau" | "nvidia" | "i915" | "xe"
        ) {
            continue;
        }
        for idx in 1..=4 {
            let p = base.join(format!("temp{idx}_input"));
            if let Some(txt) = read_file(&p.to_string_lossy()) {
                if let Ok(v) = txt.trim().parse::<f32>() {
                    return Some(v / 1000.0);
                }
            }
        }
    }
    None
}
