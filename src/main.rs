//! The rex-annotate command.

use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(rex_annotate::cli::main())
}
