#!/usr/bin/env bash
# Package the verified offline installer and native binary as a user-only product.
set -euo pipefail
version=$1
arch=$2
work=$3
output=$4
case "$arch" in
  aarch64) host=arm64 ;;
  x86_64) host=x86_64 ;;
  *) echo "Unsupported Mac architecture: $arch" >&2; exit 1 ;;
esac
[[ $(uname -s) == Darwin ]] || { echo "Building a DMG requires macOS" >&2; exit 1; }
bundle="Righty-$version-macos-$arch"
scripts="$work/$bundle"
bin="$scripts/righty-macos-$arch"
lipo "$bin" -verify_arch "$host"
codesign --verify --strict "$bin"
cp scripts/macos/postinstall "$scripts/"
chmod 755 "$scripts/postinstall"
pkgbuild --nopayload --scripts "$scripts" --identifier com.yikebocai.righty \
  --version "$version" "$work/Righty.pkg"

cat >"$work/Distribution.xml" <<XML
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
  <title>Righty $version</title>
  <domains enable_currentUserHome="true" enable_localSystem="false" enable_anywhere="false"/>
  <options customize="never" require-scripts="false" hostArchitectures="$host"/>
  <welcome file="welcome.html" mime-type="text/html"/>
  <conclusion file="conclusion.html" mime-type="text/html"/>
  <choices-outline><line choice="righty"/></choices-outline>
  <choice id="righty" title="Righty" visible="false">
    <pkg-ref id="com.yikebocai.righty"/>
  </choice>
  <pkg-ref id="com.yikebocai.righty" version="$version" onConclusion="none">Righty.pkg</pkg-ref>
</installer-gui-script>
XML
mkdir "$work/image"
productbuild --distribution "$work/Distribution.xml" --resources scripts/macos/resources \
  --package-path "$work" "$work/image/Install Righty.pkg"
hdiutil create -quiet -fs HFS+ -format UDZO -volname "Righty $version" \
  -srcfolder "$work/image" "$work/$bundle.dmg"
hdiutil verify -quiet "$work/$bundle.dmg"
mv "$work/$bundle.dmg" "$output/"
