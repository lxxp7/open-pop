//! States shown in the menu (Wi-Fi, Bluetooth, power profile, volume...):
//! **read-only**, never a toggle here.
//!
//! Everything is pure except [`Probe::run`]: the commands and the parsing of
//! their output are tested without touching the machine. Reads run in worker
//! threads started after the first paint, each with a maximum delay
//! ([`PROBE_TIMEOUT`]): a slow or silent tool (a `bluetoothctl` without adapter
//! blocks for seconds) simply leaves the state "unknown", never delaying the
//! display.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use super::tree::{cmd, dark_mode_file, dnd_file, Cmd, Env};

pub const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Battery,
    Balanced,
    Performance,
}

impl Profile {
    pub fn label(self) -> &'static str {
        match self {
            Profile::Battery => "Power saver",
            Profile::Balanced => "Balanced",
            Profile::Performance => "Performance",
        }
    }
}

impl Profile {
    pub fn system76_name(self) -> &'static str {
        match self {
            Profile::Battery => "battery",
            Profile::Balanced => "balanced",
            Profile::Performance => "performance",
        }
    }

    pub fn ppd_name(self) -> &'static str {
        match self {
            Profile::Battery => "power-saver",
            Profile::Balanced => "balanced",
            Profile::Performance => "performance",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    pub percent: u32,
    pub muted: bool,
}

/// What is known about the machine. `None` = unknown (not read yet, tool
/// missing or too slow).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub airplane: Option<bool>,
    pub dnd: Option<bool>,
    pub dark: Option<bool>,
    pub profile: Option<Profile>,
    pub volume: Option<Volume>,
    pub mic_muted: Option<bool>,
    pub brightness: Option<u32>,
    pub updates: Option<(usize, usize)>,
}

impl Status {
    pub fn merge(&mut self, other: Status) {
        macro_rules! take {
            ($($f:ident),*) => { $( if other.$f.is_some() { self.$f = other.$f; } )* };
        }
        take!(
            wifi, bluetooth, airplane, dnd, dark, profile, volume, mic_muted, brightness, updates
        );
    }
}

