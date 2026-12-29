#!/bin/sh
# Install the pinned native Maglev release for the current user.
set -eu

fail() {
    printf 'Maglev installation failed. %s\n' "$*" >&2
    exit 1
}

select_release() {
    version=v0.1.0-rc.1
    os=$(uname -s)
    cpu=$(uname -m)
    # A shell running under Rosetta reports x86_64 on Apple silicon.
    if [ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || :)" = 1 ]; then
        cpu=arm64
    fi
    case "$os/$cpu" in
        Darwin/arm64|Darwin/aarch64)
            platform=darwin-arm64
            expected=11f46c4b1c0622b755d1103cb77ca8bfabe86c76a19fffac5102a89c9b7b9fd8 ;;
        Darwin/x86_64|Darwin/amd64)
            platform=darwin-x64
            expected=6ee87489b935ee5fbb41691f2320a95b7b677f4fc8d1079c46bc44cb63b28226 ;;
        Linux/arm64|Linux/aarch64)
            platform=linux-arm64-musl
            expected=c41a3aa2ef1e9f283c595282b527c316775b885b8a9ae8af7d1e1172f70745e4 ;;
        Linux/x86_64|Linux/amd64)
            platform=linux-x64-musl
            expected=67f22b352ad38edf9e69a0188ed4b4136166f1bd9091d830eeef535bdf6f6982 ;;
        *) fail "Unsupported platform $os/$cpu. Use Linux or macOS on x64 or ARM64." ;;
    esac
    url="https://github.com/Kaos599/mgl-engine/releases/download/$version/maglev-$platform"
}

choose_directory() {
    case $HOME in
        /*) home=$(cd -P "$HOME" && pwd -P) || fail 'Cannot access your home directory.' ;;
        *) fail 'HOME must be an absolute path.' ;;
    esac
    [ "$home" != / ] || fail 'Choose a personal home directory.'
    # Never install into a virtual environment or a package manager's bin.
    relative=.local/bin
    rest=$PATH:
    while [ -n "$rest" ]; do
        entry=${rest%%:*}
        rest=${rest#*:}
        case "${entry%/}" in
            "$HOME/.local/bin") break ;;
            "$HOME/bin")
                if [ ! -L "$HOME/bin" ] && { [ ! -e "$HOME/bin" ] || [ -w "$HOME/bin" ]; }; then
                    relative=bin
                    break
                fi ;;
        esac
    done
    dir="$HOME/$relative"
    if [ "$relative" = .local/bin ] && [ -L "$HOME/.local" ]; then
        fail 'Cannot safely install through a ~/.local symlink.'
    fi
    [ ! -L "$dir" ] || fail "Cannot safely install through a symlink at $dir."
    mkdir -p "$dir" || fail "Cannot create $dir."
    [ -w "$dir" ] && [ -x "$dir" ] || fail "Cannot write to $dir."
}

check_binary() {
    if command -v sha256sum >/dev/null 2>&1; then
        digest=$(sha256sum < "$1") || fail 'Could not calculate SHA-256.'
    elif command -v shasum >/dev/null 2>&1; then
        digest=$(shasum -a 256 < "$1") || fail 'Could not calculate SHA-256.'
    else
        fail 'Install sha256sum or shasum and try again.'
    fi
    [ "${digest%% *}" = "$expected" ]
}

install_maglev() {
    umask 077
    [ -n "${HOME:-}" ] || fail 'Set HOME to your home directory.'
    select_release
    choose_directory
    target="$dir/maglev"
    if [ -L "$target" ] || [ -e "$target" ]; then
        if [ ! -L "$target" ] && [ -f "$target" ] && [ -x "$target" ] && check_binary "$target"; then
            printf 'Maglev %s is already installed at %s\n' "$version" "$target"
        else
            fail "Refusing to replace $target. Check the existing file and move it aside before retrying."
        fi
    else
        command -v curl >/dev/null 2>&1 || fail 'Install curl and try again.'
        stage=$(mktemp -d "$dir/.maglev.XXXXXXXX") || fail "Cannot stage the download in $dir."
        trap 'rm -f "$stage/maglev"; rmdir "$stage"' EXIT
        trap 'exit 1' HUP INT TERM
        printf 'Downloading Maglev %s for %s\n' "$version" "$platform"
        curl -q -fsSL --proto '=https' --proto-redir '=https' --retry 2 \
            -o "$stage/maglev" "$url" || fail "Could not download $url."
        check_binary "$stage/maglev" || fail 'SHA-256 mismatch. Download discarded.'
        chmod 755 "$stage/maglev"
        # Publish a complete file without replacing a concurrent installation.
        ln "$stage/maglev" "$dir/" || fail "Could not install $target without overwriting a file."
        printf 'Installed Maglev %s at %s\n' "$version" "$target"
    fi
    if [ "$(command -v maglev || :)" != "$target" ]; then
        printf 'Run Maglev directly with\n  "$HOME/%s/maglev"\n' "$relative"
        printf 'Or add it to PATH for this terminal with\n  export PATH="$HOME/%s:$PATH"\n' "$relative"
    fi
    printf 'Run maglev to open the terminal interface.\n'
}

# Keep the invocation last so an interrupted pipeline cannot run a partial installer.
install_maglev
