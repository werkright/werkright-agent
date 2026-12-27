#!/bin/sh
# Some versions of Claude Desktop unpack a bundle without the permission to run its files.
cd "$(dirname "$0")" || exit 1
case "$(uname -s)" in
  Darwin) bin=werkright-macos ;;
  *) bin=werkright-linux ;;
esac
[ -x "$bin" ] || chmod +x "$bin"
exec "./$bin" "$@"
