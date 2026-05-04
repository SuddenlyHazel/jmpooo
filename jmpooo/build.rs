use std::{env, fs, path::PathBuf};

use iroh::SecretKey;

const HOST_SECRET_PATH: &str = "../jmpooo_host/.secret";

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let secret_path = manifest_dir.join(HOST_SECRET_PATH);

    println!("cargo:rerun-if-changed={}", secret_path.display());

    let secret_key = load_or_create_secret(&secret_path);
    println!("cargo:rustc-env=JMPOOO_HOST_ID={}", secret_key.public());
}

fn load_or_create_secret(path: &PathBuf) -> SecretKey {
    if path.exists() {
        let secret = fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        return parse_secret(secret.trim());
    }

    let secret_key = SecretKey::generate();
    fs::write(path, format!("{}\n", encode_hex(&secret_key.to_bytes())))
        .unwrap_or_else(|error| panic!("failed to create {}: {error}", path.display()));
    secret_key
}

fn parse_secret(secret: &str) -> SecretKey {
    let bytes = decode_hex_32(secret);
    SecretKey::from_bytes(&bytes)
}

fn encode_hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push(hex_digit(byte >> 4));
        out.push(hex_digit(byte & 0x0f));
    }
    out
}

fn decode_hex_32(value: &str) -> [u8; 32] {
    if value.len() != 64 {
        panic!(".secret must contain exactly 64 lowercase hex characters");
    }

    let mut out = [0_u8; 32];
    for (index, chunk) in value.as_bytes().chunks_exact(2).enumerate() {
        out[index] = (hex_value(chunk[0]) << 4) | hex_value(chunk[1]);
    }
    out
}

fn hex_digit(value: u8) -> char {
    match value {
        0..=9 => (b'0' + value) as char,
        10..=15 => (b'a' + value - 10) as char,
        _ => unreachable!("hex digit is always in range"),
    }
}

fn hex_value(value: u8) -> u8 {
    match value {
        b'0'..=b'9' => value - b'0',
        b'a'..=b'f' => value - b'a' + 10,
        _ => panic!(".secret contains a non-lowercase-hex character"),
    }
}
