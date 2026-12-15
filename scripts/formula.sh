#!/usr/bin/env bash
set -euo pipefail
version=$1
cat <<RUBY
class Righty < Formula
  desc "Get the right agent for the job in Codex"
  homepage "https://github.com/yikebocai/Righty"
  version "$version"
RUBY
for os in macos linux; do
  echo "  on_$os do"
  for arch in aarch64 x86_64; do
    name=righty-$os-$arch
    sha=$(awk -v name="$name" '$2==name {print $1}' dist/manifest.txt)
    [[ ${#sha} == 64 ]]
    if [[ $arch == aarch64 ]]; then echo '    on_arm do'; else echo '    on_intel do'; fi
    cat <<RUBY
      url "https://github.com/yikebocai/Righty/releases/download/v$version/$name"
      sha256 "$sha"
    end
RUBY
  done
  echo '  end'
done
cat <<'RUBY'
  def install
    bin.install Dir["righty-*"].first => "righty"
  end

  def caveats
    "Run righty sync after installation or upgrade. Use brew upgrade righty for updates."
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/righty version")
  end
end
RUBY
