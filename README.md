# DevDisk Manager

Cross-platform portable development environment manager for macOS (Apple Silicon and Intel) and Windows 11.

## Status

- Version: 0.1.0
- Stage: Rust CLI core and local simulator
- Target hosts: macOS ARM64, macOS x86_64, Windows x86_64
- Physical SSD: pending user hardware validation; physical migration and eject operations must not be considered production-ready until tested on-device.

## Current commands

```bash
cargo check
cargo test
cargo run -- doctor
cargo run -- scan
cargo run -- scan-storage
cargo run -- scan-storage --json
cargo run -- plan /Volumes/DevDisk
cargo run -- plan /Volumes/DevDisk --json
cargo run -- simulate --root ./simulator
```

## Current capabilities

- Detect host OS, architecture, hostname, and OS version.
- Scan selected development CLI tools available on PATH, including Python/pip aliases and Xcode/database clients.
- Inventory selected project, AI-tool, SDK/cache, and application-support folders with byte/file totals and migration-safety classifications.
- Export the storage inventory as JSON with `scan-storage --json`.
- Generate a read-only migration plan with per-category space estimates using `plan [DISK_ROOT] [--json]`.
- Block unreadable sources and migration destinations nested inside source directories.
- Check conventional DevDisk mount candidates.
- Create a local simulator directory and marker manifest.

## Safety boundary

The current version does not format disks, move user files, modify system configuration, install software, or eject physical disks. The simulator only creates directories beneath the explicitly selected local path.

## Planned capabilities

1. Broader software discovery (GUI applications, package managers, SDKs).
2. Versioned environment manifests and host profiles.
3. Read-only migration planning, followed by verified copy and rollback.
4. Platform-specific safe-eject checks.
5. Tauri desktop UI after the Rust core stabilizes.

## Development

Rust stable is recommended. No third-party Rust dependencies are currently required.


## Continuous integration

GitHub Actions checks formatting, compilation, tests, and Clippy on Ubuntu, macOS, and Windows for pushes and pull requests.
