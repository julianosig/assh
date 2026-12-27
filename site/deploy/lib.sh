# Shared by the deploy scripts; sourced, not run.

die() {
	printf '%s\n' "$*" >&2
	exit 2
}

# An SSH destination such as user@host or an alias: nothing ssh could read as
# an option and nothing a shell could expand.
check_target() {
	case $1 in
	'' | -* | *[!A-Za-z0-9@._-]*) die "invalid SSH target '$1': use USER@HOST or an alias (letters, digits, @ . _ -)" ;;
	esac
}
