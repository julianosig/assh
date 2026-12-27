#!/bin/sh
# Installs pinned Node and cloudflared for the `assh` user and its two user
# services. Safe to run again.  deploy/setup.sh assh@HOST
set -eu
here=$(dirname "$0")
. "$here/lib.sh"

[ $# -eq 1 ] || die 'usage: setup.sh TARGET'
check_target "$1"
cd "$here"
COPYFILE_DISABLE=1 tar -cf - remote/install.sh units |
	ssh -- "$1" 'tmp=$(mktemp -d) && tar -xf - -C "$tmp" && sh "$tmp/remote/install.sh" "$tmp"; status=$?; rm -rf "$tmp"; exit $status'
