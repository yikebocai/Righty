# Releasing Righty

The Rust package version is the source of truth. A push to main runs builds and tests. Only a push of a matching `v*` tag publishes artifacts. The workflow builds macOS and Linux binaries for aarch64 and x86_64 on native runners. Linux builds target glibc. macOS binaries use ad hoc code signatures. They are not notarized by Apple.

## Trust and signing

The release maintainer keeps the RSA private key outside the checkout. Protect release tags and review changes to the workflow and signing scripts. Configure the matching PEM in the repository Actions secret `RIGHTY_SIGNING_KEY` before pushing a release tag. Never place the key in a commit or a release archive. The local signer uses `~/.config/righty-release/signing.pem` when the environment variable is absent.

The installer embeds `assets/release.pem`. The updater embeds its PKCS#1 representation in `assets/release.der`. The signature covers the channel, semantic version, platform names and SHA-256 digests. The manifest is verified before a downloaded executable is started. The initial shell script, DMG and Linux ZIP still depend on a trusted download source. The internal manifest signature authenticates the bundled CLI. The PKG and DMG have no Apple Developer ID signature or notarization. A key rotation requires a transition release trusted by existing clients and a new signature for the zero-hash test fixture.

## Local rehearsal on an Apple Silicon Mac

Run from the project root. The release directory should contain only the current version's assets. The smoke test uses a temporary home, a stub Codex CLI and local files in place of downloads.

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked
mkdir -p dist
cp target/release/righty dist/righty-macos-aarch64
codesign --force --sign - dist/righty-macos-aarch64
version=$(target/release/righty version | cut -d' ' -f2)
scripts/manifest.sh "$version" stable
scripts/package.sh "$version"
scripts/smoke.sh
```

The macOS packaging step requires `pkgbuild`, `productbuild`, `lipo` and `hdiutil`. It creates one `Righty-<version>-macos-<arch>.dmg` per Mac architecture with **Install Righty.pkg** inside. The current-user package runs the bundled offline installer and uses the same `righty install` path as the CLI. It needs a working Codex CLI. No system-wide helper or daemon is installed.

The release workflow packages on macOS, then verifies both installation routes on each native runner before publication. On macOS the smoke test mounts the read-only DMG, checks the installation domain and resources, expands the PKG and runs its postinstall in an isolated home. For a full Installer test, open the DMG in a test account, run the PKG, eject the image and run `~/.local/bin/righty doctor`. The system installer targets the actual login account even when a test overrides `HOME`.

## Publish

1. Update the version in `Cargo.toml`, refresh `Cargo.lock` and commit both. Verify the build matrix on main.
2. Tag the verified commit, for example `v0.2.0`. Push the tag to trigger release signing. A missing signing key, mismatched tag or incomplete set of assets stops publication.
3. Check that the stable release contains four binaries, two macOS DMGs, two Linux ZIPs, `manifest.txt`, `manifest.sig`, `install.sh` and `righty.rb`. Test the README installation command in a clean account. Run `righty doctor` and `righty update --check`.
4. To distribute through Homebrew, copy the generated formula into a tap as `Formula/righty.rb`. Run `righty sync` after installing or upgrading through the tap. The workflow does not publish to a separate tap.

Prerelease tags such as `v0.3.0-beta.1` update the rolling `beta` prerelease. The one-line installer follows stable releases. Automatic checks respect the channel selected in `bots.toml`. Manual rollback restores one previous managed executable, re-syncs plugins and skips the reverted version in future background checks.
