#!/bin/sh
# test.sh <version> [<address of the release's files>], installs the package, then asks its source, then removes it. In a container.
set -ex
version=$1 files=${2:-https://github.com/werkright/werkright-agent/releases/download/v$1}
if command -v apt-get; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq && apt-get install -y -qq curl ca-certificates
  curl -fsSLO "$files/werkright-linux-x64.deb"
  apt-get install -y ./werkright-linux-x64.deb
  werkright --version | grep -F "$version"
  apt-get update 2>&1 | tee /tmp/said
  ! grep -E '^(W|E):' /tmp/said
  apt-cache policy werkright | grep -F packages.werkright.com
  apt-get install -y --reinstall werkright
  apt-get remove -y werkright && apt-get update 2>&1 | tee /tmp/said
  ! grep -E '^(W|E):' /tmp/said
  apt-get purge -y werkright
  [ ! -e /usr/share/keyrings/werkright.gpg ] && [ ! -e /etc/apt/sources.list.d/werkright.sources ]
else
  curl -fsSLO "$files/werkright-linux-x64.rpm"
  dnf install -y ./werkright-linux-x64.rpm
  werkright --version | grep -F "$version"
  # Without an answer to any question, as a timer would run it. 100 stands for updates of other packages.
  dnf check-update < /dev/null || [ $? = 100 ]
  dnf reinstall -y werkright
  dnf repoquery --repo werkright werkright | grep -F "$version"
fi
