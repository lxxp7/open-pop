//! Atomic JSON config load/save. No schema is fixed here: each tool describes its own with `serde`
//! and stays tolerant (unknown keys ignored, missing key => default).
//!
//! Writes go to `<file>.<pid>.<n>.tmp`, `fsync`, then `rename`: a concurrent reader sees the old or
//! the new file, never a truncated one.

use serde::de::DeserializeOwned;
use serde::Serialize;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Reads and deserializes `path`; returns `T::default()` on **any** error.
///
/// Unknown keys in the file are ignored and missing keys take
/// their `#[serde(default)]` value, provided `T` is annotated that way.
pub fn load_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => T::default(),
    }
}

pub fn load<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let bytes = std::fs::read(path)?;
    serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Reads `path` as a free `serde_json::Value`, or `Value::Null` on error.
pub fn load_value(path: &Path) -> serde_json::Value {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        Err(_) => serde_json::Value::Null,
    }
}

/// Reads `idle_quit_minutes` from a config object (0 if missing / wrongly typed).
pub fn idle_quit_minutes(cfg: &serde_json::Map<String, serde_json::Value>) -> u32 {
    cfg.get("idle_quit_minutes")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0)
        .min(u64::from(u32::MAX)) as u32
}

/// Sets `idle_quit_minutes` in a config object, keeping the other keys.
pub fn set_idle_quit_minutes(cfg: &mut serde_json::Map<String, serde_json::Value>, minutes: u32) {
    cfg.insert(
        "idle_quit_minutes".to_string(),
        serde_json::Value::from(u64::from(minutes)),
    );
}

fn tmp_path(path: &Path) -> io::Result<PathBuf> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "config path without a file name",
        )
    })?;
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut tmp = name.to_os_string();
    tmp.push(format!(".{}.{}.tmp", std::process::id(), n));
    Ok(path.with_file_name(tmp))
}

/// Serializes `value` as indented JSON (2 spaces, non-ASCII kept, no trailing newline) and writes it
/// **atomically** to `path`.
///
/// The parent directory is created if needed.
pub fn save_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_vec_pretty(value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let tmp = tmp_path(path)?;
    // Scoped block: the file is closed (hence flushed) before the rename.
    let write_result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&json)?;
        f.sync_all()
    })();
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::{Map, Value};

    fn obj(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn idle_quit_minutes_absent_is_zero() {
        assert_eq!(idle_quit_minutes(&Map::new()), 0);
    }

    #[test]
    fn idle_quit_minutes_integer() {
        assert_eq!(idle_quit_minutes(&obj(r#"{"idle_quit_minutes": 5}"#)), 5);
    }

    #[test]
    fn idle_quit_minutes_mistyped_is_zero() {
        assert_eq!(idle_quit_minutes(&obj(r#"{"idle_quit_minutes": "x"}"#)), 0);
        assert_eq!(idle_quit_minutes(&obj(r#"{"idle_quit_minutes": -3}"#)), 0);
    }

    #[test]
    fn set_idle_quit_minutes_keeps_other_keys() {
        let mut cfg = obj(r#"{"idle_quit_minutes": 5, "other": true}"#);
        set_idle_quit_minutes(&mut cfg, 10);
        assert_eq!(cfg.get("other"), Some(&Value::Bool(true)));
        assert_eq!(idle_quit_minutes(&cfg), 10);
    }

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Demo {
        #[serde(default)]
        a: i32,
        #[serde(default)]
        b: String,
    }
    impl Default for Demo {
        fn default() -> Self {
            Demo {
                a: 42,
                b: "x".into(),
            }
        }
    }

    #[test]
    fn roundtrip_atomic_leaves_no_tmp() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        let v = Demo {
            a: 1,
            b: "hé".into(),
        };
        save_atomic(&p, &v).unwrap();
        let back: Demo = load(&p).unwrap();
        assert_eq!(v, back);

        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["config.json".to_string()]);
    }

    #[test]
    fn missing_file_is_default() {
        let dir = tempfile::tempdir().unwrap();
        let d: Demo = load_or_default(&dir.path().join("absent.json"));
        assert_eq!(d, Demo::default());
    }

    #[test]
    fn unknown_keys_ignored_missing_field_defaulted() {
        // `#[serde(default)]` on a field => default of the field's *type*
        // (`String::default()`), not the struct's `Default`. Tools that
        // want the "missing field => business default" tolerance
        // start from `T::default()` and merge via `load_value` (see
        // crates/tabletd/src/config.rs).
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("partial.json");
        std::fs::write(&p, br#"{"a": 7, "zzz": true}"#).unwrap();
        let d: Demo = load_or_default(&p);
        assert_eq!(
            d,
            Demo {
                a: 7,
                b: String::new()
            }
        );
    }

    #[test]
    fn pretty_format_matches_v1() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("format.json");
        save_atomic(
            &p,
            &Demo {
                a: 1,
                b: "é".into(),
            },
        )
        .unwrap();
        let txt = std::fs::read_to_string(&p).unwrap();
        assert_eq!(txt, "{\n  \"a\": 1,\n  \"b\": \"é\"\n}");
    }

    #[test]
    fn concurrent_saves_do_not_collide() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().to_path_buf();
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let p = base.join(format!("c{i}.json"));
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        save_atomic(
                            &p,
                            &Demo {
                                a: i,
                                b: "z".into(),
                            },
                        )
                        .unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let tmp_left = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!tmp_left);
    }
}
