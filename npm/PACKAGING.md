# Packaging Maglev for npm and Bun

Each target has its own standalone package. All install the command
`maglev`. Choose one matching the host OS, CPU and C library. The source
manifest in this directory is private and is only a template. No registry
release is implied. Install a local tarball with the [user guide](README.md).

## Build a tarball

Use a clean checkout of the exact revision being distributed. Build the
Rust CLI from that checkout with a locked dependency graph. The following
example runs on an x86-64 GNU/Linux host with current stable Rust, a C/C++
toolchain, CMake, Perl, Git, Node.js 20+ and npm. Bun is needed for the
second installation check.

```sh
cargo build --release --locked -p mgl-cli
node npm/pack.mjs --binary linux-x64-gnu=target/release/maglev
node npm/verify.mjs npm/dist/kaos599-maglev-linux-x64-gnu-0.1.0.tgz
```

The packer stages explicit files in `npm/dist/` and runs `npm pack`
offline. For a quick installation test against an uncommitted build, add
`--smoke` to the packaging command and pass the resulting `-smoke.tgz`
to the verifier. Smoke packages are private, omit corresponding source
and dependency notices, and must stay local.

The Unix verifier installs the local tarball into two temporary global
prefixes with scripts and networking disabled. It checks the installed
binary hash, OS, CPU and Linux libc metadata and invokes the native command
with an empty PATH. It checks the TUI options, [JSON CLI](../docs/agents.md)
contract, local media classification and a fresh queue. For distributable
builds it also checks the source archive.
Test the interactive terminal yourself on each supported operating system.
On Windows, check the installed `maglev` command and its package-manager shim
for both installers. Only claim support for builds actually tested there.

## Additional targets

Pass a separate `--binary NAME=PATH` for every artifact to produce one
tarball per row. Give the packager the original `maglev` or `maglev.exe` from the
matching Rust target. Stage on a Unix machine. For artifacts built on another
machine, first run `cargo fetch --locked --target TARGET` on the
packaging machine to populate its Cargo cache. The packer runs
`cargo metadata` offline to collect licence information. The target names
below identify file formats. Release availability and test coverage vary.

| Name | Rust target | npm package |
| --- | --- | --- |
| linux-x64-gnu | x86_64-unknown-linux-gnu | @kaos599/maglev-linux-x64-gnu |
| linux-arm64-gnu | aarch64-unknown-linux-gnu | @kaos599/maglev-linux-arm64-gnu |
| linux-x64-musl | x86_64-unknown-linux-musl | @kaos599/maglev-linux-x64-musl |
| linux-arm64-musl | aarch64-unknown-linux-musl | @kaos599/maglev-linux-arm64-musl |
| darwin-x64 | x86_64-apple-darwin | @kaos599/maglev-darwin-x64 |
| darwin-arm64 | aarch64-apple-darwin | @kaos599/maglev-darwin-arm64 |
| win32-x64 | x86_64-pc-windows-msvc | @kaos599/maglev-win32-x64 |
| win32-arm64 | aarch64-pc-windows-msvc | @kaos599/maglev-win32-arm64 |

To add an architecture, extend `platforms` and `verifyHeader` in
`pack.mjs`, check the npm OS, CPU and libc names, add the row here and
test installation on that architecture. Header checks catch common mix-ups.
They cannot authenticate artifacts, establish the minimum OS or C library
version, or prove that a supplied binary came from the current checkout.

## Release checklist

1. Confirm the npm scope is controlled by the project. Set an unused package
   version in `package.json`. Keep the Rust version, release notes and
   installation examples in sync. Build from the committed release revision.
2. Verify provenance for every prebuilt binary against the source revision.
   Record toolchain, minimum runtime versions, build flags and SHA-256 hashes.
   Include any nonstandard build inputs and scripts in the committed source.
3. Inspect each tarball with `tar tzf`. Check the GPL licence, search-provider
   attribution, dependency index and retained notices. The index contains
   normal and build dependencies and available top-level licence files.
   Review nested components, additional attribution and any required
   third-party corresponding source before redistributing. Keep equivalent
   source access available with the binary under GPLv3 section 6.
4. Verify the tarball on the matching host. Check that an interactive
   `maglev` opens the TUI. Check both `maglev --version` and
   `maglev --json list` outside a terminal. Review the files with
   `npm publish --dry-run --ignore-scripts --access public ./package.tgz`.
5. Only an authorized maintainer should publish the reviewed tarball, using
   `npm publish --ignore-scripts --access public ./package.tgz` with the
   actual artifact path. The packer and verifier never publish.

After a release exists in the registry, users of that platform can install
by package name. For example, the GNU/Linux x86-64 commands would be
`npm install -g @kaos599/maglev-linux-x64-gnu` or
`bun add -g @kaos599/maglev-linux-x64-gnu`.

## Static GNU/Linux x86-64 build

The ordinary release command can link against system libraries. For a
self-contained Linux x86-64 artifact, run the following on a matching
GNU/Linux build host with static development libraries available.

```sh
cargo rustc --locked -p mgl-cli --bin maglev --release -- -C target-feature=+crt-static
file target/release/maglev
readelf -ldW target/release/maglev
```

Check for static PIE and the absence of INTERP and NEEDED entries. The
package target remains `linux-x64-gnu`. Run the same CLI, PTY and recovery
tests on the exact resulting executable. To append build-specific copyright,
license and source information to THIRD_PARTY.txt, pass
`--runtime-notices /path/to/runtime-notices.txt` to the packaging command.
Use a separate invocation for each distinct runtime. Record the C library
version, source package and build flags. Verify redistribution and relinking
requirements for all statically linked components before any publication.
