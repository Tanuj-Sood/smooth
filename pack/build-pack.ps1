# Build the one-install pack zip on Windows (MSVC, Rust >= 1.95 for WinRust).
# Smooth workspace builds with its pinned toolchain; WinRust builds separately.
$ErrorActionPreference = "Stop"
cargo build --release --locked -p smooth-shell -p smooth-winrust-pack
# In a WinRust checkout at the pinned commit:
#   cargo build --release --locked -p rust-explorer -p wiztree -p photoview -p rtaskmgr-win32 -p rs-du -p rust-settings
#   cargo build --release --locked --manifest-path plugins/rust-search/Cargo.toml
New-Item -ItemType Directory -Force pack-out/tools, pack-out/licences | Out-Null
Copy-Item target/release/smooth.exe pack-out/
Copy-Item target/release/smoothxwinrust-setup.exe pack-out/
Copy-Item pack/manifest.toml, pack/THIRD-PARTY.md pack-out/
Copy-Item LICENSE pack-out/licences/
# Copy WinRust exes into pack-out/tools and LICENSE-MIT as
# pack-out/licences/LICENSE-MIT-WinRust, then zip pack-out as
# smoothxwinrust-x64.zip with SHA256SUMS.
Write-Host "Pack staged in pack-out. Add WinRust tools, zip, publish hashes."
