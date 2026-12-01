//! Tracks the active media player via MPRIS (session D-Bus).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use zbus::zvariant::OwnedValue;

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2",
    gen_async = false,
    gen_blocking = true
)]
trait Mpris2Player {
    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedValue>>;
    #[zbus(property)]
    fn position(&self) -> zbus::Result<i64>;
}

#[derive(Clone, Default)]
pub struct PlayerState {
    pub status: String,
    pub artist: String,
    pub title: String,
    pub art_url: String,
    pub length: f64,
    pub position: f64,
}

impl PlayerState {
    pub fn playing(&self) -> bool {
        self.status.eq_ignore_ascii_case("playing")
    }
    pub fn has_track(&self) -> bool {
        !self.title.trim().is_empty() || !self.artist.trim().is_empty()
    }
}

pub struct Mpris {
    state: Mutex<PlayerState>,
    life: Mutex<Life>,
    running: AtomicU64,
}

#[derive(Default)]
struct Life {
    refs: u32,
    gen: u64,
}

impl Mpris {
    pub fn new() -> Arc<Self> {
        Arc::new(Mpris {
            state: Mutex::new(PlayerState::default()),
            life: Mutex::new(Life::default()),
            running: AtomicU64::new(0),
        })
    }

    pub fn snapshot(&self) -> PlayerState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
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
                .name("cw-mpris".into())
                .spawn(move || me.run(gen))
                .ok();
        }
    }

    pub fn release(self: &Arc<Self>) {
        let mut life = self.life.lock().unwrap_or_else(|e| e.into_inner());
        life.refs = life.refs.saturating_sub(1);
        if life.refs == 0 {
            self.running.store(0, Ordering::SeqCst);
        }
    }

    fn run(self: Arc<Self>, gen: u64) {
        while self.running.load(Ordering::SeqCst) == gen {
            if let Err(()) = self.poll_once(gen) {
                if let Ok(mut s) = self.state.lock() {
                    *s = PlayerState::default();
                }
            }
            for _ in 0..10 {
                if self.running.load(Ordering::SeqCst) != gen {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    fn poll_once(&self, gen: u64) -> Result<(), ()> {
        let conn = zbus::blocking::Connection::session().map_err(|_| ())?;
        let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).map_err(|_| ())?;

        loop {
            if self.running.load(Ordering::SeqCst) != gen {
                return Ok(());
            }
            let names = dbus.list_names().map_err(|_| ())?;
            let players: Vec<String> = names
                .into_iter()
                .map(|n| n.to_string())
                .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
                .collect();
            if players.is_empty() {
                if let Ok(mut s) = self.state.lock() {
                    *s = PlayerState::default();
                }
                return Ok(());
            }

            let mut chosen: Option<(Mpris2PlayerProxy, String)> = None;
            for name in &players {
                let Ok(proxy) = Mpris2PlayerProxy::builder(&conn)
                    .destination(name.clone())
                    .and_then(|b| b.build())
                else {
                    continue;
                };
                let status = proxy.playback_status().unwrap_or_default();
                let is_playing = status.eq_ignore_ascii_case("playing");
                if is_playing {
                    chosen = Some((proxy, status));
                    break;
                }
                if chosen.is_none() {
                    chosen = Some((proxy, status));
                }
            }
            let Some((proxy, status)) = chosen else {
                return Ok(());
            };

            let meta = proxy.metadata().unwrap_or_default();
            let (artist, title, art_url, length) = parse_metadata(&meta);

            for _ in 0..5 {
                if self.running.load(Ordering::SeqCst) != gen {
                    return Ok(());
                }
                let position = proxy.position().unwrap_or(0).max(0) as f64 / 1e6;
                if let Ok(mut s) = self.state.lock() {
                    s.status = status.clone();
                    s.artist = artist.clone();
                    s.title = title.clone();
                    s.art_url = art_url.clone();
                    s.length = length;
                    s.position = position;
                }
                std::thread::sleep(Duration::from_millis(1000));
                if proxy.playback_status().is_err() {
                    break;
                }
            }
        }
    }
}

fn parse_metadata(meta: &HashMap<String, OwnedValue>) -> (String, String, String, f64) {
    let title = meta
        .get("xesam:title")
        .and_then(as_string)
        .unwrap_or_default();
    let art_url = meta
        .get("mpris:artUrl")
        .and_then(as_string)
        .unwrap_or_default();
    let artist = meta
        .get("xesam:artist")
        .map(as_string_list)
        .filter(|s| !s.is_empty())
        .or_else(|| meta.get("xesam:albumArtist").map(as_string_list))
        .unwrap_or_default();
    let length = meta
        .get("mpris:length")
        .and_then(as_i64)
        .map(|us| us.max(0) as f64 / 1e6)
        .unwrap_or(0.0);
    (artist, title, art_url, length)
}

fn as_string(v: &OwnedValue) -> Option<String> {
    <&str>::try_from(v).ok().map(|s| s.to_string())
}

fn as_i64(v: &OwnedValue) -> Option<i64> {
    i64::try_from(v)
        .ok()
        .or_else(|| u64::try_from(v).ok().map(|u| u as i64))
        .or_else(|| i32::try_from(v).ok().map(|i| i as i64))
}

fn as_string_list(v: &OwnedValue) -> String {
    if let Ok(list) = Vec::<String>::try_from(v.try_clone().unwrap_or_else(|_| empty_owned())) {
        return list.join(", ");
    }
    as_string(v).unwrap_or_default()
}

fn empty_owned() -> OwnedValue {
    OwnedValue::try_from(zbus::zvariant::Value::from("")).unwrap_or_else(|_| OwnedValue::from(0u8))
}
