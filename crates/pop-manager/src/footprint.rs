use crate::init::Init;
use crate::manifest::{Manifest, Tool};
use crate::paths::Paths;
use crate::plan::{nested_prefixes, owns_desktop};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub argv: Vec<String>,
}

impl Proc {
    pub fn describe(&self) -> String {
        self.argv.join(" ")
    }
}

pub trait ProcTable {
    fn all(&self) -> Vec<Proc>;
    fn alive(&self, pid: u32) -> bool;
    /// Processes never to stop: ours and its ancestors (the interface
    /// or the Python relay that started us).
    fn protected(&self) -> Vec<u32>;
}

pub struct ProcFs;

fn ppid_of(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // "pid (name) state ppid ...": the name may contain spaces and ")".
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(1)?.parse().ok()
}

impl ProcTable for ProcFs {
    fn all(&self) -> Vec<Proc> {
        let Ok(dir) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        dir.flatten()
            .filter_map(|e| {
                let pid: u32 = e.file_name().to_str()?.parse().ok()?;
                let raw = fs::read(e.path().join("cmdline")).ok()?;
                let argv: Vec<String> = raw
                    .split(|b| *b == 0)
                    .filter(|a| !a.is_empty())
                    .map(|a| String::from_utf8_lossy(a).into_owned())
                    .collect();
                (!argv.is_empty()).then_some(Proc { pid, argv })
            })
            .collect()
    }

    fn alive(&self, pid: u32) -> bool {
        // A zombie (terminated, not yet reaped) is no longer alive.
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| {
                let after = s[s.rfind(')')? + 1..].trim_start().to_string();
                Some(!after.starts_with('Z'))
            })
            .unwrap_or(false)
    }

    fn protected(&self) -> Vec<u32> {
        let mut out = vec![std::process::id()];
        let mut cur = std::process::id();
        while let Some(p) = ppid_of(cur) {
            if p <= 1 || out.contains(&p) {
                break;
            }
            out.push(p);
            cur = p;
        }
        out
    }
}

/// Files of the v1 of a tool whose install directory is **shared**
/// with something else (the v1 directory of pop-manager also holds the repo clone
/// and the backups): only these names are removed, never the directory.
fn selective_files(tool: &Tool) -> Option<&'static [&'static str]> {
    (tool.key == "pop-manager").then_some(&[
        "main.py",
        "manager.py",
        "manifest.json",
        "__pycache__",
    ])
}

pub fn v1_panel_id(tool: &Tool) -> Option<String> {
    tool.v1
        .as_ref()
        .map(|l| format!("{}.PanelButton", l.desktop_prefix))
}

