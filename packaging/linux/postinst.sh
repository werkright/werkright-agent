#!/bin/sh
# apt still needs the key after a remove, only a purge takes the source away. So the key is not one of the package's files.
[ "$1" = configure ] && install -D -m 644 /usr/share/werkright/werkright.gpg /usr/share/keyrings/werkright.gpg
exit 0
