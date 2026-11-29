use std::env::VarError;
use std::process::ExitCode;

use trimail::{AUTHORITY, CLIENT_ID_ENV, ClientId, scope_param};

fn main() -> ExitCode {
    println!("TriMail {}", env!("CARGO_PKG_VERSION"));
    println!("Authority: {AUTHORITY}");
    println!("Scopes:    {}", scope_param());

    let raw = match std::env::var(CLIENT_ID_ENV) {
        Ok(value) => value,
        Err(VarError::NotPresent) => String::new(),
        Err(VarError::NotUnicode(_)) => {
            eprintln!("Client ID: {CLIENT_ID_ENV} contains non UTF-8 characters");
            return ExitCode::FAILURE;
        }
    };
    match ClientId::parse(&raw) {
        Ok(_) => {
            println!("Client ID: configured");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Client ID: {err}");
            eprintln!("See docs/setup/enregistrement-entra.md");
            ExitCode::FAILURE
        }
    }
}
