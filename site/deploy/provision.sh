#!/bin/sh
# Creates the unprivileged `assh` user on a Debian server, keeps its user
# services running without a login, and lets one public key log in as it.
# Run once, as root:  deploy/provision.sh root@HOST ~/.ssh/id_ed25519.pub
set -eu
here=$(dirname "$0")
. "$here/lib.sh"

[ $# -eq 2 ] || die 'usage: provision.sh ROOT_TARGET PUBLIC_KEY_FILE'
check_target "$1"
[ -r "$2" ] || die "cannot read $2"
key=$(cut -d' ' -f1,2 <"$2")
case $key in
'ssh-ed25519 '* | 'ecdsa-sha2-nistp'* | 'ssh-rsa '*) ;;
*) die "not an OpenSSH public key: $2" ;;
esac
# Type and base64 only, so the key is safe inside the quoted remote argument.
case $key in *[!A-Za-z0-9+/=\ -]*) die "unexpected characters in $2" ;; esac

ssh -- "$1" "sh -s -- '$key'" <"$here/remote/provision.sh"
