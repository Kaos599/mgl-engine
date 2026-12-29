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
dir=target/$target/debug
"${ndk[@]}" build --locked -p mgl-cli --bin maglev --features mgl-engine/android-boost
cp "$dir/maglev" "$dir/mgl-boost"
"${ndk[@]}" build --locked -p mgl-cli --bin maglev
"$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf" \
    -h -l -d -W "$dir/maglev" | tee "$dir/elf.txt"
grep -Eq "Machine:.*$machine" "$dir/elf.txt"
grep -Eq 'Type:.*DYN' "$dir/elf.txt"
grep -Fq "/system/bin/$linker]" "$dir/elf.txt"
if grep -Eq 'NEEDED.*\[(libandroid|libc\+\+_shared)\.so\]' "$dir/elf.txt"; then
    echo "Unexpected platform adapter in standalone CLI" >&2
    exit 1
fi
if [[ $linker == linker64 ]]; then
    # Android requires 16 KiB-compatible alignment on recent 64-bit devices.
    python3 - "$dir/elf.txt" <<'PYTHON'
from pathlib import Path
import sys
loads = [int(line.split()[-1], 16) for line in Path(sys.argv[1]).read_text().splitlines()
         if line.lstrip().startswith("LOAD ")]
if not loads or any(a < 16384 or a & (a - 1) for a in loads):
    sys.exit(f"Invalid segment alignment: {loads}")
PYTHON
fi
if [[ $target == x86_64-linux-android ]]; then
    CARGO_TERM_COLOR=never "${ndk[@]}" test --locked -p mgl-http -p mgl-engine -p mgl-torrent \
        --test standalone --test queue --test loopback --no-run 2>&1 | tee "$dir/tests.log"
    python3 scripts/android_runtime.py --check-binaries
fi
