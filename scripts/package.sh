#!/usr/bin/env bash
# Packs a release binary into dist/: a tarball, a .deb and an .rpm, named
# imgviewer-<label>-<target>.*. Used by the build workflow and `mise run package`.
#
#   scripts/package.sh <binary> <label> [<rust target triple>]
#
# The label is X.Y for releases, anything else (nightly-…, dev) for builds of main.
set -euo pipefail

binary=$(realpath "${1:?usage: $0 <binary> <label> [target]}")
label=${2:?usage: $0 <binary> <label> [target]}
target=${3:-$(rustc -vV | sed -n 's/^host: //p')}
cd "$(dirname "$0")/.."

case $target in
  x86_64-*) arch=amd64 ;;
  aarch64-*) arch=arm64 ;;
  *) echo "error: no package architecture for $target" >&2; exit 1 ;;
esac

# Package versions must be orderable: X.Y from Cargo.toml, and for non-release builds the
# label as a pre-release suffix (0.1.0~nightly20261107abc1234 sorts before 0.1.0).
version=$(sed -n 's/^version = "\([0-9]*\.[0-9]*\)\.0"$/\1/p' Cargo.toml | head -n 1)
prerelease=
if [ "$label" != "$version" ]; then prerelease=${label//[^A-Za-z0-9]/}; fi

name=imgviewer-$label-$target
stage=target/package
rm -rf "$stage" && mkdir -p "$stage/$name" dist
cp "$binary" "$stage/imgviewer"
cp "$binary" README.md LICENSE packaging/imgviewer.desktop "$stage/$name/"
tar -czf "dist/$name.tar.gz" -C "$stage" "$name"

export NFPM_ARCH=$arch NFPM_VERSION=$version NFPM_PRERELEASE=$prerelease
for fmt in deb rpm; do
  nfpm package --config packaging/nfpm.yaml --packager "$fmt" --target "dist/$name.$fmt" >/dev/null
done
ls -l dist/"$name".*
