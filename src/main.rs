use std::process::ExitCode;

use trimail::{AUTHORITY, CLIENT_ID_ENV, ClientId, scope_param};

fn main() -> ExitCode {
    println!("TriMail {}", env!("CARGO_PKG_VERSION"));
    println!("Authority: {AUTHORITY}");
    println!("Scopes:    {}", scope_param());

    let raw = std::env::var(CLIENT_ID_ENV).unwrap_or_default();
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
