#!/bin/sh
# Installs grasp's latest release, or the one in GRASP_VERSION, to ~/.local/bin or GRASP_BIN_DIR.
set -eu
repo=https://github.com/GidiGumDrop/grasp
bin=${GRASP_BIN_DIR:-$HOME/.local/bin}

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) target=x86_64-unknown-linux-gnu ;;
  Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-gnu ;;
  Darwin-arm64) target=aarch64-apple-darwin ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  *) echo "There is no build for $(uname -s) $(uname -m). Try: cargo install --git $repo grasp-core" >&2; exit 1 ;;
esac

tag=${GRASP_VERSION:-$(curl -fsSL -o /dev/null -w '%{url_effective}' "$repo/releases/latest" | sed 's|.*/||')}
case "$tag" in
  v[0-9]*) ;;
  [0-9]*) tag=v$tag ;;
  *) echo "Cannot find out which release is the latest: is github.com reachable?" >&2; exit 1 ;;
esac
name=grasp-$tag-$target
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

curl -fsSL "$repo/releases/download/$tag/$name.tar.gz" -o "$tmp/$name.tar.gz"
curl -fsSL "$repo/releases/download/$tag/SHA256SUMS.txt" -o "$tmp/sums"
want=$(awk -v file="$name.tar.gz" '{ sub(/^\*/, "", $2); if ($2 == file) print $1 }' "$tmp/sums")
have=$({ sha256sum "$tmp/$name.tar.gz" 2>/dev/null || shasum -a 256 "$tmp/$name.tar.gz"; } | cut -d' ' -f1)
if [ -z "$want" ] || [ "$want" != "$have" ]; then
  echo "The download does not have the checksum that the release gives for it. Nothing was installed." >&2
  exit 1
fi

tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
if ! "$tmp/$name/grasp" --version >/dev/null 2>&1; then
  echo "This build does not run on this system. Nothing was installed. Try: cargo install --git $repo grasp-core" >&2
  exit 1
fi
mkdir -p "$bin"
mv "$tmp/$name/grasp" "$bin/grasp"
echo "Installed grasp $tag in $bin"
case ":$PATH:" in *":$bin:"*) ;; *) echo "Add $bin to your PATH to run it by name." ;; esac
echo "Next: try grasp scan in a repository"
