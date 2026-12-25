#!/usr/bin/env bash
# render.sh <version> <SHA256SUMS> <template>, prints the template with the version and each release file's hash.
set -euo pipefail
args=(-e "s|{{VERSION}}|$1|g")
while read -r hash file; do args+=(-e "s|{{${file#werkright-}}}|$hash|g"); done < "$2"
out=$(sed "${args[@]}" "$3")
if grep -q '{{' <<< "$out"; then echo "no value for: $(grep -o '{{[^}]*}}' <<< "$out" | sort -u | xargs)" >&2; exit 1; fi
printf '%s\n' "$out"
