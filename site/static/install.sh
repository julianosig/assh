#!/bin/sh
# Installs assh into ~/.local/bin, without sudo:
#   curl -fsSL https://assh.space/install.sh | sh
# Downloads the latest release for this computer and checks its SHA-256
# against the release's SHA256SUMS before putting it in place.
set -eu

repo=https://github.com/julianosig/assh
base=${ASSH_DOWNLOAD_URL:-$repo/releases/latest/download}
dir=${ASSH_INSTALL_DIR:-$HOME/.local/bin}

fail() {
	printf 'assh: %s\n' "$*" >&2
	exit 1
}

asset_for() {
	case "$(uname -s)-$(uname -m)" in
	Darwin-arm64) echo assh-macos-arm64 ;;
	Linux-x86_64 | Linux-amd64) echo assh-linux-x86_64 ;;
	*) fail "no build for $(uname -s) $(uname -m) yet; see $repo" ;;
	esac
}

sha256() {
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$1" | cut -d' ' -f1
	elif command -v shasum >/dev/null 2>&1; then
		shasum -a 256 "$1" | cut -d' ' -f1
	else
		fail 'sha256sum or shasum is needed to check the download'
	fi
}

# Everything runs from here, so a script cut short by the network does nothing.
main() {
	command -v curl >/dev/null 2>&1 || fail 'curl is needed'
	asset=$(asset_for)
	tmp=$(mktemp -d)
	trap 'rm -rf "$tmp"' EXIT
	printf 'Downloading %s...\n' "$asset"
	curl -fsSL -o "$tmp/$asset" "$base/$asset" || fail "could not download $base/$asset"
	curl -fsSL -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" || fail 'could not download SHA256SUMS'
	expected=$(grep " $asset\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)
	[ -n "$expected" ] || fail "SHA256SUMS lists no $asset"
	[ "$(sha256 "$tmp/$asset")" = "$expected" ] || fail 'checksum mismatch; nothing was installed'

	mkdir -p "$dir"
	# A new file renamed over the old name: an existing link is replaced, not followed.
	cp "$tmp/$asset" "$dir/.assh.new"
	chmod 755 "$dir/.assh.new"
	mv -f "$dir/.assh.new" "$dir/assh"
	printf '%s installed in %s\n' "$("$dir/assh" --version)" "$dir/assh"

	case ":$PATH:" in
	*":$dir:"*) echo 'Run: assh' ;;
	*) printf 'Run: %s\n(add %s to your PATH to type just assh)\n' "$dir/assh" "$dir" ;;
	esac
}

main "$@"
