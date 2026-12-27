# Runs as root on the server. $1: the public key allowed to log in as assh.
set -eu
id assh >/dev/null 2>&1 || useradd --create-home --user-group --shell /bin/bash assh
loginctl enable-linger assh
# Everything inside the home is done as assh, so a link planted there can
# only reach what assh could reach anyway.
runuser -u assh -- sh -c '
	set -eu
	umask 077
	keys=~/.ssh/authorized_keys
	for path in ~/.ssh "$keys"; do
		if [ -L "$path" ]; then
			echo "$path is a link; refusing to follow it" >&2
			exit 1
		fi
	done
	mkdir -p ~/.ssh
	chmod 700 ~/.ssh
	touch "$keys"
	chmod 600 "$keys"
	grep -qxF "$1" "$keys" || printf "%s\n" "$1" >>"$keys"
' sh "$1"
echo 'user assh ready'
