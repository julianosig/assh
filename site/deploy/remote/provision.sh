# Runs as root on the server. $1: the public key allowed to log in as assh.
set -eu
id assh >/dev/null 2>&1 || useradd --create-home --user-group --shell /bin/bash assh
loginctl enable-linger assh
install -d -m 700 -o assh -g assh /home/assh/.ssh
keys=/home/assh/.ssh/authorized_keys
touch "$keys"
grep -qxF "$1" "$keys" || printf '%s\n' "$1" >>"$keys"
chown assh:assh "$keys"
chmod 600 "$keys"
echo 'user assh ready'
