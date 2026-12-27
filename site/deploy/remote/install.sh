# Runs as the assh user. $1: directory holding units/.
set -eu
src=$1
node=v26.15.1
node_sha=1866b4e5a0116e006cdffd40c32980429760613406df18fa5e8900efd0a662cd
cloudflared=2026.12.2
cloudflared_sha=758796d8fdea3c095a6899865e50a7a80b99d12d63a6e0e881ac14dcb1da51c2

# fetch URL SHA256 FILE: download, and keep the file only if the digest matches.
fetch() {
	curl -fsSL -o "$3.part" "$1"
	echo "$2  $3.part" | sha256sum -c --quiet
	mv -f "$3.part" "$3"
}

mkdir -p ~/.local/bin ~/.config/systemd/user ~/site/releases
install -d -m 700 ~/.config/assh-site

if [ "$(~/.local/node/bin/node --version 2>/dev/null || true)" != "$node" ]; then
	tmp=$(mktemp -d)
	fetch "https://nodejs.org/dist/$node/node-$node-linux-x64.tar.gz" "$node_sha" "$tmp/node.tar.gz"
	rm -rf ~/.local/node.new ~/.local/node.old
	mkdir ~/.local/node.new
	tar -xzf "$tmp/node.tar.gz" -C ~/.local/node.new --strip-components=1
	# The old Node stays until the new one is in place.
	if [ -d ~/.local/node ]; then mv ~/.local/node ~/.local/node.old; fi
	if ! mv ~/.local/node.new ~/.local/node; then
		[ ! -d ~/.local/node.old ] || mv ~/.local/node.old ~/.local/node
		echo 'could not put the new Node in place; kept the old one' >&2
		exit 1
	fi
	rm -rf ~/.local/node.old "$tmp"
fi

if ! ~/.local/bin/cloudflared --version 2>/dev/null | grep -q "version $cloudflared "; then
	fetch "https://github.com/cloudflare/cloudflared/releases/download/$cloudflared/cloudflared-linux-amd64" \
		"$cloudflared_sha" ~/.local/bin/cloudflared.new
	chmod 755 ~/.local/bin/cloudflared.new && mv -f ~/.local/bin/cloudflared.new ~/.local/bin/cloudflared
fi

install -m 644 "$src"/units/*.service ~/.config/systemd/user/
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
systemctl --user daemon-reload
systemctl --user enable assh-site.service assh-tunnel.service
if [ -s ~/.config/assh-site/tunnel-token ]; then
	systemctl --user restart assh-tunnel.service
else
	echo 'no tunnel token yet: write it to ~/.config/assh-site/tunnel-token (mode 0600)'
fi
echo "node $(~/.local/node/bin/node --version), $(~/.local/bin/cloudflared --version)"
