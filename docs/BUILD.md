# Building DLDesktop

DLDesktop builds strictly as a native Linux desktop with **no Android SDK or NDK dependency**.

## Prerequisites (Debian 13 Trixie)

Install official upstream **Rustup** (`stable`, `aarch64-unknown-linux-gnu` / `x86_64-unknown-linux-gnu`) instead of Debian's older packaged `rustc`/`cargo`:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
rustup component add rustfmt clippy rust-analyzer
```

Install native development libraries:

```sh
sudo apt-get install -y build-essential pkg-config libssl-dev libxkbcommon-dev libwayland-dev \
    libegl1-mesa-dev libgles2-mesa-dev libdrm-dev libgbm-dev libinput-dev libseat-dev \
    libudev-dev libsystemd-dev libdbus-1-dev libfontconfig1-dev libfreetype-dev \
    dpkg-dev python3
```

## Workspace Check & Build

```sh
cargo check --workspace
cargo build --release --workspace
# Full bare-metal native Linux TTY backend (DRM/KMS + GBM + libinput + libseat + udev + XWayland)
cargo build --release -p dl-compositor --features native-linux
```

Headless / non-EGL protocol build (no `libEGL`/`libGLESv2` required):

```sh
cargo test --workspace --no-default-features
```

## Standalone Compositor CLI

```sh
cargo run -p dl-compositor -- --print-caps
cargo run -p dl-compositor -- --run-dir "$XDG_RUNTIME_DIR/dl" --width 1920 --height 1080 --refresh-hz 60
```

## Debian `.deb` Packages

Build native `glibc` ARM64 (or `--arch amd64` on x86_64) packages:

```sh
cargo build --release -p dl-session -p dl-files -p dl-terminal -p dl-settings -p dl-monitor -p dl-about
./packaging/debian/build-deb.sh --arch arm64 --bin-dir target/release
```

`build-deb.sh` verifies every binary with `readelf` and rejects any binary linked against Android Bionic (`libc.so`).

## Compliance & SBOM

```sh
./scripts/compliance-check.sh --sbom
```

Generates `target/sbom.cdx.json` (CycloneDX 1.5) from `Cargo.lock`, verifies zero Android leakage, clean-room branding, and presence of `legal/` and license files.
