#!/bin/sh
# Starts Mediarr in the container as the user and group PUID and PGID, with the file mode mask
# UMASK, so that files it writes in /config and in the media folders belong to the same user
# as the rest of the library.
#
#   PUID        user id the server runs as             (default 1000)
#   PGID        group id the server runs as            (default 1000)
#   UMASK       file mode mask, in octal               (default 002: group-writable files)
#   EXTRA_GIDS  more group ids, separated by commas, for example a group that owns the media
#
# When the container is started as another user already (docker run --user), that user is
# kept and only UMASK applies.
set -eu

PUID="${PUID:-1000}"
PGID="${PGID:-1000}"
UMASK="${UMASK:-002}"
EXTRA_GIDS="${EXTRA_GIDS:-}"
DATA_DIR="${MEDIARR_DATA_DIR:-/config}"

fail() {
    echo "mediarr-entrypoint: $*" >&2
    exit 1
}

is_number() {
    case "$1" in
        '' | *[!0-9]*) return 1 ;;
        *) return 0 ;;
    esac
}

case "$UMASK" in
    '' | *[!0-7]*) fail "UMASK must be an octal mask such as 002 or 022, not '$UMASK'" ;;
esac
umask "$UMASK"

# Options and subcommands of the server are given to it; any other command (a shell, for
# example) is run as it is, as the same user.
if [ "$#" -eq 0 ]; then
    set -- /usr/local/bin/mediarr
else
    case "$1" in
        -* | migrate | lift-safe-mode | help) set -- /usr/local/bin/mediarr "$@" ;;
        mediarr) shift; set -- /usr/local/bin/mediarr "$@" ;;
    esac
fi

if [ "$(id -u)" != "0" ]; then
    exec "$@"
fi

is_number "$PUID" || fail "PUID must be a number, not '$PUID'"
is_number "$PGID" || fail "PGID must be a number, not '$PGID'"
[ "$PUID" != "0" ] || echo "mediarr-entrypoint: PUID is 0, so Mediarr runs as root" >&2

groups="$PGID"
if [ -n "$EXTRA_GIDS" ]; then
    for gid in $(echo "$EXTRA_GIDS" | tr ',' ' '); do
        is_number "$gid" || fail "EXTRA_GIDS holds '$gid', which is not a group id"
        groups="$groups,$gid"
    done
fi

# The data directory is Mediarr's own. It is made if missing and, when it does not belong to
# PUID yet (a fresh volume), handed to PUID:PGID. Nothing below it is touched: after a change
# of PUID, change the owner of the existing files yourself.
mkdir -p "$DATA_DIR"
if [ "$(stat -c %u "$DATA_DIR")" != "$PUID" ]; then
    chown "$PUID:$PGID" "$DATA_DIR"
fi

exec setpriv --reuid="$PUID" --regid="$PGID" --groups="$groups" --inh-caps=-all -- "$@"
