use pop_manager::cli;
use pop_manager::system::System;
use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (opts, cmd) = match cli::parse(&args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("cosmic-pop-manager: {}\n\n{}", e.0, cli::USAGE);
            return ExitCode::from(2);
        }
    };
    let system = match System::from_env() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cosmic-pop-manager: {e}");
            return ExitCode::from(1);
        }
    };
    let code = cli::run(
        &system.ctx(),
        &opts,
        &cmd,
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    );
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
