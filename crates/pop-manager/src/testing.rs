use crate::footprint::{Proc, ProcTable};
use crate::init::Init;
use crate::runner::{Cmd, Runner};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;

#[derive(Default)]
pub struct RecordingInit {
    state: RefCell<InitState>,
}

#[derive(Default)]
struct InitState {
    enabled: BTreeSet<String>,
    active: BTreeSet<String>,
    calls: Vec<String>,
    fail: BTreeSet<String>,
}

impl RecordingInit {
    pub fn new() -> RecordingInit {
        RecordingInit::default()
    }

    pub fn with_running(self, unit: &str) -> RecordingInit {
        {
            let mut s = self.state.borrow_mut();
            s.enabled.insert(unit.to_string());
            s.active.insert(unit.to_string());
        }
        self
    }

    pub fn with_failing(self, unit: &str) -> RecordingInit {
        self.state.borrow_mut().fail.insert(unit.to_string());
        self
    }

    pub fn calls(&self) -> Vec<String> {
        self.state.borrow().calls.clone()
    }

    fn record(&self, op: &str, unit: Option<&str>) -> Result<(), String> {
        let mut s = self.state.borrow_mut();
        let label = match unit {
            Some(u) => format!("{op} {u}"),
            None => op.to_string(),
        };
        s.calls.push(label);
        match unit {
            Some(u) if s.fail.contains(u) => Err(format!("simulated failure for {u}")),
            _ => Ok(()),
        }
    }
}

impl Init for RecordingInit {
    fn is_enabled(&self, unit: &str) -> bool {
        self.state.borrow().enabled.contains(unit)
    }

    fn is_active(&self, unit: &str) -> bool {
        self.state.borrow().active.contains(unit)
    }

    fn disable_now(&self, unit: &str) -> Result<(), String> {
        self.record("disable-now", Some(unit))?;
        let mut s = self.state.borrow_mut();
        s.enabled.remove(unit);
        s.active.remove(unit);
        Ok(())
    }

    fn enable_now(&self, unit: &str) -> Result<(), String> {
        self.record("enable-now", Some(unit))?;
        let mut s = self.state.borrow_mut();
        s.enabled.insert(unit.to_string());
        s.active.insert(unit.to_string());
        Ok(())
    }

    fn restart(&self, unit: &str) -> Result<(), String> {
        self.record("restart", Some(unit))
    }

    fn daemon_reload(&self) -> Result<(), String> {
        self.record("daemon-reload", None)
    }
}

#[derive(Default)]
pub struct RecordingRunner {
    pub ran: RefCell<Vec<Cmd>>,
    pub exit_code: i32,
    pub output: Vec<String>,
}

impl Runner for RecordingRunner {
    fn run(&self, cmd: &Cmd, on_line: &mut dyn FnMut(&str)) -> io::Result<i32> {
        self.ran.borrow_mut().push(cmd.clone());
        for l in &self.output {
            on_line(l);
        }
        Ok(self.exit_code)
    }
}

pub struct NoProcs;

impl ProcTable for NoProcs {
    fn all(&self) -> Vec<Proc> {
        Vec::new()
    }

    fn alive(&self, _: u32) -> bool {
        false
    }

    fn protected(&self) -> Vec<u32> {
        Vec::new()
    }
}
