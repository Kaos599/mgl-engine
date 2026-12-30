# Maglev · native terminal download manager

Maglev Engine is the Rust download core behind [Maglev](https://github.com/Kaos599/Maglev). Anyone can [build applications with it](https://github.com/Kaos599/mgl-engine/tree/dev#embed-in-rust) under GPL-3.0-only.

Search torrent indexes, queue magnet links and resume HTTP or HTTPS downloads
from the same terminal. Maglev gives you an interactive Rust TUI and a JSON
command line for scripting. Use built-in indexers or connect Jackett and
Prowlarr through Torznab.

## Run the standalone download

If you downloaded a ZIP, verify its SHA-256 against the release checksums before extracting it. Check the extracted files with `sha256sum -c SHA256SUMS` on Linux or `shasum -a 256 -c SHA256SUMS` on macOS. In PowerShell compare `Get-FileHash .\maglev.exe -Algorithm SHA256` with its entry in `SHA256SUMS`. Development builds lack Apple notarization and Windows publisher signatures. Respect your operating system's trust warnings.

On Linux and macOS run `chmod +x maglev` and `./maglev --version`. In PowerShell run `.\maglev.exe --version`. Omit `--version` to open the terminal. This path needs no package manager.

## Install with npm or Bun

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

## Install a downloaded native package offline

This package targets `x86_64-unknown-linux-musl`. Use the tarball that matches
your system. In the directory containing the verified download, choose one
of these commands.

```sh
npm install -g --ignore-scripts ./kaos599-maglev-linux-x64-musl-0.1.0.tgz
```

```sh
bun add -g --ignore-scripts ./kaos599-maglev-linux-x64-musl-0.1.0.tgz
```

Run **`maglev`** in an interactive terminal. The package contains the Rust
executable itself. Installation has no lifecycle scripts, dependency downloads
or native build step. On Unix the command links directly to the binary, so
neither Node.js nor Bun needs to stay on your runtime PATH.

If your shell cannot find Maglev, check `npm prefix -g` (the command is under
`bin/` on Unix) or `bun pm bin -g` and put the global bin directory on PATH.
For a local project install, omit `-g` and run `./node_modules/.bin/maglev`.

## First session

By default the queue and preferences live in `.mgl` under the current directory. Changing directories can open a fresh queue with six public indexers enabled. To keep one queue, set `export MGL_STATE_DIR="$HOME/.mgl"` on Unix or `$env:MGL_STATE_DIR = Join-Path $HOME '.mgl'` in PowerShell before first use and in each new shell. For an existing queue, use its absolute directory instead. CLI search has separate source options. Use `--indexer` to choose one explicitly.

Run `maglev` to open the terminal interface. Search for a title or paste
an HTTP(S) URL, magnet link or local `.torrent` path. Review the suggested
name before confirming. Use F2 to review indexers before searching and F1 for keyboard help. Only download
content you have permission to use.

```sh
maglev --help
maglev --json describe
maglev tui --downloads ./downloads
maglev indexers
maglev search "Ubuntu" --indexer archive
maglev --json list
maglev run --watch
```

Search queries go to the selected providers. BitTorrent can share your
network address and uploaded data with peers. Keep your queue directory
private because it can contain URLs, headers and credentials. Use the
same `MGL_STATE_DIR` across terminals to manage one queue.
For automation, use `maglev --json describe` to discover the installed CLI
and read the [agent guide](https://github.com/Kaos599/mgl-engine/blob/dev/docs/agents.md).

## Source and licence

The installed package includes `LICENSE` (GPL-3.0-only), `NOTICE`,
`THIRD_PARTY.txt`, the binary digest and Git revision in `BUILD.json` and
the corresponding project source in `source.tar.gz`. The companion `dependencies.tar` contains the target dependency sources and Rust notices. The project archive contains
the Cargo lockfile, vendored changes, build configuration and packaging
instructions. See the [project](https://github.com/Kaos599/mgl-engine)
for the terminal guide, security policy and issue tracker.
