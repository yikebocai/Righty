# Releasing Righty

Cargo.toml sets the version being built. The root version.json records the latest published stable versions. A push to main runs builds and tests. Only a push of a matching `v*` tag publishes artifacts. Starting with 0.2.9 the workflow builds only Apple Silicon Mac and Android packages. macOS binaries use ad hoc code signatures. They are not notarized by Apple.

## Trust and signing

The release maintainer keeps the RSA private key outside the checkout. Protect release tags and review changes to the workflow and signing scripts. Configure the matching PEM in the repository Actions secret `RIGHTY_SIGNING_KEY` before pushing a release tag. Never place the key in a commit or a release archive. The local signer uses `~/.config/righty-release/signing.pem` when the environment variable is absent.

The installer embeds `assets/release.pem`. The updater embeds its PKCS#1 representation in `assets/release.der`. The signature covers the channel, semantic version, platform names and SHA-256 digests. The manifest is verified before a downloaded executable is started. The initial shell script and DMG still depend on a trusted download source. The internal manifest signature authenticates the bundled CLI. The PKG and DMG have no Apple Developer ID signature or notarization. A key rotation requires a transition release trusted by existing clients and a new signature for the zero-hash test fixture.

## Local rehearsal on an Apple Silicon Mac

Build on the target Mac architecture with Rust and Xcode Command Line Tools. A macOS release build embeds the Swift menu bar app and Rust bridge. The smoke test uses Python 3. The installer creates a per-user LaunchAgent. Debug and Linux builds skip the companion. Run from the project root. The release directory should contain only the current version's assets. The smoke test uses a temporary home, a stub Codex CLI and local files in place of downloads.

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

The release workflow packages on macOS, then verifies both installation routes on each native runner before publication. On macOS the smoke test mounts the read-only DMG, checks the installation domain and resources, expands the PKG and runs its postinstall in an isolated home. It validates the app signature and login item, starts the packaged bridge on loopback, pairs over HTTPS and checks pause and revocation. The staging home cannot register jobs in the active login session. For a full Installer test, open the DMG in a test account, run the PKG, eject the image and run `~/.local/bin/righty doctor`. The system installer targets the actual login account even when a test overrides `HOME`.

## Stable version index

The stable plugin updater, Mac menu and Android client read the plugin, mac and mobile entries respectively from [version.json](version.json) on main. The Mac app ships in the same release as the plugin. The Android entry includes the signed APK size in bytes and lowercase SHA-256. Download locations are derived from the repository and version. Keep the signed manifest and APK verification in place.

Leave version.json at the last published versions when preparing a tag. The release job invokes [.github/workflows/version.yml](.github/workflows/version.yml) after upload. Manual stable releases trigger it on publication. The job reads uploaded assets, skips downgrades independently for each component, and pushes only version.json to main. A fork that omits the APK retains its previous mobile entry. Allow the Actions token to write to main. If publication succeeds but indexing fails, rerun **Update stable versions** with the published tag after fixing the failure. Verify the raw main file after CDN caches expire and fast-forward local main before preparing the next release.

## Android updates

Attach exactly `Righty-<version>-android.apk` to the matching stable tag. Versions 0.2.7 through 0.2.11 use the GitHub release list for discovery. Starting with 0.2.12 the app reads the mobile entry in version.json. Use a new version for every update. Keep the same signing certificate, package name and version code scheme. Android verifies its own signer and the client also checks the asset's GitHub SHA-256 digest. APKs are independent of the desktop manifest.

For automatic publishing, set the repository Actions secrets `RIGHTY_ANDROID_KEYSTORE_BASE64` (the existing Android PKCS#12 file encoded as a single Base64 string, alias `righty`) and `RIGHTY_ANDROID_STORE_PASSWORD` (the existing password). Protect tag pushes and keep the signing material out of logs. The stable tag job checks the official certificate fingerprint before including the APK. A partially configured key pair fails the build. Temporary CI test keys are never used for publication.

An official stable release stops if either Android secret or the signed APK is missing. Forks that prefer local signing can leave both secrets unset. Their workflow publishes the desktop files and warns that the APK must be attached separately. From the clean tagged checkout, set `RIGHTY_RELEASE_REPO` to the fork's owner and repository, build with the existing Android key and attach the signed file to that stable release. The upload command requires maintainer access.

```sh
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
src/mobile/android/build.sh
gh release upload "v$version" "dist/Righty-$version-android.apk"
gh release view "v$version" --json assets --jq '.assets[] | select(.name | endswith(".apk")) | [.name,.digest]'
```

Check that the reported digest matches the APK build output. Test an upgrade on a device running an earlier update-capable version. Clients on 0.2.6 or earlier need one manual install.

## Publish

Write all GitHub release titles and notes in English, including prereleases. Review generated notes for language and accuracy. Summarize user-facing changes, fixes and any required upgrade steps.

1. Update the version in `Cargo.toml`, refresh `Cargo.lock` and commit both. Verify the build matrix on main.
2. Tag the verified commit, for example `v0.2.0`. Push the tag to trigger release signing. A missing signing key, mismatched tag or incomplete set of assets stops publication.
3. Check that the stable release contains the Apple Silicon binary and DMG, the signed Android APK, `manifest.txt`, `manifest.sig`, `install.sh` and `righty.rb`. Test the README installation command in a clean account. Run `righty doctor` and `righty update --check`.
4. To distribute through Homebrew, copy the generated formula into a tap as `Formula/righty.rb`. Run `righty sync` after installing or upgrading through the tap. The workflow does not publish to a separate tap.

Prerelease tags such as `v0.3.0-beta.1` update the rolling `beta` prerelease. The one-line installer follows stable releases. Automatic checks respect the channel selected in `bots.toml`. Manual rollback restores one previous managed executable, re-syncs plugins and skips the reverted version in future background checks.
