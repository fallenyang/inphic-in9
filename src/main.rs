//! `inphic-in9` — local-first Linux configuration tool (GUI + CLI) for the
//! Inphic IN9 gaming mouse (248a:5b2e wired / 248a:5b2f 2.4 GHz wireless).

mod cli;
mod config;
mod gui;
mod hid;
mod protocol;

use std::process::ExitCode;

use clap::Parser;

use cli::Cli;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let dry_run = cli.dry_run;
    let sensor = cli.sensor;
    let config_path = cli.effective_config_path();

    let result = match cli.command {
        // No subcommand: launch the native GUI.
        None => gui::run(config_path),
        Some(command) => {
            cli::run_command(command, dry_run, sensor, &config_path).map_err(|e| e.to_string())
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}
