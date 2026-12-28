# Android Platform Adapter Location

Per [ADR-0001](ADR/0001-platform-ownership-separation.md) and the strict platform-ownership separation policy, **zero Android platform code lives in `DLDesktop`.**

All Android host integration — `AndroidEglPresenter`, `AHardwareBuffer`, Android `EGLImage`, `EGL_ANDROID_native_fence_sync`, `ahb-bridge.sock`, Kotlin Activity/Service, `ANativeWindow`, `AChoreographer`, input bridge, and APK/AAB packaging — lives exclusively in the sibling `DroidLinux` repository under `crates/dl-platform-android/`, `crates/android-jni/`, `android/`, and `scripts/`.
