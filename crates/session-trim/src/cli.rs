//! Command-line subcommands, bundled in the binary.
//!
//! ```text
//! cosmic-resources status              state + memory of each component
//! cosmic-resources disable NAME...     neutralize (effective at the next session)
//! cosmic-resources enable  NAME...     restore
//! cosmic-resources apply               neutralize now, without restarting
//! ```

use crate::catalog::TRIMMABLE;
use crate::measure::{human, pss_of};
use crate::shim;

fn is_trimmable(name: &str) -> bool {
    TRIMMABLE.iter().any(|(n, _, _)| *n == name)
}

fn status() -> i32 {
    println!(
        "{:<24} {:<12} {:<10} what you lose",
        "component", "state", "memory"
    );
    for (name, _, cost) in TRIMMABLE {
        let state = if shim::is_shimmed(name) {
            "neutralized"
        } else {
            "actif"
        };
        let mem = human(pss_of(name)); // "—" if 0
        println!("{name:<24} {state:<12} {mem:<10} {cost}");
    }
    0
}

fn disable(names: &[String]) -> i32 {
    let mut rc = 0;
    for name in names {
        if !is_trimmable(name) {
            eprintln!("! {name} cannot be neutralized (essential or unknown)");
            rc = 1;
            continue;
        }
        match shim::set_shim(name, true) {
            Ok(()) => println!("  ✓ {name} neutralized"),
            Err(e) => {
                eprintln!("! {name} : {e}");
                rc = 1;
            }
        }
    }
    println!("Effective at the next login, or \"cosmic-resources apply\".");
    rc
}

fn enable(names: &[String]) -> i32 {
    let mut rc = 0;
    for name in names {
        if shim::is_shimmed(name) {
            match shim::set_shim(name, false) {
                Ok(()) => println!("  ✓ {name} restored"),
                Err(e) => {
                    eprintln!("! {name} : {e}");
                    rc = 1;
                }
            }
        } else {
            println!("  {name} was not neutralized");
        }
    }
    rc
}

fn apply() -> i32 {
    let names: Vec<&str> = TRIMMABLE
        .iter()
        .map(|(n, _, _)| *n)
        .filter(|n| shim::is_shimmed(n))
        .collect();
    if names.is_empty() {
        println!("  nothing to do");
        return 0;
    }
    let count = shim::apply_now(&names);
    println!("  ✓ {count} process(es) restarted in inert form");
    0
}

/// CLI entry point. `None` if `args` does not start with a known
/// subcommand (the window must then open).
pub fn dispatch(args: &[String]) -> Option<i32> {
    match args.first().map(String::as_str)? {
        "status" => Some(status()),
        "disable" => Some(disable(&args[1..])),
        "enable" => Some(enable(&args[1..])),
        "apply" => Some(apply()),
        _ => None,
    }
}
