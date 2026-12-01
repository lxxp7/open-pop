//! Debounce state machine.
//!
//! A `recv_timeout` loop on the channel fed by [`crate::sensor`]: no async runtime, fully blocked at rest.
//!
//! **On-screen keyboard**: the daemon only drives it when the opt-in key `osk_auto` is `true`
//! (absent => `false`, the daemon never touches the OSK).

use std::process::Child;
use tabletd::config::Config;
use tabletd::{osk, randr};

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const IDLE_WAIT: Duration = Duration::from_secs(3600);

#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// The D-Bus signal stream closed abnormally (`iio-sensor-proxy`
    /// restart, lost bus...). The caller must exit with failure so
    /// `Restart=on-failure` restarts the service.
    SensorLost,
}

struct Pending {
    orientation: String,
    transform: String,
    deadline: Instant,
}

pub struct Daemon {
    applied: Option<String>,
    pending: Option<Pending>,
    last_seen: String,
    osk: Option<Child>,
}

impl Daemon {
    fn new() -> Self {
        Daemon {
            applied: None,
            pending: None,
            last_seen: "undefined".to_string(),
            osk: None,
        }
    }

    /// Main loop. The first message received is the current orientation sent by
    /// [`crate::sensor::Sensor::watch`].
    ///
    /// Only returns via [`Stop::SensorLost`]: a deliberate stop (systemd SIGTERM) ends the process by
    /// signal, without passing here.
    pub fn run(rx: Receiver<String>) -> Stop {
        let mut d = Daemon::new();

        loop {
            let wait = match &d.pending {
                Some(p) => p.deadline.saturating_duration_since(Instant::now()),
                None => IDLE_WAIT,
            };
            match rx.recv_timeout(wait) {
                Ok(orientation) => {
                    d.last_seen = orientation.clone();
                    d.handle(orientation);
                }
                Err(RecvTimeoutError::Timeout) => d.commit(),
                Err(RecvTimeoutError::Disconnected) => {
                    eprintln!("[tabletd] flux capteur interrompu");
                    return Stop::SensorLost;
                }
            }
        }
    }

    /// Receives an orientation: arms (or re-arms) the debounce. Ignores `undefined`, rereads the config,
    /// looks up the transform; does nothing if it is empty or already applied; otherwise (re)arms the
    /// `settle_ms` timer.
    fn handle(&mut self, orientation: String) {
        if orientation.is_empty() || orientation == "undefined" {
            return;
        }
        let cfg = Config::load();
        let Some(transform) = cfg.transform_for(&orientation) else {
            return;
        };
        if self.applied.as_deref() == Some(transform) {
            return;
        }
        let transform = transform.to_string();
        self.pending = Some(Pending {
            orientation,
            transform,
            deadline: Instant::now() + Duration::from_millis(cfg.settle_ms),
        });
    }

    /// The candidate orientation stayed stable for `settle_ms`: rereads the config, honours `auto_rotate`,
    /// gives up if the orientation moved again, applies via `cosmic-randr`, updates `applied` only on success.
    fn commit(&mut self) {
        let Some(p) = self.pending.take() else {
            return;
        };
        let cfg = Config::load();
        if !cfg.auto_rotate {
            println!("[tabletd] {} ignored (rotation locked)", p.orientation);
            return;
        }
        if self.last_seen != p.orientation {
            // Moved again in the meantime: the next event will re-arm
            // the debounce.
            return;
        }
        match randr::apply_transform(&p.transform, &cfg) {
            Ok(msg) => {
                println!("[tabletd] {}: {msg}", p.orientation);
                self.applied = Some(p.transform.clone());
                // Hint for pop-osk (automatic appearance "in tablet mode").
                tabletd::mode::set_active(p.transform != "normal");
                self.sync_osk(&p.transform, &cfg);
            }
            Err(msg) => {
                eprintln!("[tabletd] failed ({}): {msg}", p.orientation);
            }
        }
    }

    /// Starts/closes the on-screen keyboard according to the applied orientation.
    ///
    /// Complete no-op if `osk_auto` is false or no keyboard is configured nor installed (`osk_command`
    /// empty and no `pop-osk`).
    fn sync_osk(&mut self, transform: &str, cfg: &Config) {
        if !cfg.osk_auto {
            return;
        }
        let cmd = osk::effective_command(&cfg.osk_command).unwrap_or_default();
        let cmd = cmd.as_str();
        let rotated = transform != "normal";

        if rotated {
            if cmd.is_empty() || self.osk_alive() {
                return;
            }
            match osk::spawn(cmd) {
                Ok(child) => {
                    println!("[tabletd] virtual keyboard started: {cmd}");
                    self.osk = Some(child);
                }
                Err(e) => eprintln!("[tabletd] clavier virtuel : {e}"),
            }
        } else if let Some(mut child) = self.osk.take() {
            let _ = child.kill();
            let _ = child.wait();
            println!("[tabletd] virtual keyboard closed");
        }
    }

    /// `true` if the OSK is still running. Side effect: *reaps* the process
    /// if it closed by itself (no zombie).
    fn osk_alive(&mut self) -> bool {
        match self.osk.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(Some(_)) => {
                    self.osk = None;
                    false
                }
                Ok(None) => true,
                Err(_) => {
                    self.osk = None;
                    false
                }
            },
            None => false,
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(mut child) = self.osk.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_returns_sensor_lost_when_channel_closes() {
        // Sender dropped immediately => `Disconnected` => `SensorLost`.
        // It is the only exit path of `run`; `main` turns it into an
        // `ExitCode::FAILURE` to trigger `Restart=on-failure`.
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        drop(tx);
        assert_eq!(Daemon::run(rx), Stop::SensorLost);
    }

    #[test]
    fn osk_untouched_without_opt_in() {
        // osk_command set, osk_auto absent (=> false).
        let cfg = Config {
            osk_command: "onboard".to_string(),
            ..Config::default()
        };
        assert!(!cfg.osk_auto);

        let mut d = Daemon::new();
        d.sync_osk("rotate90", &cfg); // rotated orientation
        assert!(
            d.osk.is_none(),
            "the daemon must not launch an OSK without osk_auto"
        );
        d.sync_osk("normal", &cfg);
        assert!(d.osk.is_none());
    }
}
