# ADR-0001: Strict Platform Ownership Separation Between DLDesktop and DroidLinux

- **Status:** Accepted
- **Date:** 2026-12-28

## Context

Earlier iterations placed Android-specific modules (`dmabuf_android.rs`, `renderer_android.rs`, `ahb-bridge.sock`, `build-libxkbcommon-android.sh`, `stage-android-dev-assets.sh`) and `/run/android-bridge` defaults directly inside `DLDesktop`. The Master Prompt's directory sketch also listed `crates/platform/dl-platform-android/` under `DLDesktop/`.

However, the authoritative **Platform Ownership and Packaging — Strict Separation** policy overrides any conflicting suggestion: `DLDesktop` must contain only Linux desktop and platform-independent shared code, with zero Android SDK/NDK/AHardwareBuffer/EGLImage/native-fence/Kotlin code or build dependencies.

## Decision

1. **`DLDesktop`** owns:
   - Platform-independent shared crates (`dl-core`, `dl-graphics`, `dl-ui`, `dl-kit`, `dl-ipc`, `dl-shell`).
   - Native Linux compositor, display/input adapters (`dl-compositor`, `dl-platform-linux`), `dl-session`, first-party apps, `sdk/`, `legal/`, and Linux distribution packaging (Debian primary).
   - Zero `target_os = "android"` runtime backends, zero `AHardwareBuffer`, zero `libandroid.so`, and zero hardcoded `/run/android-bridge` paths.
2. **`DroidLinux` (`../DL`)** owns:
   - `crates/dl-platform-android/` (migrated `dmabuf_android.rs`, `renderer_android.rs`, `ahb_bridge.rs`, implementing `dl_graphics::FramePresenter` and compositor auxiliary socket hooks).
   - Android scripts (`scripts/build-libxkbcommon-android.sh`, `scripts/stage-android-dev-assets.sh`).
   - Android lifecycle, Kotlin/JNI (`crates/android-jni`), `ANativeWindow`, `AChoreographer`, `AAudio`, `VA-API`, APK/AAB packaging.
3. **Dependency direction:** One-way only (`DroidLinux` → `DLDesktop`). Zero circular dependencies.

## Consequences

- `DLDesktop` builds cleanly on Debian ARM64 and x86_64 with zero Android SDK/NDK tooling.
- `DroidLinux` retains full Adreno 830 `AHardwareBuffer` + `EGL_ANDROID_native_fence_sync` zero-copy functionality by plugging into `dl-compositor`'s platform-neutral `FramePresenter` trait.
