# Maglev · native terminal download manager

Maglev Engine is the Rust download core behind [Maglev](https://github.com/Kaos599/Maglev). Anyone can [build applications with it](https://github.com/Kaos599/mgl-engine/tree/dev#embed-in-rust) under GPL-3.0-only.

Search torrent indexes, queue magnet links and resume HTTP or HTTPS downloads
from the same terminal. Maglev gives you an interactive Rust TUI and a JSON
command line for scripting. Use built-in indexers or connect Jackett and
Prowlarr through Torznab.

## Install with npm or Bun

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