impl Status {
    /// Replaces the fields covered by `probe` with those of `fresh`, **including
    /// unknowns**: after an action, if the re-read failed, the old value is stale and
    /// must no longer be displayed or serve as the basis of the next toggle. `nmcli`:
    /// Wi-Fi comes from `nmcli`, not `rfkill`.
    pub fn replace(&mut self, probe: Probe, fresh: Status, nmcli: bool) {
        match probe {
            Probe::Wifi => self.wifi = fresh.wifi,
            Probe::Radios => {
                self.bluetooth = fresh.bluetooth;
                self.airplane = fresh.airplane;
                if !nmcli {
                    self.wifi = fresh.wifi;
                }
            }
            Probe::Profile => self.profile = fresh.profile,
            Probe::Volume => self.volume = fresh.volume,
            Probe::Mic => self.mic_muted = fresh.mic_muted,
            Probe::Brightness => self.brightness = fresh.brightness,
            Probe::Files => {
                self.dnd = fresh.dnd;
                self.dark = fresh.dark;
                self.updates = fresh.updates;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Probe {
    /// `nmcli radio wifi`.
    Wifi,
    /// `rfkill`: Bluetooth, airplane mode (and Wi-Fi without `nmcli`).
    Radios,
    /// `system76-power profile` or `powerprofilesctl get`.
    Profile,
    /// `wpctl get-volume` of the output.
    Volume,
    /// `wpctl get-volume` of the input.
    Mic,
    /// `brightnessctl -m info`.
    Brightness,
    /// Small files: Do Not Disturb, theme, update cache.
    Files,
}

/// Freshness of reads: a read started **before** an action on the same value
/// and returning **after** it would show the old state and overwrite the fresh
/// one; it is ignored.
#[derive(Debug, Default)]
pub struct Freshness {
    counter: u64,
    since: std::collections::HashMap<Probe, u64>,
}

impl Freshness {
    pub fn current(&self) -> u64 {
        self.counter
    }

    /// An action starts: any read of `probes` started before becomes stale.
    /// Returns the action's generation.
    pub fn begin_action(&mut self, probes: &[Probe]) -> u64 {
        self.counter += 1;
        for p in probes {
            self.since.insert(*p, self.counter);
        }
        self.counter
    }

    /// Is a read of `probe`, started at generation `launched`, still valid?
    pub fn accepts(&self, probe: Probe, launched: u64) -> bool {
        launched >= self.since.get(&probe).copied().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileTool {
    /// `system76-power` (Pop!_OS).
    System76,
    /// `powerprofilesctl` (power-profiles-daemon).
    Ppd,
}

pub fn profile_tool(env: &dyn Env) -> Option<ProfileTool> {
    if env.has_bin("system76-power") {
        Some(ProfileTool::System76)
    } else if env.has_bin("powerprofilesctl") {
        Some(ProfileTool::Ppd)
    } else {
        None
    }
}

pub fn probes(env: &dyn Env) -> Vec<Probe> {
    let mut v = vec![Probe::Files];
    if env.has_wifi_hw() && env.has_bin("nmcli") {
        v.push(Probe::Wifi);
    }
    if env.has_bin("rfkill") && (env.has_wifi_hw() || env.has_bluetooth_hw()) {
        v.push(Probe::Radios);
    }
    if profile_tool(env).is_some() {
        v.push(Probe::Profile);
    }
    if env.has_bin("wpctl") {
        v.push(Probe::Volume);
        v.push(Probe::Mic);
    }
    if env.has_bin("brightnessctl") && env.has_backlight() {
        v.push(Probe::Brightness);
    }
    v
}

impl Probe {
    pub fn command(self, env: &dyn Env) -> Option<Cmd> {
        match self {
            Probe::Wifi => Some(cmd(&["nmcli", "radio", "wifi"])),
            Probe::Radios => Some(cmd(&["rfkill", "-n", "-o", "TYPE,SOFT"])),
            Probe::Profile => match profile_tool(env)? {
                ProfileTool::System76 => Some(cmd(&["system76-power", "profile"])),
                ProfileTool::Ppd => Some(cmd(&["powerprofilesctl", "get"])),
            },
            Probe::Volume => Some(cmd(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"])),
            Probe::Mic => Some(cmd(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SOURCE@"])),
            Probe::Brightness => Some(cmd(&["brightnessctl", "-m", "info"])),
            Probe::Files => None,
        }
    }

    pub fn parse(self, env: &dyn Env, out: &str) -> Status {
        let mut st = Status::default();
        match self {
            Probe::Wifi => st.wifi = parse_enabled(out),
            Probe::Radios => {
                let r = parse_rfkill(out);
                st.bluetooth = r.bluetooth;
                st.airplane = r.airplane;
                if !env.has_bin("nmcli") {
                    st.wifi = r.wlan;
                }
            }
            Probe::Profile => st.profile = parse_profile(out),
            Probe::Volume => st.volume = parse_volume(out),
            Probe::Mic => st.mic_muted = parse_volume(out).map(|v| v.muted),
            Probe::Brightness => st.brightness = parse_brightness(out),
            Probe::Files => {}
        }
        st
    }

    pub fn run(self, env: &dyn Env, timeout: Duration) -> Status {
        if self == Probe::Files {
            return read_files();
        }
        let Some(argv) = self.command(env) else {
            return Status::default();
        };
        match run_capture_cancellable(&argv, timeout, &SHUTDOWN) {
            Some(out) => self.parse(env, &out),
            None => Status::default(),
        }
    }
}

/// Menu close requested: in-flight state reads kill their child (see
/// [`run_capture_cancellable`]).
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

pub fn request_shutdown() {
    SHUTDOWN.store(true, Ordering::Relaxed);
}

/// Child guard: killed and waited for at scope exit, whatever the outcome
/// (timeout, cancellation, panic); never an orphan.
struct ChildGuard(std::process::Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        // Already finished and waited for: `kill` does nothing (std never targets an
        // already reaped PID).
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs `argv` (neutral locale, no shell) and returns its stdout if it
/// succeeds before `timeout`; otherwise the child is killed (it is **our**
/// `Child`, never a `pkill`) and `None` is returned. Not interruptible: for
/// **actions** (a requested toggle must run to completion).
pub fn run_capture(argv: &[String], timeout: Duration) -> Option<String> {
    run_capture_cancellable(argv, timeout, &AtomicBool::new(false))
}

/// Like [`run_capture`], but the child is also killed and waited for as soon
/// as `cancel` becomes `true` (menu closing: a stuck `wpctl` does not stay
/// orphaned).
pub fn run_capture_cancellable(
    argv: &[String],
    timeout: Duration,
    cancel: &AtomicBool,
) -> Option<String> {
    let (program, args) = argv.split_first()?;
    let mut command = Command::new(program);
    // Same environment as launched applications: without the settings made for
    // the menu alone (Cairo rendering, layer-shell path).
    super::exec::apply_child_env(&mut command);
    let mut guard = ChildGuard(
        command
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?,
    );
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None; // `guard` kills and waits for the child
        }
        match guard.0.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut pipe) = guard.0.stdout.take() {
                    let _ = pipe.by_ref().take(64 * 1024).read_to_string(&mut out);
                }
                return status.success().then_some(out);
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(4));
            }
            _ => return None,
        }
    }
}

/// Files read: `~/.config/cosmic/.../do_not_disturb`, `is_dark`, Update
/// Center caches. A few bytes each.
fn read_files() -> Status {
    let read = |p: PathBuf| std::fs::read_to_string(p).ok();
    Status {
        dnd: read(dnd_file()).and_then(|s| parse_bool(&s)),
        dark: read(dark_mode_file()).and_then(|s| parse_bool(&s)),
        updates: newest_update_state(),
        ..Status::default()
    }
}

/// Age beyond which the update cache is no longer reliable: better "unknown"
/// than an "Up to date" weeks old.
pub const UPDATE_CACHE_MAX_AGE: Duration = Duration::from_secs(24 * 3600);

/// Update Center caches, the most recent wins. No `apt` command: the cache is
/// written by the Center's periodic checker.
fn newest_update_state() -> Option<(usize, usize)> {
    let cache = common::xdg::cache_home();
    let candidates = [
        cache.join("cosmic-update-center-rs").join("state"),
        cache.join("cosmic-update-center.state"),
    ];
    let read = candidates.iter().filter_map(|p| {
        let modified = std::fs::metadata(p).and_then(|m| m.modified()).ok()?;
        let counts = parse_update_state(&std::fs::read_to_string(p).ok()?)?;
        Some((modified, counts))
    });
    pick_update_state(read, SystemTime::now())
}

/// The most recent of the caches read, if it is no older than
/// [`UPDATE_CACHE_MAX_AGE`] at instant `now` (a date in the future, i.e. a skewed
/// clock, counts as stale).
pub fn pick_update_state(
    candidates: impl IntoIterator<Item = (SystemTime, (usize, usize))>,
    now: SystemTime,
) -> Option<(usize, usize)> {
    let (modified, counts) = candidates.into_iter().max_by_key(|(m, _)| *m)?;
    let age = now.duration_since(modified).ok()?;
    (age <= UPDATE_CACHE_MAX_AGE).then_some(counts)
}

/// `"true"` / `"false"` (cosmic-config files).
pub fn parse_bool(s: &str) -> Option<bool> {
    match s.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// `enabled` / `disabled` (`nmcli` output, locale-neutral).
pub fn parse_enabled(s: &str) -> Option<bool> {
    match s.trim() {
        "enabled" => Some(true),
        "disabled" => Some(false),
        _ => None,
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Radios {
    pub wlan: Option<bool>,
    pub bluetooth: Option<bool>,
    pub airplane: Option<bool>,
}

/// Parses `rfkill -n -o TYPE,SOFT`: lines `wlan unblocked`,
/// `bluetooth blocked`.
pub fn parse_rfkill(s: &str) -> Radios {
    let mut r = Radios::default();
    let mut total = 0;
    let mut blocked = 0;
    for line in s.lines() {
        let mut it = line.split_whitespace();
        let (Some(kind), Some(soft)) = (it.next(), it.next()) else {
            continue;
        };
        let on = match soft {
            "unblocked" => true,
            "blocked" => false,
            _ => continue,
        };
        total += 1;
        if !on {
            blocked += 1;
        }
        let slot = match kind {
            "wlan" => &mut r.wlan,
            "bluetooth" => &mut r.bluetooth,
            _ => continue,
        };
        *slot = Some(slot.unwrap_or(false) || on);
    }
    if total > 0 {
        r.airplane = Some(blocked == total);
    }
    r
}

/// `Power Profile: Balanced` (system76-power) or `power-saver` (ppd).
pub fn parse_profile(s: &str) -> Option<Profile> {
    let first = s.lines().next()?.trim().to_lowercase();
    let word = first.rsplit(':').next()?.trim();
    match word {
        "battery" | "power-saver" => Some(Profile::Battery),
        "balanced" => Some(Profile::Balanced),
        "performance" => Some(Profile::Performance),
        _ => None,
    }
}

/// `Volume: 0.50` or `Volume: 0.50 [MUTED]` (wpctl).
pub fn parse_volume(s: &str) -> Option<Volume> {
    let rest = s.trim().strip_prefix("Volume:")?;
    let mut it = rest.split_whitespace();
    let value: f64 = it.next()?.parse().ok()?;
    if !value.is_finite() || !(0.0..=10.0).contains(&value) {
        return None;
    }
    Some(Volume {
        percent: (value * 100.0).round() as u32,
        muted: it.any(|w| w == "[MUTED]"),
    })
}

/// `brightnessctl -m info`: `intel_backlight,backlight,4800,50%,9600`.
pub fn parse_brightness(s: &str) -> Option<u32> {
    let field = s.lines().next()?.split(',').nth(3)?;
    field.trim().strip_suffix('%')?.parse().ok()
}

/// Update checker cache: `apt:flatpak`.
pub fn parse_update_state(s: &str) -> Option<(usize, usize)> {
    let (a, f) = s.trim().split_once(':')?;
    Some((a.parse().ok()?, f.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::super::tree::testenv::{full, FakeEnv};
    use super::*;

    #[test]
    fn parses_nmcli_and_cosmic_booleans() {
        assert_eq!(parse_enabled("enabled\n"), Some(true));
        assert_eq!(parse_enabled("disabled"), Some(false));
        assert_eq!(parse_enabled("deactivated"), None, "never guessed");
        assert_eq!(parse_bool("true\n"), Some(true));
        assert_eq!(parse_bool("false"), Some(false));
        assert_eq!(parse_bool(""), None);
    }

    #[test]
    fn parses_rfkill_radios_and_airplane_mode() {
        let r = parse_rfkill("wlan unblocked\nbluetooth blocked\n");
        assert_eq!(r.wlan, Some(true));
        assert_eq!(r.bluetooth, Some(false));
        assert_eq!(r.airplane, Some(false));
        let all = parse_rfkill("wlan blocked\nbluetooth blocked\n");
        assert_eq!(all.airplane, Some(true));
        assert_eq!(parse_rfkill(""), Radios::default());
        assert_eq!(
            parse_rfkill("bluetooth blocked\nbluetooth unblocked\n").bluetooth,
            Some(true)
        );
        assert_eq!(parse_rfkill("garbage\nwlan maybe\n"), Radios::default());
    }

    #[test]
    fn parses_power_profiles_of_both_tools() {
        assert_eq!(
            parse_profile("Power Profile: Balanced\nGPU: x\n"),
            Some(Profile::Balanced)
        );
        assert_eq!(
            parse_profile("Power Profile: Battery"),
            Some(Profile::Battery)
        );
        assert_eq!(parse_profile("power-saver\n"), Some(Profile::Battery));
        assert_eq!(parse_profile("performance"), Some(Profile::Performance));
        assert_eq!(parse_profile("???"), None);
        assert_eq!(parse_profile(""), None);
    }

    #[test]
    fn parses_wpctl_volume() {
        assert_eq!(
            parse_volume("Volume: 0.42\n"),
            Some(Volume {
                percent: 42,
                muted: false
            })
        );
        assert_eq!(
            parse_volume("Volume: 1.00 [MUTED]"),
            Some(Volume {
                percent: 100,
                muted: true
            })
        );
        assert_eq!(parse_volume("Volume: nan"), None);
        assert_eq!(parse_volume("Volume: 99"), None, "absurd value");
        assert_eq!(parse_volume("oops"), None);
    }

    #[test]
    fn parses_brightness_and_update_cache() {
        assert_eq!(
            parse_brightness("intel_backlight,backlight,4800,50%,9600\n"),
            Some(50)
        );
        assert_eq!(parse_brightness("x,y,1"), None);
        assert_eq!(parse_update_state("3:1\n"), Some((3, 1)));
        assert_eq!(parse_update_state("3"), None);
        assert_eq!(parse_update_state("a:b"), None);
    }

    #[test]
    fn merge_keeps_known_values_and_takes_new_ones() {
        let mut st = Status {
            wifi: Some(true),
            ..Status::default()
        };
        st.merge(Status {
            wifi: None,
            dnd: Some(true),
            ..Status::default()
        });
        assert_eq!(st.wifi, Some(true));
        assert_eq!(st.dnd, Some(true));
        st.merge(Status {
            wifi: Some(false),
            ..Status::default()
        });
        assert_eq!(st.wifi, Some(false));
    }

    #[test]
    fn replace_forgets_what_a_failed_reread_could_not_confirm() {
        let mut st = Status {
            wifi: Some(true),
            bluetooth: Some(true),
            airplane: Some(false),
            volume: Some(Volume {
                percent: 40,
                muted: false,
            }),
            ..Status::default()
        };
        st.replace(Probe::Wifi, Status::default(), true);
        assert_eq!(st.wifi, None);
        assert_eq!(st.bluetooth, Some(true), "other fields untouched");
        st.wifi = Some(true);
        st.replace(Probe::Radios, Status::default(), true);
        assert_eq!(
            (st.bluetooth, st.airplane, st.wifi),
            (None, None, Some(true))
        );
        st.replace(Probe::Radios, Status::default(), false);
        assert_eq!(st.wifi, None);
        st.replace(
            Probe::Volume,
            Status {
                volume: Some(Volume {
                    percent: 45,
                    muted: true,
                }),
                ..Status::default()
            },
            true,
        );
        assert_eq!(st.volume.map(|v| v.percent), Some(45));
        st.replace(Probe::Volume, Status::default(), true);
        assert_eq!(st.volume, None);
    }

    #[test]
    fn a_probe_older_than_the_last_action_is_ignored() {
        let mut f = Freshness::default();
        let launched = f.current();
        assert!(f.accepts(Probe::Wifi, launched));
        let gen = f.begin_action(&[Probe::Wifi, Probe::Radios]);
        assert!(
            !f.accepts(Probe::Wifi, launched),
            "started before the action"
        );
        assert!(!f.accepts(Probe::Radios, launched));
        assert!(f.accepts(Probe::Volume, launched), "value not concerned");
        assert!(f.accepts(Probe::Wifi, gen), "started after");
        let gen2 = f.begin_action(&[Probe::Wifi]);
        assert!(!f.accepts(Probe::Wifi, gen));
        assert!(f.accepts(Probe::Wifi, gen2));
    }

    #[test]
    fn update_cache_older_than_a_day_is_unknown() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000_000);
        let ago = |secs: u64| now - Duration::from_secs(secs);
        assert_eq!(
            pick_update_state([(ago(3600), (1, 2)), (ago(60), (0, 0))], now),
            Some((0, 0))
        );
        assert_eq!(
            pick_update_state([(ago(24 * 3600), (3, 0))], now),
            Some((3, 0))
        );
        assert_eq!(pick_update_state([(ago(24 * 3600 + 1), (3, 0))], now), None);
        assert_eq!(
            pick_update_state([(ago(21 * 24 * 3600), (0, 0))], now),
            None
        );
        assert_eq!(
            pick_update_state(
                [(ago(40 * 24 * 3600), (9, 9)), (ago(30 * 24 * 3600), (0, 0))],
                now
            ),
            None
        );
        assert_eq!(
            pick_update_state([(now + Duration::from_secs(5), (0, 0))], now),
            None
        );
        assert_eq!(pick_update_state([], now), None);
    }

    #[test]
    fn only_available_tools_are_probed() {
        assert_eq!(probes(&FakeEnv::default()), vec![Probe::Files]);
        let mut env = full();
        env.bins
            .extend(["nmcli", "rfkill", "wpctl", "system76-power"]);
        let p = probes(&env);
        for want in [
            Probe::Files,
            Probe::Wifi,
            Probe::Radios,
            Probe::Profile,
            Probe::Volume,
            Probe::Mic,
        ] {
            assert!(p.contains(&want), "{want:?}");
        }
        env.wifi_hw = false;
        env.bt_hw = false;
        let p = probes(&env);
        assert!(!p.contains(&Probe::Wifi) && !p.contains(&Probe::Radios));
    }

    #[test]
    fn probe_commands_are_plain_argv() {
        let mut env = full();
        env.bins.extend(["nmcli", "system76-power"]);
        assert_eq!(
            Probe::Wifi.command(&env),
            Some(cmd(&["nmcli", "radio", "wifi"]))
        );
        assert_eq!(
            Probe::Profile.command(&env),
            Some(cmd(&["system76-power", "profile"]))
        );
        assert_eq!(Probe::Files.command(&env), None);
        let mut no_nm = full();
        no_nm.bins.remove("nmcli");
        let st = Probe::Radios.parse(&no_nm, "wlan blocked\nbluetooth unblocked\n");
        assert_eq!(st.wifi, Some(false));
        assert_eq!(st.bluetooth, Some(true));
        let st = Probe::Radios.parse(&env, "wlan blocked\n");
        assert_eq!(st.wifi, None, "nmcli is authoritative when present");
    }

    #[test]
    fn cancelling_a_probe_kills_and_reaps_its_child() {
        // Fake slow tool: writes its PID then sleeps 30 s.
        let dir = std::env::temp_dir().join(format!("menu-probe-cancel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pidfile = dir.join("pid");
        let argv = cmd(&[
            "sh",
            "-c",
            &format!("echo $$ > {}; exec sleep 30", pidfile.display()),
        ]);
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            flag.store(true, Ordering::Relaxed);
        });
        let t = Instant::now();
        let out = run_capture_cancellable(&argv, Duration::from_secs(20), &cancel);
        canceller.join().unwrap();
        assert_eq!(out, None);
        assert!(
            t.elapsed() < Duration::from_secs(3),
            "returned without waiting 20 s"
        );
        let pid = std::fs::read_to_string(&pidfile).unwrap();
        let pid = pid.trim();
        // Killed AND waited for: no more /proc/<pid> (not even a zombie).
        assert!(
            !std::path::Path::new(&format!("/proc/{pid}")).exists(),
            "child {pid} stayed orphaned"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let done = AtomicBool::new(true);
        assert_eq!(
            run_capture_cancellable(&cmd(&["sleep", "30"]), Duration::from_secs(20), &done),
            None
        );
    }

    #[test]
    fn run_capture_returns_output_and_kills_slow_children() {
        let ok = run_capture(&cmd(&["echo", "hi"]), Duration::from_secs(2));
        assert_eq!(ok.as_deref(), Some("hi\n"));
        let t = Instant::now();
        let slow = run_capture(&cmd(&["sleep", "5"]), Duration::from_millis(80));
        assert_eq!(slow, None);
        assert!(t.elapsed() < Duration::from_secs(2));
        assert_eq!(run_capture(&cmd(&["false"]), Duration::from_secs(1)), None);
        assert_eq!(run_capture(&[], Duration::from_secs(1)), None);
        assert_eq!(
            run_capture(&cmd(&["/nonexistent/bin"]), Duration::from_secs(1)),
            None
        );
    }
}
