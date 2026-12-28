#!/usr/bin/env bash
# site.sh <folder with the .deb and .rpm files of the kept releases> <version> <site folder>
# Builds packages.werkright.com. The .rpm files are signed already, signing one again would change its hash.
set -euo pipefail
in=$(realpath "$1") version=$2 here=$(realpath "$(dirname "$0")")
mkdir -p "$3/deb/pool" "$3/rpm" && cd "$3"
cp "$here"/werkright.{asc,gpg,sources,repo} .
printf '%s\n' "$version" > latest
echo '<!doctype html><meta charset="utf-8"><title>werkright packages</title><meta http-equiv="refresh" content="0; url=https://werkright.com/get-agent"><a href="https://werkright.com/get-agent">werkright agent</a>' > index.html

# apt-ftparchive tells the architecture by the usual file name.
find "$in" -name '*.deb' | while read -r file; do
  cp "$file" "deb/pool/werkright_$(dpkg-deb -f "$file" Version)_$(dpkg-deb -f "$file" Architecture).deb"
done
cd deb
for arch in amd64 arm64; do
  dir=dists/stable/main/binary-$arch
  mkdir -p "$dir/by-hash/SHA256"
  apt-ftparchive --arch "$arch" packages pool > "$dir/Packages"
  grep -q "^Version: $version$" "$dir/Packages"
  gzip -9kn "$dir/Packages"
  # Pages caches every file on its own, by its hash an index always fits the Release file.
  for file in Packages Packages.gz; do cp "$dir/$file" "$dir/by-hash/SHA256/$(sha256sum < "$dir/$file" | cut -d' ' -f1)"; done
done
cat > /tmp/release.conf <<'EOF'
APT::FTPArchive::Release {
  Origin "werkright"; Label "werkright"; Suite "stable"; Codename "stable";
  Components "main"; Architectures "amd64 arm64"; Acquire-By-Hash "yes";
}
EOF
apt-ftparchive -c /tmp/release.conf release dists/stable > /tmp/Release
mv /tmp/Release dists/stable/Release
gpg --batch --yes --clearsign -o dists/stable/InRelease dists/stable/Release
gpg --batch --yes -abs -o dists/stable/Release.gpg dists/stable/Release

cd ../rpm
find "$in" -name '*.rpm' | while read -r file; do cp "$file" "$(rpm -qp --nosignature --qf '%{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}.rpm' "$file")"; done
createrepo_c -q .
