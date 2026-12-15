#!/usr/bin/env bash
set -euo pipefail
version=${1:?expected version}
channel=${2:-stable}
dir=${3:-dist}
[[ $channel == stable || $channel == beta ]]
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$ ]]
[[ $channel != stable || $version != *-* ]]
sed -n '/^-----BEGIN PUBLIC KEY-----$/,/^-----END PUBLIC KEY-----$/p' install.sh | cmp - assets/release.pem
openssl rsa -pubin -in assets/release.pem -RSAPublicKey_out -outform DER 2>/dev/null | cmp - assets/release.der
{
  echo "righty $channel $version"
  for file in "$dir"/righty-{linux,macos}-{aarch64,x86_64}; do
    [[ -s $file ]] || continue
    hash=$(openssl dgst -sha256 "$file" | awk '{print $NF}')
    printf '%s  %s\n' "$hash" "$(basename "$file")"
  done
} >"$dir/manifest.txt"
[[ $(wc -l <"$dir/manifest.txt") -gt 1 ]]
if [[ -n ${RIGHTY_SIGNING_KEY:-} ]]; then
  openssl dgst -sha256 -sign <(printf '%s\n' "$RIGHTY_SIGNING_KEY") -out "$dir/manifest.sig" "$dir/manifest.txt"
else
  openssl dgst -sha256 -sign "$HOME/.config/righty-release/signing.pem" -out "$dir/manifest.sig" "$dir/manifest.txt"
fi
openssl dgst -sha256 -verify assets/release.pem -signature "$dir/manifest.sig" "$dir/manifest.txt"
