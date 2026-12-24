#!/usr/bin/env bash
# Write the Homebrew formula of a release from its SHA256SUMS. Homebrew checks
# every download against these numbers.
#
#   homebrew-formula.sh <SHA256SUMS> <version> > gesso.rb
#
# The formula belongs into a tap: a repository named homebrew-tap, in Formula/.
set -euo pipefail

sums="$1"
version="$2"
repo="${GESSO_REPO:-gessocms/gessocms}"

[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || {
  echo "not a version: $version" >&2
  exit 1
}

sum() {
  local found
  found="$(awk -v name="$1" '$2 == name { print $1 }' "$sums")"
  [[ "$found" =~ ^[0-9a-f]{64}$ ]] || {
    echo "SHA256SUMS has no single line for $1" >&2
    exit 1
  }
  echo "$found"
}

mac_arm="$(sum gesso-aarch64-apple-darwin)"
mac_intel="$(sum gesso-x86_64-apple-darwin)"
linux_arm="$(sum gesso-aarch64-unknown-linux-musl)"
linux_intel="$(sum gesso-x86_64-unknown-linux-musl)"
from="https://github.com/${repo}/releases/download/v${version}"

cat <<EOF
# Written by .github/scripts/homebrew-formula.sh for each release. Do not edit.
class Gesso < Formula
  desc "Visual CMS in one program that publishes plain files"
  homepage "https://gessocms.com"
  version "${version}"
  license "AGPL-3.0-only"

  on_macos do
    on_arm do
      url "${from}/gesso-aarch64-apple-darwin"
      sha256 "${mac_arm}"
    end
    on_intel do
      url "${from}/gesso-x86_64-apple-darwin"
      sha256 "${mac_intel}"
    end
  end

  on_linux do
    on_arm do
      url "${from}/gesso-aarch64-unknown-linux-musl"
      sha256 "${linux_arm}"
    end
    on_intel do
      url "${from}/gesso-x86_64-unknown-linux-musl"
      sha256 "${linux_intel}"
    end
  end

  def install
    bin.install Dir["gesso-*"].first => "gesso"
  end

  service do
    run [opt_bin/"gesso", "--data-dir", var/"gesso"]
    keep_alive true
    log_path var/"log/gesso.log"
    error_log_path var/"log/gesso.log"
  end

  def caveats
    <<~EOS
      Start it with "gesso" in a folder of your choice, or as a service with
      "brew services start gesso". The service keeps its site in #{var}/gesso.
      Then open http://localhost:4848
    EOS
  end

  test do
    assert_equal "gesso #{version}", shell_output("#{bin}/gesso --version").strip
  end
end
EOF
