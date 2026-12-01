use crate::footprint::UnitSnapshot;
use crate::paths::Paths;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn stamp(secs: u64) -> String {
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let rest = secs % 86_400;
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

pub(crate) fn copy_if_exists(from: &Path, to: &Path) -> Result<bool, String> {
    if !from.is_file() {
        return Ok(false);
    }
    fs::copy(from, to)
        .map(|_| true)
        .map_err(|e| format!("backup of {}: {e}", from.display()))
}

const README: &str = "\
Backup made by \"cosmic-pop-manager migrate\" before the v1 -> v2 switch.

  shortcuts-custom   ~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom
  plugins_wings      ~/.config/cosmic/com.system76.CosmicPanel.Panel/v1/plugins_wings
  services-v1.txt    systemd --user units of v1 and their state at the time

Rolling back:
  1. put the two configuration files back in place (cp);
  2. reinstall the tool's v1: bash <repo>/apps/<tool>/install.sh
     (the repository is in ~/pop-tools/repo);
  3. re-enable the listed units: systemctl --user enable --now <unit>;
  4. remove v2 if needed: cosmic-pop-manager remove <tool> --v2.
Tool settings (~/.config/<tool>) were never touched.
";

pub fn new_dir(paths: &Paths, now_secs: u64) -> Result<PathBuf, String> {
    let base = paths.backups();
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&base)
        .map_err(|e| format!("{}: {e}", base.display()))?;
    let name = stamp(now_secs);
    let mut dir = base.join(&name);
    let mut n = 1;
    loop {
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                dir = base.join(format!("{name}-{n}"));
                n += 1;
            }
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Ok(dir)
}

pub fn create(
    paths: &Paths,
    tools: &[String],
    units: &[UnitSnapshot],
    now_secs: u64,
) -> Result<PathBuf, String> {
    let dir = new_dir(paths, now_secs)?;
    copy_if_exists(&paths.shortcuts_file(), &dir.join("shortcuts-custom"))?;
    copy_if_exists(&paths.panel_file(), &dir.join("plugins_wings"))?;
    let mut services = format!("# tools: {}\n", tools.join(" "));
    for u in units {
        services += &format!(
            "{} enabled={} active={}\n",
            u.name,
            if u.enabled { "yes" } else { "no" },
            if u.active { "yes" } else { "no" }
        );
    }
    fs::write(dir.join("services-v1.txt"), services)
        .and_then(|()| fs::write(dir.join("README.txt"), README))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_are_utc_calendar_dates() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(951_782_400), "20000229-000000");
        assert_eq!(stamp(1_792_000_000 + 3_661), stamp(1_792_003_661));
        assert_eq!(stamp(1_700_000_000), "20231114-221320");
    }

    #[test]
    fn backup_copies_configs_and_never_overwrites_a_previous_one() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        fs::create_dir_all(paths.shortcuts_file().parent().unwrap()).unwrap();
        fs::write(paths.shortcuts_file(), "{S}").unwrap();
        let units = [UnitSnapshot {
            name: "a.service".into(),
            enabled: true,
            active: false,
        }];
        let a = create(&paths, &["a".into()], &units, 1_700_000_000).unwrap();
        let b = create(&paths, &["a".into()], &units, 1_700_000_000).unwrap();
        assert_ne!(a, b);
        assert_eq!(
            fs::read_to_string(a.join("shortcuts-custom")).unwrap(),
            "{S}"
        );
        assert!(
            !a.join("plugins_wings").exists(),
            "file missing: nothing copied"
        );
        let s = fs::read_to_string(a.join("services-v1.txt")).unwrap();
        assert!(s.contains("a.service enabled=yes active=no"));
        assert!(a.join("README.txt").is_file());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&a).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}