pub fn v2_panel_id(tool: &Tool) -> Option<String> {
    tool.v2
        .as_ref()
        .map(|p| format!("{}.PanelButton", p.desktop_prefix))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitSnapshot {
    pub name: String,
    pub enabled: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Footprint {
    pub dir: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    pub desktops: Vec<PathBuf>,
    pub units: Vec<UnitSnapshot>,
    pub panel: bool,
    pub procs: Vec<Proc>,
}

impl Footprint {
    pub fn present(&self) -> bool {
        self.dir.is_some()
            || !self.files.is_empty()
            || !self.desktops.is_empty()
            || !self.units.is_empty()
            || self.panel
            || !self.procs.is_empty()
    }

    pub fn describe(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(d) = &self.dir {
            out.push(format!("directory {}", d.display()));
        }
        out.extend(self.files.iter().map(|f| format!("file {}", f.display())));
        out.extend(
            self.desktops
                .iter()
                .map(|f| format!("launcher {}", f.display())),
        );
        out.extend(self.units.iter().map(|u| format!("unit {}", u.name)));
        if self.panel {
            out.push("top bar button (Python version)".to_string());
        }
        out.extend(
            self.procs
                .iter()
                .map(|p| format!("processus {} ({})", p.pid, p.describe())),
        );
        out
    }
}

/// A process argument that designates the `root` installation: the directory
/// itself or a path below it (exact path comparison, never a free
/// pattern: `cosmic-app-organizer` does not match `cosmic-app-organizer-rs`).
fn arg_under(arg: &str, root: &Path) -> bool {
    Path::new(arg).starts_with(root) && Path::new(arg).is_absolute()
}

pub fn scan(
    paths: &Paths,
    manifest: &Manifest,
    tool: &Tool,
    init: &dyn Init,
    procs: &dyn ProcTable,
) -> Footprint {
    let Some(v1) = &tool.v1 else {
        return Footprint::default();
    };
    let root = paths.share().join(&v1.install_dir);
    let selective = selective_files(tool);
    let mut fp = Footprint::default();
    match selective {
        None => fp.dir = fs::symlink_metadata(&root).is_ok().then(|| root.clone()),
        Some(names) => {
            fp.files = names
                .iter()
                .map(|n| root.join(n))
                .filter(|p| fs::symlink_metadata(p).is_ok())
                .collect();
        }
    }
    let apps = paths.applications();
    let nested = nested_prefixes(manifest, &v1.desktop_prefix);
    let mut names: Vec<String> = fs::read_dir(&apps)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| owns_desktop(n, &v1.desktop_prefix, &nested))
        .collect();
    names.sort();
    fp.desktops = names.into_iter().map(|n| apps.join(n)).collect();
    fp.units = v1
        .services
        .iter()
        .filter(|u| paths.unit_dir().join(u).is_file())
        .map(|u| UnitSnapshot {
            name: u.clone(),
            enabled: init.is_enabled(u),
            active: init.is_active(u),
        })
        .collect();
    fp.panel =
        v1_panel_id(tool).is_some_and(|id| common::panel::is_present(&paths.panel_file(), &id));
    let protected = procs.protected();
    fp.procs = procs
        .all()
        .into_iter()
        .filter(|p| !protected.contains(&p.pid))
        .filter(|p| match selective {
            None => p.argv.iter().any(|a| arg_under(a, &root)),
            Some(names) => p
                .argv
                .iter()
                .any(|a| names.iter().any(|n| Path::new(a) == root.join(n))),
        })
        .collect();
    fp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::RecordingInit;

    const M: &str = r#"{"tools":[
      {"key":"a","name":"A","dir":"a","install_dir":"ia","desktop_prefix":"p.a","services":["a.service"],
       "rust":{"key":"a-rs","crate":"crates/a","bin":"a-bin","bin_env":"A_BIN","install_dir":"ia-rs",
               "desktop_prefix":"p.a.rs","services":["a-rs.service"],"conflicts":{"services":["a.service"]}}},
      {"key":"pop-manager","name":"P","dir":"pm","install_dir":"pop-manager","desktop_prefix":"p.pm","services":[],
       "rust":{"key":"pm-rs","crate":"crates/pm","bin":"pm-bin","bin_env":"PM_BIN","install_dir":"pop-manager-rs",
               "desktop_prefix":"p.pm.rs","services":[],"conflicts":{"services":[]}}}
    ]}"#;

    struct Fake(Vec<Proc>);
    impl ProcTable for Fake {
        fn all(&self) -> Vec<Proc> {
            self.0.clone()
        }
        fn alive(&self, _: u32) -> bool {
            true
        }
        fn protected(&self) -> Vec<u32> {
            vec![7]
        }
    }

    fn proc(pid: u32, argv: &[&str]) -> Proc {
        Proc {
            pid,
            argv: argv.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn empty_machine_has_no_footprint() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let m = Manifest::parse(M).unwrap();
        let fp = scan(
            &paths,
            &m,
            &m.tools[0],
            &RecordingInit::new(),
            &Fake(vec![]),
        );
        assert!(!fp.present());
    }

    #[test]
    fn finds_dir_launchers_units_button_and_exact_path_processes() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let m = Manifest::parse(M).unwrap();
        let share = paths.share();
        fs::create_dir_all(share.join("ia")).unwrap();
        fs::create_dir_all(share.join("ia-rs")).unwrap();
        fs::create_dir_all(paths.applications()).unwrap();
        fs::create_dir_all(paths.unit_dir()).unwrap();
        for f in [
            "p.a.desktop",
            "p.a.PanelButton.desktop",
            "p.a.rs.desktop",
            "other.desktop",
        ] {
            fs::write(paths.applications().join(f), "").unwrap();
        }
        fs::write(paths.unit_dir().join("a.service"), "").unwrap();
        fs::create_dir_all(paths.panel_file().parent().unwrap()).unwrap();
        fs::write(
            paths.panel_file(),
            "[\n    \"p.a.PanelButton\",\n    \"p.a.rs.PanelButton\",\n]",
        )
        .unwrap();
        let ia = share.join("ia").display().to_string();
        let ia_rs = share.join("ia-rs").display().to_string();
        let table = Fake(vec![
            proc(10, &["python3", &format!("{ia}/main.py")]),
            proc(11, &[&format!("{ia_rs}/a-bin")]),
            proc(12, &["sleep", "9"]),
            proc(7, &["python3", &format!("{ia}/main.py")]),
            proc(13, &["python3", &format!("{ia}x/main.py")]),
        ]);
        let init = RecordingInit::new().with_running("a.service");
        let fp = scan(&paths, &m, &m.tools[0], &init, &table);
        assert_eq!(fp.dir, Some(share.join("ia")));
        let names: Vec<_> = fp
            .desktops
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["p.a.PanelButton.desktop", "p.a.desktop"]);
        assert_eq!(fp.units.len(), 1);
        assert!(fp.units[0].enabled && fp.units[0].active);
        assert!(fp.panel);
        assert_eq!(fp.procs.iter().map(|p| p.pid).collect::<Vec<_>>(), [10]);
        assert!(fp.present());
    }

    #[test]
    fn shared_directory_is_never_listed_only_the_v1_files() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let m = Manifest::parse(M).unwrap();
        let dir = paths.share().join("pop-manager");
        fs::create_dir_all(dir.join("repo")).unwrap();
        fs::create_dir_all(dir.join("backups")).unwrap();
        let tool = &m.tools[1];
        let fp = scan(&paths, &m, tool, &RecordingInit::new(), &Fake(vec![]));
        assert!(!fp.present(), "{fp:?}");
        fs::write(dir.join("main.py"), "").unwrap();
        fs::write(dir.join("manager.py"), "").unwrap();
        let table = Fake(vec![
            proc(20, &["python3", &dir.join("main.py").display().to_string()]),
            proc(
                21,
                &["bash", &dir.join("repo/install.sh").display().to_string()],
            ),
        ]);
        let fp = scan(&paths, &m, tool, &RecordingInit::new(), &table);
        assert_eq!(fp.dir, None);
        assert_eq!(fp.files.len(), 2);
        assert_eq!(fp.procs.iter().map(|p| p.pid).collect::<Vec<_>>(), [20]);
    }

    #[test]
    fn real_proc_table_sees_us_and_protects_our_ancestors() {
        let me = std::process::id();
        assert!(ProcFs.all().iter().any(|p| p.pid == me));
        assert!(ProcFs.alive(me));
        assert!(!ProcFs.alive(u32::MAX - 1));
        assert!(ProcFs.protected().contains(&me));
    }
}
