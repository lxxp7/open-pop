//! Quick actions that **stay in the menu**: toggles (Wi-Fi, Bluetooth,
//! airplane mode, Do Not Disturb), power profile, volume, mic, brightness.
//!
//! Each action reduces to a pure [`Plan`]: shell-free `argv`s (each built from
//! constants, never free text) or writing a boolean to a cosmic-config file.
//! The plan is tested without running anything; [`execute`] runs it in a worker
//! thread, with a maximum delay.

use std::path::PathBuf;
use std::time::Duration;

use super::state::{profile_tool, run_capture, Probe, Profile, ProfileTool, Status};
use super::tree::{cmd, dnd_file, Cmd, Env};

pub const STEP: u32 = 5;

const BRIGHTNESS_FLOOR: u32 = 1;

const RUN_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quick {
    Wifi,
    Bluetooth,
    Airplane,
    Dnd,
    Profile(Profile),
    Volume(i8),
    Mute,
    MicMute,
    Brightness(i8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Run(Vec<Cmd>),
    Write { path: PathBuf, value: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    NeedState,
    Unavailable,
}

impl Quick {
    pub fn probe(self) -> Option<Probe> {
        match self {
            Quick::Wifi => Some(Probe::Wifi),
            Quick::Bluetooth | Quick::Airplane => Some(Probe::Radios),
            Quick::Dnd => Some(Probe::Files),
            Quick::Profile(_) => Some(Probe::Profile),
            Quick::Volume(_) | Quick::Mute => Some(Probe::Volume),
            Quick::MicMute => Some(Probe::Mic),
            Quick::Brightness(_) => Some(Probe::Brightness),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Quick::Wifi => "Wi-Fi",
            Quick::Bluetooth => "Bluetooth",
            Quick::Airplane => "Airplane mode",
            Quick::Dnd => "Do not disturb",
            Quick::Profile(_) => "Power profile",
            Quick::Volume(_) | Quick::Mute => "Volume",
            Quick::MicMute => "Microphone",
            Quick::Brightness(_) => "Brightness",
        }
    }

    pub fn state_text(self, st: &Status) -> Option<String> {
        let on_off = |v: Option<bool>| v.map(|b| String::from(if b { "On" } else { "Off" }));
        match self {
            Quick::Wifi => on_off(st.wifi),
            Quick::Bluetooth => on_off(st.bluetooth),
            Quick::Airplane => on_off(st.airplane),
            Quick::Dnd => on_off(st.dnd),
            Quick::Profile(p) => (st.profile == Some(p)).then(|| String::from("Active")),
            Quick::Volume(_) => st.volume.map(|v| format!("{} %", v.percent)),
            Quick::Mute => st
                .volume
                .map(|v| String::from(if v.muted { "Muted" } else { "Sound on" })),
            Quick::MicMute => st
                .mic_muted
                .map(|m| String::from(if m { "Mic muted" } else { "Mic on" })),
            Quick::Brightness(_) => st.brightness.map(|b| format!("{b} %")),
        }
    }

    pub fn feedback(self, st: &Status) -> String {
        match self.state_text(st) {
            Some(s) => format!("{}: {s}", String::from(self.label())),
            // Profile: a known but different value is not "unknown".
            None if matches!(self, Quick::Profile(_)) && st.profile.is_some() => {
                String::from(self.label())
            }
            // Cannot re-read: confirm nothing, guess nothing.
            None => format!("{}: ?", String::from(self.label())),
        }
    }

    /// Reads to redo after the action. Radios are linked: toggling one can
    /// change airplane mode and Wi-Fi.
    pub fn refresh_probes(self) -> Vec<Probe> {
        match self {
            Quick::Wifi | Quick::Bluetooth | Quick::Airplane => {
                vec![Probe::Wifi, Probe::Radios]
            }
            other => other.probe().into_iter().collect(),
        }
    }
}

/// Relative step argument: `5%+` or `5%-`.
fn step_arg(dir: i8) -> String {
    format!("{STEP}%{}", if dir >= 0 { '+' } else { '-' })
}

pub fn plan(q: Quick, st: &Status, env: &dyn Env) -> Result<Plan, PlanError> {
    let onoff = |on: bool| if on { "on" } else { "off" };
    let block = |on: bool| if on { "unblock" } else { "block" };
    match q {
        Quick::Wifi => {
            let want = !st.wifi.ok_or(PlanError::NeedState)?;
            if env.has_bin("nmcli") {
                Ok(Plan::Run(vec![cmd(&[
                    "nmcli",
                    "radio",
                    "wifi",
                    onoff(want),
                ])]))
            } else if env.has_bin("rfkill") {
                Ok(Plan::Run(vec![cmd(&["rfkill", block(want), "wifi"])]))
            } else {
                Err(PlanError::Unavailable)
            }
        }
        Quick::Bluetooth => {
            let want = !st.bluetooth.ok_or(PlanError::NeedState)?;
            if !env.has_bin("rfkill") {
                return Err(PlanError::Unavailable);
            }
            Ok(Plan::Run(vec![cmd(&["rfkill", block(want), "bluetooth"])]))
        }
        Quick::Airplane => {
            let airplane = st.airplane.ok_or(PlanError::NeedState)?;
            if !env.has_bin("rfkill") {
                return Err(PlanError::Unavailable);
            }
            Ok(Plan::Run(vec![cmd(&[
                "rfkill",
                if airplane { "unblock" } else { "block" },
                "all",
            ])]))
        }
        Quick::Dnd => Ok(Plan::Write {
            path: dnd_file(),
            value: !st.dnd.ok_or(PlanError::NeedState)?,
        }),
        Quick::Profile(p) => {
            let tool = profile_tool(env).ok_or(PlanError::Unavailable)?;
            let argv = match tool {
                ProfileTool::System76 => cmd(&["system76-power", "profile", p.system76_name()]),
                ProfileTool::Ppd => cmd(&["powerprofilesctl", "set", p.ppd_name()]),
            };
            Ok(Plan::Run(vec![argv]))
        }
        Quick::Volume(dir) => {
            if !env.has_bin("wpctl") {
                return Err(PlanError::Unavailable);
            }
            let delta = step_arg(dir);
            // `-l 1.0`: never above 100 %.
            Ok(Plan::Run(vec![vec![
                "wpctl".into(),
                "set-volume".into(),
                "-l".into(),
                "1.0".into(),
                "@DEFAULT_AUDIO_SINK@".into(),
                delta,
            ]]))
        }
        Quick::Mute | Quick::MicMute => {
            if !env.has_bin("wpctl") {
                return Err(PlanError::Unavailable);
            }
            let node = if q == Quick::Mute {
                "@DEFAULT_AUDIO_SINK@"
            } else {
                "@DEFAULT_AUDIO_SOURCE@"
            };
            Ok(Plan::Run(vec![cmd(&["wpctl", "set-mute", node, "toggle"])]))
        }
        Quick::Brightness(dir) => {
            if !env.has_bin("brightnessctl") {
                return Err(PlanError::Unavailable);
            }
            let delta = step_arg(dir);
            // `--min-value=1`: floor at 1 (raw value), never a screen turned off by a
            // repeated `5%-`.
            Ok(Plan::Run(vec![vec![
                "brightnessctl".into(),
                format!("--min-value={BRIGHTNESS_FLOOR}"),
                "set".into(),
                delta,
            ]]))
        }
    }
}

pub fn execute(plan: &Plan) -> Result<(), String> {
    match plan {
        Plan::Run(cmds) => {
            for argv in cmds {
                if run_capture(argv, RUN_TIMEOUT).is_none() {
                    return Err(format!("{}: failed", argv.join(" ")));
                }
            }
            Ok(())
        }
        Plan::Write { path, value } => {
            common::config::save_atomic(path, value).map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::Volume;
    use super::super::tree::testenv::{full, FakeEnv};
    use super::*;

    fn env() -> FakeEnv {
        let mut e = full();
        e.bins.extend([
            "nmcli",
            "rfkill",
            "wpctl",
            "system76-power",
            "brightnessctl",
        ]);
        e
    }

    fn run(plan: Result<Plan, PlanError>) -> Vec<Cmd> {
        match plan.unwrap() {
            Plan::Run(c) => c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn wifi_toggle_inverts_the_known_state() {
        let on = Status {
            wifi: Some(true),
            ..Status::default()
        };
        assert_eq!(
            run(plan(Quick::Wifi, &on, &env())),
            vec![cmd(&["nmcli", "radio", "wifi", "off"])]
        );
        let off = Status {
            wifi: Some(false),
            ..Status::default()
        };
        assert_eq!(
            run(plan(Quick::Wifi, &off, &env())),
            vec![cmd(&["nmcli", "radio", "wifi", "on"])]
        );
        let mut no_nm = env();
        no_nm.bins.remove("nmcli");
        assert_eq!(
            run(plan(Quick::Wifi, &on, &no_nm)),
            vec![cmd(&["rfkill", "block", "wifi"])]
        );
    }

    #[test]
    fn unknown_state_is_never_guessed() {
        let st = Status::default();
        for q in [Quick::Wifi, Quick::Bluetooth, Quick::Airplane, Quick::Dnd] {
            assert_eq!(plan(q, &st, &env()), Err(PlanError::NeedState), "{q:?}");
        }
        assert!(plan(Quick::Mute, &st, &env()).is_ok());
        assert!(plan(Quick::Volume(1), &st, &env()).is_ok());
    }

    #[test]
    fn missing_tools_make_the_action_unavailable() {
        let bare = FakeEnv::default();
        let st = Status {
            wifi: Some(true),
            bluetooth: Some(true),
            airplane: Some(false),
            ..Status::default()
        };
        for q in [
            Quick::Wifi,
            Quick::Bluetooth,
            Quick::Airplane,
            Quick::Volume(1),
            Quick::Mute,
            Quick::MicMute,
            Quick::Brightness(-1),
            Quick::Profile(Profile::Balanced),
        ] {
            assert_eq!(plan(q, &st, &bare), Err(PlanError::Unavailable), "{q:?}");
        }
    }

    #[test]
    fn airplane_mode_blocks_or_unblocks_everything() {
        let flying = Status {
            airplane: Some(true),
            ..Status::default()
        };
        assert_eq!(
            run(plan(Quick::Airplane, &flying, &env())),
            vec![cmd(&["rfkill", "unblock", "all"])]
        );
        let grounded = Status {
            airplane: Some(false),
            ..Status::default()
        };
        assert_eq!(
            run(plan(Quick::Airplane, &grounded, &env())),
            vec![cmd(&["rfkill", "block", "all"])]
        );
    }

    #[test]
    fn dnd_writes_the_inverse_boolean_to_the_cosmic_file() {
        let st = Status {
            dnd: Some(true),
            ..Status::default()
        };
        assert_eq!(
            plan(Quick::Dnd, &st, &env()),
            Ok(Plan::Write {
                path: dnd_file(),
                value: false
            })
        );
        assert!(dnd_file().ends_with("com.system76.CosmicNotifications/v1/do_not_disturb"));
    }

    #[test]
    fn power_profiles_use_the_right_tool_and_literal_names() {
        let st = Status::default();
        assert_eq!(
            run(plan(Quick::Profile(Profile::Battery), &st, &env())),
            vec![cmd(&["system76-power", "profile", "battery"])]
        );
        let mut ppd = FakeEnv::default();
        ppd.bins.insert("powerprofilesctl");
        assert_eq!(
            run(plan(Quick::Profile(Profile::Battery), &st, &ppd)),
            vec![cmd(&["powerprofilesctl", "set", "power-saver"])]
        );
        assert_eq!(
            run(plan(Quick::Profile(Profile::Performance), &st, &ppd)),
            vec![cmd(&["powerprofilesctl", "set", "performance"])]
        );
    }

    #[test]
    fn volume_is_capped_and_steps_are_fixed() {
        let st = Status::default();
        assert_eq!(
            run(plan(Quick::Volume(1), &st, &env())),
            vec![cmd(&[
                "wpctl",
                "set-volume",
                "-l",
                "1.0",
                "@DEFAULT_AUDIO_SINK@",
                "5%+"
            ])]
        );
        assert_eq!(
            run(plan(Quick::Volume(-1), &st, &env()))[0].last().unwrap(),
            "5%-"
        );
        assert_eq!(
            run(plan(Quick::MicMute, &st, &env())),
            vec![cmd(&[
                "wpctl",
                "set-mute",
                "@DEFAULT_AUDIO_SOURCE@",
                "toggle"
            ])]
        );
        assert_eq!(
            run(plan(Quick::Brightness(1), &st, &env())),
            vec![cmd(&["brightnessctl", "--min-value=1", "set", "5%+"])]
        );
        assert_eq!(
            run(plan(Quick::Brightness(-1), &st, &env())),
            vec![cmd(&["brightnessctl", "--min-value=1", "set", "5%-"])]
        );
    }

    #[test]
    fn state_text_and_feedback_read_the_status() {
        let st = Status {
            wifi: Some(false),
            volume: Some(Volume {
                percent: 42,
                muted: true,
            }),
            profile: Some(Profile::Balanced),
            ..Status::default()
        };
        assert_eq!(Quick::Wifi.state_text(&st).as_deref(), Some("Off"));
        assert_eq!(Quick::Bluetooth.state_text(&st), None, "unknown");
        assert_eq!(Quick::Volume(1).state_text(&st).as_deref(), Some("42 %"));
        assert_eq!(Quick::Mute.state_text(&st).as_deref(), Some("Muted"));
        assert_eq!(
            Quick::Profile(Profile::Balanced).state_text(&st).as_deref(),
            Some("Active")
        );
        assert_eq!(Quick::Profile(Profile::Battery).state_text(&st), None);
        assert_eq!(Quick::Wifi.feedback(&st), "Wi-Fi: Off");
        assert_eq!(
            Quick::Bluetooth.feedback(&st),
            "Bluetooth: ?",
            "unknown: never wrongly confirmed"
        );
        assert_eq!(
            Quick::Profile(Profile::Battery).feedback(&st),
            "Power profile"
        );
        assert_eq!(
            Quick::Profile(Profile::Battery).feedback(&Status::default()),
            "Power profile: ?"
        );
    }

    #[test]
    fn execute_runs_commands_and_reports_failure() {
        assert!(execute(&Plan::Run(vec![cmd(&["true"])])).is_ok());
        assert!(execute(&Plan::Run(vec![cmd(&["false"])])).is_err());
        assert!(execute(&Plan::Run(vec![cmd(&["true"]), cmd(&["false"])])).is_err());
    }
}
