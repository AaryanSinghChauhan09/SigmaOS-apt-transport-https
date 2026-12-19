// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use std::process::Command;

#[test]
fn cli_accepts_https_uri_and_prints_components() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_apt-transport-https");

    // Act
    let out = Command::new(bin)
        .arg("https://deb.sigmaos.invalid:8443/debian/trixie")
        .output()
        .expect("spawn");

    // Assert
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("scheme: https"), "stdout={stdout}");
    assert!(stdout.contains("port: 8443"), "stdout={stdout}");
}

#[test]
fn cli_rejects_plain_http_uri() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_apt-transport-https");

    // Act
    let out = Command::new(bin)
        .arg("http://deb.sigmaos.invalid/debian")
        .output()
        .expect("spawn");

    // Assert
    assert!(!out.status.success());
}
