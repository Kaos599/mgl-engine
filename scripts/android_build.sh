#!/usr/bin/env bash
# Build with the selected NDK and check the actual dynamic executable.
set -euo pipefail
target=$1
case "$target" in
    armv7-linux-androideabi) machine=ARM; linker=linker ;;
    aarch64-linux-android) machine=AArch64; linker=linker64 ;;
    x86_64-linux-android) machine=X86-64; linker=linker64 ;;
    *) exit 2 ;;
esac
export ANDROID_NDK_HOME="${ANDROID_NDK_ROOT:?Set ANDROID_NDK_ROOT to the NDK installation}"
ndk=(cargo ndk -t "$target" --platform 24)
"${ndk[@]}" build --locked -p mgl-cli --bin mgl
dir=target/$target/debug
"$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf" \
    -h -l -d -W "$dir/mgl" | tee "$dir/elf.txt"
grep -Eq "Machine:.*$machine" "$dir/elf.txt"
grep -Eq 'Type:.*DYN' "$dir/elf.txt"
grep -Fq "/system/bin/$linker]" "$dir/elf.txt"
if grep -Eq 'NEEDED.*\[(libandroid|libc\+\+_shared)\.so\]' "$dir/elf.txt"; then
    echo "Unexpected platform adapter in standalone CLI" >&2
    exit 1
fi
if [[ $target == x86_64-linux-android ]]; then
    "${ndk[@]}" test --locked -p mgl-http -p mgl-engine -p mgl-torrent \
        --test standalone --test queue --test loopback --no-run --message-format=json > "$dir/tests.jsonl"
fi
"${ndk[@]}" build --locked -p mgl-engine --features android-boost
