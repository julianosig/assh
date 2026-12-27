#!/bin/sh
# Checks and builds the site, ships it as a new release to the `assh` user
# and switches to it, rolling back if it does not answer.
#   deploy/deploy.sh assh@HOST
set -eu
here=$(dirname "$0")
. "$here/lib.sh"

[ $# -eq 1 ] || die 'usage: deploy.sh TARGET'
check_target "$1"
cd "$here/.."
npm ci
npm run check
stamp=$(date -u +%Y%m%d%H%M%S)
# Only digits go into the remote command besides fixed text.
COPYFILE_DISABLE=1 tar -czf - build server.js server/headers.js package.json deploy/remote/activate.sh |
	ssh -- "$1" "mkdir -p ~/site/releases/$stamp && tar -xzf - -C ~/site/releases/$stamp && sh ~/site/releases/$stamp/deploy/remote/activate.sh $stamp"
