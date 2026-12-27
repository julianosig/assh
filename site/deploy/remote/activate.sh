# Runs as the assh user. Points ~/site/current at release $1, restarts the
# site and checks that it answers; otherwise goes back to the previous
# release and restarts that one. Keeps the five newest releases.
set -eu
root=${ASSH_SITE_ROOT:-$HOME/site}
tries=${ASSH_SITE_TRIES:-20}
wait=${ASSH_SITE_WAIT:-0.5}
url=http://127.0.0.1:${ASSH_SITE_PORT:-4310}/
release=${1:-}

case $release in '' | *[!0-9]*) echo "release must be digits: '$release'" >&2 && exit 2 ;; esac
[ -d "$root/releases/$release" ] || { echo "no release $release" >&2 && exit 2; }
previous=$(readlink "$root/current" 2>/dev/null || true)
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"

healthy() {
	i=0
	while [ "$i" -lt "$tries" ]; do
		curl -fsS --max-time 5 -o /dev/null "$url" 2>/dev/null && return 0
		i=$((i + 1))
		sleep "$wait"
	done
	return 1
}

# Called inside conditionals, where set -e does not apply: fail explicitly.
go_live() {
	ln -sfn "$1" "$root/current" || return 1
	systemctl --user restart assh-site.service || return 1
	healthy
}

prune() {
	live=$(readlink "$root/current")
	ls -1 "$root/releases" | sort -r | tail -n +6 | while read -r old; do
		[ "releases/$old" = "$live" ] || rm -rf "${root:?}/releases/$old"
	done
}

if go_live "releases/$release"; then
	prune
	echo "live: $release"
	exit 0
fi
echo "release $release did not answer on $url" >&2
if [ -n "$previous" ] && go_live "$previous"; then
	echo "rolled back to $previous" >&2
elif [ -n "$previous" ]; then
	echo "rollback to $previous did not answer either" >&2
fi
exit 1
