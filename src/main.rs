// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! SigmaOS-apt-transport-https — parse and validate `https://` APT URIs.
//!
//! `apt-transport-https <uri>` prints the parsed components; exits
//! non-zero for non-https or malformed URIs.

use std::process::ExitCode;

use apt_transport_https::HttpsMethod;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!("usage: apt-transport-https <https-uri>");
        return ExitCode::from(2);
    }
    let uri = match args.first() {
        Some(u) if args.len() == 1 => u,
        _ => {
            eprintln!("usage: apt-transport-https <https-uri>");
            return ExitCode::from(2);
        }
    };
    match HttpsMethod::parse(uri) {
        Ok(u) => {
            println!("scheme: https");
            println!("host: {}", u.host);
            println!("port: {}", u.port);
            println!("path: {}", u.path);
            if let Some(ui) = &u.userinfo {
                println!("userinfo: {ui}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("apt-transport-https: {e}");
            ExitCode::FAILURE
        }
    }
}
