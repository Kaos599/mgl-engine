# Installing Maglev

**For most people, use the [automatic installer](../README.md#install-maglev).** It picks the right executable for your machine. You only need one installation method.

[Use Bun or npm](#bun-or-npm) · [Download a ZIP](#standalone-downloads) · [Fix an error](#troubleshooting) · [Upgrade or remove](#upgrade-or-remove)

## Bun or npm

Choose **one** command. On macOS, Windows and Linux (including Debian), your package manager selects the x64 or Arm64 binary automatically.

**npm**

```sh
npm install -g @kaos599/maglev
```

**Bun**

```sh
bun add -g @kaos599/maglev
```

Run `maglev --version` to check the installation, then `maglev` to start. The [launcher](https://www.npmjs.com/package/@kaos599/maglev) needs Node.js on your PATH, even with Bun. Keep optional dependencies enabled.

Without Node.js, use the [standalone installer](../README.md#standalone-installer-without-nodejs) or [download a ZIP](#standalone-downloads).

## Standalone downloads

Choose one ZIP. Check **About This Mac** for Apple silicon or Intel. On Linux, run `uname -m`. On Windows, see **Settings → System → About → System type**.

| System | Arm64 (aarch64) | x64 (x86_64) |
| --- | --- | --- |
| macOS | [Apple Silicon](https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/maglev-darwin-arm64.zip) | [Intel](https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/maglev-darwin-x64.zip) |
| Linux | [Arm64](https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/maglev-linux-arm64-musl.zip) | [Intel or AMD](https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/maglev-linux-x64-musl.zip) |
| Windows | [Arm64](https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/maglev-win32-arm64.zip) | [Intel or AMD](https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/maglev-win32-x64.zip) |

1. Verify the ZIP against [SHA256SUMS](https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/SHA256SUMS). Use `shasum -a 256` on macOS, `sha256sum` on Linux or `Get-FileHash -Algorithm SHA256` in PowerShell followed by the ZIP path. The hash must match the line for that filename.
2. Extract the ZIP and open a terminal in the extracted folder. The `.tgz` inside is optional. It contains the npm/Bun package, license, notices and source.
3. On macOS or Linux run `chmod +x maglev && ./maglev`. On Windows run `.\maglev.exe`. Use that same path wherever the documentation shows `maglev`.

## Before you run it

Review the [Unix installer](../install.sh) or [Windows installer](../install.ps1). Both fetch an executable over HTTPS from a specific release, check its SHA-256 against a value in the installer and refuse to replace a different file. This detects damaged or unexpected files. These prerelease builds lack Apple notarization and Windows publisher signatures. Respect your system's security warnings. You can also [build from source](../README.md#build-from-source-and-try-the-cli).

Press **F2** to choose search providers before submitting a title. Press **F1** for help. Maglev stores settings and the queue in `.mgl` under the working directory. For one queue across terminals, set `export MGL_STATE_DIR="$HOME/.mgl"` in your Unix shell profile or `$env:MGL_STATE_DIR = Join-Path $HOME '.mgl'` in your PowerShell profile. Keep the folder private.

## Troubleshooting

| Symptom | What to do |
| --- | --- |
| `ENOENT extracting tarball` | A path beginning with `./` looks in your current directory. Use the [package name](#bun-or-npm) instead. If installing offline, extract the ZIP first and supply the actual path to the `.tgz` inside it. |
| `command not found: maglev` | First check that installation succeeded. The Unix installer prints its destination. Run `"$HOME/.local/bin/maglev"` directly or add `export PATH="$HOME/.local/bin:$PATH"` to `~/.zshrc` or `~/.bashrc` and reopen Terminal. If you already use `~/bin`, check the printed destination. |
| Bun or npm finished but the command is missing | For Bun, put the folder from `bun pm bin -g` on PATH. For npm, use `npm prefix -g` on Windows or its `bin` subdirectory on Unix. Open a new terminal. |
| `Missing @kaos599/maglev-…` | Reinstall with optional dependencies enabled. With npm, run `npm install -g --include=optional @kaos599/maglev`. |
| `Exec format error` or `EBADPLATFORM` | Check that Node.js and your package manager use the same CPU architecture. On Apple Silicon use native Arm64 tools outside Rosetta. |
| Checksum mismatch | Stop. Check the exact release and filename. Discard the failed download and retrieve it again from the linked release. |

## Upgrade or remove

Use the same method you used to install Maglev. Keep your `.mgl` directory and downloads. Shut down any running worker before replacing the executable.

- **Standalone installer** · Rerunning the same version is safe. For another version, move the installed executable aside, run the new installer and check `maglev --version`. Restore the old file if needed. To uninstall, remove only the executable at the printed path. On Windows the path is `%LOCALAPPDATA%\Maglev\bin\maglev.exe`. Remove the Maglev bin entry from your user PATH if unused.
- **Bun or npm** · Upgrade with `npm install -g @kaos599/maglev@latest` or `bun add -g @kaos599/maglev@latest`. Remove with `npm uninstall -g @kaos599/maglev` or `bun remove -g @kaos599/maglev`. If you installed a platform package directly, use its full name to remove it first.
- **Extracted ZIP** · Remove the extracted executable. Keep any queue or downloads stored alongside it.
