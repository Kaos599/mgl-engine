# Host integration and portability

## Desktop

Keep one worker per private local state directory. Start it before constructing the transfer list and subscribe on the same engine handle. Refresh the list on lag, resume from sleep, external control or worker restart. Dispatch blocking state calls on a background thread for UI applications. Apply network observations and schedules before releasing persisted work. On exit cancel the worker token and await it before destroying the Tokio runtime.

HTTP writes its stage on the destination volume. Use an application-owned directory with private ACLs on Windows. File identity uses volume and file index there. Removable volumes and shares need their own tests. Windows uses no-replace moves and positional I/O, but cannot take over Android directory descriptors. Private root permissions, case-insensitive aliases, hard links and reparse points need a filesystem-specific deployment review. Keep concurrent independent clients out of each other's destinations.

## Android

Build from the workspace root with cargo-ndk, the Android NDK and the matching Rust target. Repeat for armv7-linux-androideabi and x86_64-linux-android.

```sh
rustup target add aarch64-linux-android
cargo ndk --target aarch64-linux-android --platform 24 build --locked -p mgl-engine
```

The library target is an rlib. This checks the Rust and native dependency build. An Android application must supply a cdylib, JNI boundary and service. The engine does not provide Maglev's existing Kotlin ABI. A consuming Android workspace should check out the same reviewed MGL commit and repeat its root override to avoid an additional JNI verifier requirement.

```toml
[patch.crates-io]
rustls-platform-verifier = { path = "mgl-engine/vendor/rustls-platform-verifier" }
```

Cargo ignores patches from transitive manifests. Review the consumer's actual lockfile. Maglev v1.8 pins the parking_lot 0.12 line because 32-bit ARM on older Android can terminate on a newer futex syscall. The MGL workspace resolves parking_lot_core 0.9.12. Fresh desktop resolution can also pull 0.10 through unrelated transitive crates. Keep the audited Android resolution and exercise API 24–29 ARMv7 hardware before accepting a lockfile change. Test HTTPS startup on kernels lacking getrandom, 16 KiB page devices and non-UTF-8 storage errors.

Use app-private paths and pass opaque job IDs to Kotlin. Keep SAF URIs, staged delivery, MediaStore, notification permissions, keystore policy and foreground-service lifetime in the host. Treat a verified local file and delivery to a document provider as separate transactions. Apply VPN, metering and low-power restrictions before network startup. Test force-stop and process death during both transfer and delivery. Import from a copy of a Maglev profile only with a separately reviewed converter. Pointing MGL at a live Maglev profile is unsupported.

## Windows ARM64 and Apple mobile platforms

Rust lists both `aarch64-pc-windows-msvc` and `aarch64-apple-ios`. Target availability alone gives no assurance of a working build. Validate the ARM64 MSVC C toolchain, Windows SDK and native TLS assembly on a Windows runner. Test sparse files, long paths and final-name conflicts on an ARM64 device. For iOS use an Apple runner with the iPhoneOS SDK. Check each native archive, entitlements, background suspension and the impact of iOS restrictions on local discovery and sustained peer connections. A general Tokio worker cannot assume continuous execution after the app is suspended.

## C and Swift binding investigation

Keep foreign calling conventions in a separate crate. A C ABI should use opaque handles and explicit retain/release, copy request buffers before crossing async boundaries, and contain unwinding at every export. Keep error codes and event discriminants versioned independently of Rust layouts. Poll events or marshal callbacks onto a host-owned queue. A close operation must signal cancellation, drain callbacks and join workers before freeing state. Test ownership, reentrancy and cancellation from another thread with a C harness.

Swift can wrap that ABI through a module map or generated UniFFI bindings. Package a static library for each Apple architecture into an XCFramework, translate events into AsyncStream, and cancel the native subscription on termination. Validate memory ownership on a real device and simulator before committing to either ABI. No foreign binding is shipped in this revision.

## Android qualification

`bash scripts/android_build.sh <target>` on Linux x86-64 links the CLI for API 24 and checks the ELF header, loader and dynamic dependencies. Set ANDROID_NDK_ROOT to the installed NDK and install cargo-ndk and the Rust target first. The default build excludes the Maglev socket-routing adapter. Opt in to `android-boost` when supplying Android network handles. Without this feature the registry remains off on Android even if a caller supplies a handle.

After the x86-64 build, run `python3 scripts/android_runtime.py` with adb pointed at a disposable API 34 emulator. The lab executes the HTTP, torrent and queue suites, forwards one local HTTP port and tests separate CLI processes, an exclusive lock, pause, restart and checksum verification. It uses a temporary directory under /data/local/tmp. The adb shell user and emulator cannot establish app sandbox, hardware or older API compatibility.

The [platform matrix](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882) passed all desktop, Android and exploratory jobs. The [Android x86-64 job](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882/job/162532370574) ran seven HTTP, eleven queue and seven torrent cases plus a separate CLI recovery scenario. Both ARM builds linked without executing.

The exploratory CI job cross-links an ARM64 CLI using the Windows runner and cross-builds the Rust library for iOS using an Apple runner. A successful compile does not exercise device behavior, signing or an app lifecycle.

The registry version of librqbit-dualstack-sockets 0.7.0 selects a Linux socket method on iOS. The [Apple interface patch](../../vendor/librqbit-dualstack-sockets/MGL_PATCH.md) uses the interface index on Apple platforms. To consume the torrent feature on iOS, add this override in the consuming root manifest and verify the selected version with Cargo.

```toml
[patch.crates-io]
librqbit-dualstack-sockets = { path = "mgl-engine/vendor/librqbit-dualstack-sockets" }
```
