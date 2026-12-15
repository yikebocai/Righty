#!/bin/sh
# Righty bootstrap. Verify the signed channel manifest before executing any download.
set -eu
install_righty() (
  umask 077
  bundle=${1:-}
  for command in openssl awk; do
    command -v "$command" >/dev/null || { echo "Required command not found: $command" >&2; exit 1; }
  done
  if [ -z "$bundle" ]; then
    command -v curl >/dev/null || { echo "Required command not found: curl" >&2; exit 1; }
  fi
  case "$(uname -s)" in
    Darwin) os=macos ;;
    Linux) os=linux ;;
    *) echo "Righty supports macOS and Linux" >&2; exit 1 ;;
  esac
  case "$(uname -m)" in
    arm64|aarch64) arch=aarch64 ;;
    x86_64|amd64) arch=x86_64 ;;
    *) echo "Unsupported architecture" >&2; exit 1 ;;
  esac
  # PKG installations do not inherit the interactive shell's PATH. Prefer
  # the user's CLI when it has plugin support, including text-only releases.
  if ! codex plugin marketplace list --help >/dev/null 2>&1; then
    if [ "$os" = macos ]; then
      for app in /Applications/ChatGPT.app /Applications/Codex.app "$HOME/Applications/ChatGPT.app" "$HOME/Applications/Codex.app"; do
        for dir in "$app/Contents/Resources/codex-cli/bin" "$app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS" "$app/Contents/Resources"; do
          if [ -x "$dir/codex" ] && "$dir/codex" plugin marketplace list --help >/dev/null 2>&1; then
            PATH="$dir:$PATH"
            export PATH
            break 2
          fi
        done
      done
    fi
    if ! codex plugin marketplace list --help >/dev/null 2>&1; then
      echo "Install a Codex CLI with plugin marketplace support, then retry." >&2
      exit 1
    fi
  fi
  echo "Using Codex CLI at $(command -v codex)"
  codex --version || echo "Codex version unavailable" >&2
  name=righty-$os-$arch
  base=https://github.com/yikebocai/Righty/releases/latest/download
  work=$(mktemp -d "${TMPDIR:-/tmp}/righty.XXXXXXXX")
  trap 'rm -r "$work"' EXIT
  fetch() {
    if [ -n "$bundle" ]; then
      cp "$bundle/$1" "$work/$1"
      return
    fi
    curl --proto '=https' --proto-redir '=https' -fsSL --retry 3 --connect-timeout 15 --max-time 180 "$base/$1" -o "$work/$1"
  }
  cat >"$work/release.pem" <<'KEY'
-----BEGIN PUBLIC KEY-----
MIIBojANBgkqhkiG9w0BAQEFAAOCAY8AMIIBigKCAYEAoY+Fo/yndM9mtnSr7odH
yKwiyV5i+ucfBqMx2olCyCWyRxPw9TDoSO+pYj5zQvwIGrMFskWxc+3oLPL/hcgy
tRvqub7FbEh6apZ2YfGl0IyXpvATjHV/GUQ4v5exswCixoPrQno0OnetcbR74HsV
aa36Rk2FSW8TWZwT73tbAgRxix962PqxDSSmGtYbfBpzNm4U7X3437J6+XIdGPrT
MFnZBSKFGgsFs1OGmyh0Soq3Hx4rUqhN0+x0SjngRSlI/SdkuVca3N6RLzkZSid+
Lw06kCyhWe7k8FaCm7fSaSgTwYvKZ4ajQ65ikfU0PI6kPrfV/TLLPFG0CPhYKtVk
cf5+EmT1oDlU3r0DvgmnfTLvJfjrds4zaMgIDH2Zc0f2T1M42tZBJhDUYCvoffuN
cHedq5+gx7SuoQ0IoZtdp6fYguD5Tv3GhcOmmM7TB6fDFZ3txCM/EqnluuUiT4Kn
KL5J7hriHZW2i6EwykABHMOHX+uiKZs5t/E3kwQK/e+TAgMBAAE=
-----END PUBLIC KEY-----
KEY
  fetch manifest.txt
  fetch manifest.sig
  openssl dgst -sha256 -verify "$work/release.pem" -signature "$work/manifest.sig" "$work/manifest.txt" >/dev/null
  version=$(awk 'NR == 1 && $1=="righty" && $2=="stable" {print $3}' "$work/manifest.txt")
  expected=$(awk -v name="$name" '$2==name {print $1}' "$work/manifest.txt")
  [ -n "$version" ] && [ "${#expected}" = 64 ] || { echo "Missing signed release for $name" >&2; exit 1; }
  fetch "$name"
  actual=$(openssl dgst -sha256 "$work/$name" | awk '{print $NF}')
  [ "$actual" = "$expected" ] || { echo "Righty checksum mismatch" >&2; exit 1; }
  chmod 700 "$work/$name"
  [ "$("$work/$name" version)" = "righty $version" ] || exit 1
  "$work/$name" install
  case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) echo 'For terminal commands use ~/.local/bin/righty or add ~/.local/bin to PATH.' ;;
  esac
)
install_righty
