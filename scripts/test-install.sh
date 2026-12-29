#!/bin/sh
# Offline installer checks. No network requests, writes to a real home or sudo.
set -eu

installer=$(dirname "$0")/../install.sh
work=$(mktemp -d "${TMPDIR:-/tmp}/maglev-install.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
mkdir "$work/tools" "$work/outside" "$work/outside/bin"
export work
export PATH="$work/tools:/usr/bin:/bin"
export HOME="$work/home with spaces"
export os=Linux cpu=x86_64 apple_arm=0
mkdir "$HOME"

cat > "$work/tools/uname" <<'SH'
#!/bin/sh
case "$1" in
    -s) echo "$os" ;;
    -m) echo "$cpu" ;;
    *) exit 2 ;;
esac
SH
cat > "$work/tools/sysctl" <<'SH'
#!/bin/sh
[ "$*" = '-n hw.optional.arm64' ] || exit 2
echo "$apple_arm"
SH
cat > "$work/tools/curl" <<'SH'
#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) out=$2; shift ;;
        https://*) url=$1 ;;
    esac
    shift
done
echo "$url" >> "$work/requests"
printf abc > "$out"
case "${response:-ok}" in
    fail) exit 22 ;;
    changed) printf x >> "$out" ;;
    race) printf occupied > "$HOME/bin/maglev" ;;
esac
SH
chmod +x "$work/tools/"*
test "$(command -v curl)" = "$work/tools/curl"

run() {
    # Exercise sh reading its script from a pipe, including all EXIT traps.
    cat "$1" | sh > "$work/output" 2>&1 || { cat "$work/output" >&2; return 1; }
}

reject() {
    if cat "$1" | sh > "$work/output" 2>&1; then
        echo "Expected failure for $2" >&2
        exit 1
    fi
    grep -F "$2" "$work/output" >/dev/null || { cat "$work/output" >&2; exit 1; }
}

clean() {
    test -z "$(find "$HOME" -name '.maglev.*' -print)"
}

# A real SHA-256 implementation checks the abc fixture. Substitute only the
# expected pin for the target under test, leaving all other pins untouched.
fixture() {
    sed "s/$1/ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad/" \
        "$installer" > "$work/test.sh"
}

platform() {
    os=$1 cpu=$2 apple_arm=$3
    fixture "$5"
    : > "$work/requests"
    run "$work/test.sh"
    test "$(cat "$work/requests")" = "https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/maglev-$4"
    test -x "$HOME/bin/maglev"
    test "$(cat "$HOME/bin/maglev")" = abc
    run "$work/test.sh"
    grep -F 'already installed' "$work/output" >/dev/null
    test "$(wc -l < "$work/requests")" -eq 1
    clean
    rm "$HOME/bin/maglev"
    echo "Passed $os $cpu -> $4"
}

# Skip active virtual environments, build tools and arbitrary writable bins.
mkdir -p "$HOME/.venv/bin" "$HOME/conda/envs/lab/bin" "$HOME/build/bin"
other_bins="$HOME/.venv/bin:$HOME/conda/envs/lab/bin:$HOME/build/bin:$work/outside/bin"
export PATH="$other_bins:$PATH"
linux_x64=67f22b352ad38edf9e69a0188ed4b4136166f1bd9091d830eeef535bdf6f6982
mac_arm=11f46c4b1c0622b755d1103cb77ca8bfabe86c76a19fffac5102a89c9b7b9fd8
fixture "$linux_x64"
run "$work/test.sh"
test -x "$HOME/.local/bin/maglev"
test ! -e "$HOME/.venv/bin/maglev"
test ! -e "$HOME/conda/envs/lab/bin/maglev"
test ! -e "$HOME/build/bin/maglev"
test ! -e "$work/outside/bin/maglev"
grep -F '"$HOME/.local/bin/maglev"' "$work/output" >/dev/null
grep -F 'export PATH="$HOME/.local/bin:$PATH"' "$work/output" >/dev/null
test ! -e "$HOME/.profile"
test ! -e "$HOME/.zshrc"
clean
rm "$HOME/.local/bin/maglev"
mkdir "$HOME/bin"
export PATH="$other_bins:$HOME/bin:$work/tools:/usr/bin:/bin"
platform Darwin arm64 1 darwin-arm64 "$mac_arm"
platform Darwin x86_64 1 darwin-arm64 "$mac_arm"
platform Darwin x86_64 0 darwin-x64 6ee87489b935ee5fbb41691f2320a95b7b677f4fc8d1079c46bc44cb63b28226
platform Linux aarch64 0 linux-arm64-musl c41a3aa2ef1e9f283c595282b527c316775b885b8a9ae8af7d1e1172f70745e4
platform Linux x86_64 0 linux-x64-musl "$linux_x64"

# Production pins reject the test body. Interrupted, modified and raced
# downloads must not publish incomplete data or replace an existing entry.
reject "$installer" 'SHA-256 mismatch'
export response=fail
reject "$work/test.sh" 'Could not download'
response=changed
reject "$work/test.sh" 'SHA-256 mismatch'
test ! -e "$HOME/bin/maglev"
response=race
reject "$work/test.sh" 'without overwriting'
test "$(cat "$HOME/bin/maglev")" = occupied
clean
: > "$work/requests"
chmod +x "$HOME/bin/maglev"
reject "$work/test.sh" 'Refusing to replace'
test "$(cat "$HOME/bin/maglev")" = occupied
rm "$HOME/bin/maglev"
ln -s "$work/outside/absent" "$HOME/bin/maglev"
reject "$work/test.sh" 'Refusing to replace'
test -L "$HOME/bin/maglev"
test ! -e "$work/outside/absent"
cpu=armv7l
reject "$installer" 'Unsupported platform'
test ! -s "$work/requests"
clean
echo 'Passed fallback PATH, checksums, failed download, race, collision, symlink and unsupported CPU'
