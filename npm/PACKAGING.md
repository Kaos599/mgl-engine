# Shipping Maglev with npm and Bun

For [normal installs](../docs/install.md#bun-or-npm), npm and Bun install `@kaos599/maglev` and select one matching native package. The launcher runs under Node.js. The six native packages below can also run directly without Node.js. Verify all six at the same version before publishing the launcher.

## Pick the package

| System | Rust target | Native package name |
| --- | --- | --- |
| macOS on Apple Silicon | aarch64-apple-darwin | @kaos599/maglev-darwin-arm64 |
| macOS on Intel | x86_64-apple-darwin | @kaos599/maglev-darwin-x64 |
| Windows x64 | x86_64-pc-windows-msvc | @kaos599/maglev-win32-x64 |
| Windows Arm64 | aarch64-pc-windows-msvc | @kaos599/maglev-win32-arm64 |
| Linux x64 | x86_64-unknown-linux-musl | @kaos599/maglev-linux-x64-musl |
| Linux Arm64 | aarch64-unknown-linux-musl | @kaos599/maglev-linux-arm64-musl |

The tarball filename drops the `@`, replaces the slash with a hyphen and appends the version, for example `kaos599-maglev-darwin-arm64-0.1.0.tgz`. Choose the architecture of the package manager. On a Mac running an Intel shell under Rosetta, use native Arm64 tools to install the Apple Silicon package. The static Linux binary has no dynamic loader or shared-library requirements. Its musl suffix identifies the build and does not constrain npm to musl hosts. OS services such as networking and file storage still apply.

## Maintainer build

Use the [desktop workflow](../.github/workflows/desktop.yml) on the exact approved revision. It has read-only repository permissions. It never publishes. Reproduce locally on a matching host with stable Rust, a C/C++ toolchain, CMake, Perl, Git, Python 3.12, Node.js 24 with npm, and Bun. Install musl-tools on Ubuntu. On macOS use Xcode Command Line Tools. On Windows use Visual Studio C++ tools and the appropriate Windows SDK. Keep the checkout clean and use a dedicated build directory. Run from the repository root.

```sh
# Example for Linux x64. Substitute the target and package suffix from the table.
target=x86_64-unknown-linux-musl
name=linux-x64-musl
rustup target add "$target"
cargo fetch --locked --target "$target"
cargo build --release --locked --target "$target" -p mgl-cli
bin="target/$target/release/maglev"
node npm/pack.mjs --binary "$name=$bin"
node npm/verify.mjs "npm/dist/kaos599-maglev-$name-0.1.0.tgz"
MGL_BIN="$bin" python3 scripts/terminal_test.py
```

On Windows use Git Bash for the example, set `export RUSTFLAGS="-C target-feature=+crt-static"` before building, and add `.exe` to the binary path. Use the Windows ConPTY job in place of the Unix terminal test. `node-pty` and `@xterm/headless` are test fixtures only. For a private smoke test on an uncommitted tree, pass `--smoke` to the packer. The private smoke archive omits sources and notices and must stay local.

The package stage runs offline after Cargo fetch. Never supply a binary from a different checkout. Header checks and hashes detect mix-ups but cannot establish provenance on their own. The native jobs check imports and launch both package managers' installed commands with an empty runtime PATH. They inspect the license and source files, download a loopback fixture, compare bytes, check status and verify the saved job. The separate terminal tests drive the release executable. This does not establish compatibility with older OS versions.

## Source and licensing

- Keep the project under GPL-3.0-only. Each native package ships the project license, modification notice with the date in BUILD.json, the original search attribution, and a Git archive of the exact source including build scripts, vendored patches and Cargo.lock.
- `dependencies.tar` includes the target's transitive normal and build dependencies as original crates.io archives, checked against Cargo.lock. Cargo workspace feature resolution can include extra crates. Unpack any `.crate` with `tar -xzf`. The archive also includes standard library notices and license texts from the Rust toolchain. `THIRD_PARTY.txt` collects upstream and nested notices. Individual components retain their terms, including the MPL for option-ext where used.
- Linux uses the self-contained musl toolchain to avoid statically bundling glibc. The [musl copyright](licenses/musl-COPYRIGHT) comes from [musl 1.2.5](https://musl.libc.org/releases/musl-1.2.5.tar.gz) (archive SHA-256 `a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4`). Additional notices come from the locked upstream revisions of [governor](https://github.com/boinkor-net/governor/blob/9f3a79dd47dd32acd589c562b8d4fefe99b93372/LICENSE) and [assert_cfg](https://github.com/rodrimati1992/assert_cfg/blob/4799cdc4e5e1a94ef6bdb24d8c5e7a71c72e2601/LICENSE-ZLIB.md).
- macOS uses OS frameworks. Windows builds link the MSVC runtime as part of the executable with no separate Visual C++ redistributable installer. The runtime remains subject to the [Microsoft toolchain terms](https://visualstudio.microsoft.com/license-terms/). Use a licensed build environment and check the applicable compiler redistribution grant before public release. The GPL declaration covers Maglev and does not relicense other vendors’ components.
- Keep the complete package alongside standalone binaries for equivalent corresponding source access under GPLv3 §6. At publication, make the source available wherever binaries are offered, free of charge. CI artifacts expire. Keep permanent copies of the matching source, packages and checksums. Recheck notices, compiler runtime terms and toolchain versions on upgrades.
- To rebuild, extract `package/source.tar.gz` from the package, unpack it, enter `mgl-engine` and follow the commands above. Rebuilding the binary works from an archive. Creating another distributable package requires the matching Git checkout. Retain the build metadata and test results.

## Publish only after approval

1. Sign in to [npm](https://www.npmjs.com/), verify the email and enable [two-factor authentication](https://docs.npmjs.com/configuring-two-factor-authentication). The maintainer must own the npm user scope `@kaos599` or have permission to publish public packages in that organization. GitHub ownership gives no npm rights. If the scope differs, update the template, tests and examples, then rebuild and validate all six.
2. Confirm an unused version for every name. Keep the Rust CLI and npm versions in sync. Use `npm view @kaos599/maglev-linux-x64-musl versions --json` and repeat for each target. A 404 alone does not establish ownership. Published name/version pairs cannot be reused.
3. Verify the source revision, runner logs, exact tarball and SHA256SUMS on each system. For public desktop downloads, arrange Developer ID signing and notarization for macOS and Authenticode signing for Windows. Sign executables before packing, then regenerate checksums and repeat the native tests. Development artifacts do not carry these publisher signatures.
4. Use a current npm CLI on a trusted maintainer machine. The following example checks a single verified tarball in the current directory. Repeat for the other five. The project-level `npm/package.json` is a private template. Always pass the exact tarball path.

```sh
npm login --registry=https://registry.npmjs.org/
npm whoami --registry=https://registry.npmjs.org/
npm publish --dry-run --access public --ignore-scripts ./kaos599-maglev-linux-x64-musl-0.1.0.tgz
```

5. **Only after explicit approval**, run the live command for each reviewed tarball and follow npm's authentication prompt. Never share an OTP or token in chat or a log.

```sh
npm publish --access public --ignore-scripts --registry=https://registry.npmjs.org/ ./kaos599-maglev-linux-x64-musl-0.1.0.tgz
```

6. Check `npm view @kaos599/maglev-linux-x64-musl@0.1.0 dist.integrity` against the reviewed tarball's SHA-512 integrity. Verify a clean installation by package name on each matching host. Use `npm install -g @kaos599/maglev-linux-x64-musl@0.1.0` or `bun add -g @kaos599/maglev-linux-x64-musl@0.1.0`, then `maglev --version` and `maglev --json describe`. For subsequent releases consider [npm trusted publishing](https://docs.npmjs.com/trusted-publishers/) with an approval-gated workflow and no long-lived token.

See [npm's scoped public package guide](https://docs.npmjs.com/creating-and-publishing-scoped-public-packages/) and [npm publish](https://docs.npmjs.com/cli/commands/npm-publish/).
