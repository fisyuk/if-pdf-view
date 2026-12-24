//! What the tests of this crate share: a throw-away key of bytes written here, a description and
//! its signed text, put together by the design's own words and not by the crate's functions.

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use ed25519_dalek::{Signer as _, SigningKey};
use ifpdf_view_updates::{Asked, Description, Package, Program, System, signed};
use sha2::{Digest as _, Sha256};

/// The private half of the tests' key: nobody's real one.
pub const KEY: [u8; 32] = [7; 32];

/// The public half.
pub fn public(key: [u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(&key).verifying_key().to_bytes()
}

/// The program of the tests.
pub const ASKED: Asked<'static> = Asked {
    product: "ifpdf-view",
    channel: "testers",
    system: System::MacosUniversal,
    version: "0.1.0",
    number: 100,
    language: "en",
};

/// A description for [`ASKED`] of a package with the bytes `package`.
pub fn description(version: &str, number: u32, package: &[u8]) -> Description {
    Description {
        format: 1,
        product: "ifpdf-view".to_string(),
        channel: "testers".to_string(),
        system: "macos-universal".to_string(),
        version: version.to_string(),
        number,
        day: "2026-12-22".to_string(),
        needs: None,
        ostree: None,
        file: Package {
            path: format!("ifpdf-view/{version}-{number}/View.dmg"),
            size: package.len() as u64,
            sha256: Sha256::digest(package)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        },
        program: Program {
            size: 7,
            sha256: "0".repeat(64),
        },
        news: Vec::new(),
    }
}

/// The signed text of the bytes `description` by `key`.
pub fn sign(key: [u8; 32], description: &[u8]) -> Vec<u8> {
    sign_as(key, b"ifpdf-view update 1\n", description)
}

/// The same with another prefix before the signed bytes.
pub fn sign_as(key: [u8; 32], prefix: &[u8], description: &[u8]) -> Vec<u8> {
    let signature = SigningKey::from_bytes(&key).sign(&[prefix, description].concat());
    let digits: String = signature
        .to_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let head = format!("ifpdf-view-update 1 {digits}\n");
    [head.as_bytes(), description].concat()
}

/// The description as the program gets it: signed and read.
pub fn signed(description: &Description) -> signed::Signed {
    let text = sign(KEY, &serde_json::to_vec(description).unwrap());
    signed::read(&text, &[public(KEY)], &ASKED).unwrap()
}

/// A folder of one test, deleted at its end.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!(
            "ifpdf-view-updates-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
