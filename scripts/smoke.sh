#!/usr/bin/env bash
# Exercise both installation routes without a Codex account or network access.
set -euo pipefail
tmp=$(mktemp -d)
cleanup() {
  if [[ ${mounted:-} == yes ]]; then
    hdiutil detach -quiet "$tmp/mount" || return 1
  fi
  rm -r "$tmp"
}
trap cleanup EXIT
export HOME="$tmp/home"
export PATH="$tmp:/usr/bin:/bin"
unset XDG_STATE_HOME XDG_DATA_HOME
mkdir -p "$HOME/.local/bin" "$tmp/releases"
cat > "$tmp/codex" <<'EOF'
#!/bin/sh
case "$*" in
  "plugin marketplace list "*) echo '{"marketplaces":[]}' ;;
  "plugin list "*) echo '{"installed":[]}' ;;
  *) echo '{}' ;;
esac
EOF
cat > "$tmp/curl" <<'EOF'
#!/bin/sh
while [ "$#" -gt 3 ]; do shift; done
cp "$HOME/../releases/${1##*/}" "$3"
EOF
chmod +x "$tmp"/{curl,codex}
cp "$tmp/codex" "$HOME/.local/bin/codex"
case "$(uname -s)" in
  Darwin) os=macos ;;
  Linux) os=linux ;;
esac
arch=$(uname -m)
if [[ $arch == arm64 ]]; then arch=aarch64; fi
name=righty-$os-$arch
dest="$HOME/.local/bin/righty"
cp dist/manifest.* "dist/$name" "$tmp/releases/"
sh install.sh
cmp "$dest" "dist/$name"
"$dest" uninstall
echo broken >> "$tmp/releases/$name"
if sh install.sh; then exit 1; fi
[[ ! -f $dest ]]
echo tampered >> "$tmp/releases/manifest.txt"
if sh install.sh; then exit 1; fi
[[ ! -f $dest ]]
version=$(awk 'NR==1 {print $3}' dist/manifest.txt)
bundle="Righty-$version-$os-$arch"
echo '# preserved by the offline installer' >>"$HOME/.config/righty/bots.toml"
cp "$HOME/.config/righty/bots.toml" "$tmp/before.toml"
if [[ $os == macos ]]; then
  dmg="dist/$bundle.dmg"
  hdiutil verify -quiet "$dmg"
  hdiutil attach -quiet -readonly -nobrowse -mountpoint "$tmp/mount" "$dmg"
  mounted=yes
  pkg="$tmp/mount/Install Righty.pkg"
  [[ $(/usr/sbin/installer -dominfo -pkg "$pkg") == CurrentUserHomeDirectory ]]
  /usr/sbin/pkgutil --expand-full "$pkg" "$tmp/expanded"
  for locale in en zh-Hans; do
    for page in welcome conclusion; do
      [[ -s "$tmp/expanded/Resources/$locale.lproj/$page.html" ]]
    done
  done
  # Installer resolves the login account independently of HOME. Run the
  # packaged postinstall directly here to keep all writes inside the fixture.
  packaged="$tmp/expanded/Righty.pkg/Scripts"
  cmp "$packaged/$name" "dist/$name"
  "$packaged/postinstall"
  grep -q "Using Codex CLI at" "$HOME/Library/Logs/Righty/install.log"
else
  unzip -q "dist/$bundle.zip" -d "$tmp"
  "$tmp/$bundle/install.sh"
fi
cmp "$dest" "dist/$name"
cmp "$HOME/.config/righty/bots.toml" "$tmp/before.toml"
[[ -f "$HOME/.local/share/righty/plugins/coder/.mcp.json" ]]
echo "Installer smoke tests passed"
