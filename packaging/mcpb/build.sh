#!/usr/bin/env bash
# build.sh <version> <folder with the release archives> <output file>, one bundle for macOS, Windows and Linux.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); from=$(realpath "$2"); out=$(realpath -m "$3")
dir=$(mktemp -d); mkdir -p "$dir/server" "$dir/mcpb-resources"
cp "$here/icon.png" "$here/../../LICENSE" "$dir/"
sed "s|{{VERSION}}|$1|" "$here/manifest.json" > "$dir/manifest.json"
# Claude picks the text by the system's language, with and without the country.
for l in de de-DE de-AT de-CH; do cp "$here/mcpb-resources/de.json" "$dir/mcpb-resources/$l.json"; done
cp "$here/start.sh" "$dir/server/"
tar xzf "$from/werkright-linux-x64.tar.gz" -O werkright > "$dir/server/werkright-linux"
for cpu in arm64 x64; do tar xzf "$from/werkright-macos-$cpu.tar.gz" -O werkright > "$dir/$cpu"; done
llvm-lipo -create "$dir/arm64" "$dir/x64" -output "$dir/server/werkright-macos"
rm "$dir/arm64" "$dir/x64"
unzip -p "$from/werkright-windows-x64.zip" werkright.exe > "$dir/server/werkright.exe"
chmod 755 "$dir"/server/*
npx --yes @anthropic-ai/mcpb@2.1.2 validate "$dir/manifest.json"
npx --yes @anthropic-ai/mcpb@2.1.2 pack "$dir" "$out"
