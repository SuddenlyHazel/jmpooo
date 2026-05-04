# Agent Instructions

This crate only targets `wasm32-unknown-unknown` in the browser.

Do not introduce `#[cfg(...)]` feature gates for native or non-browser targets in this crate unless the user explicitly asks for multi-target support. Prefer straightforward browser-only code over fallback branches or dead native stubs.
