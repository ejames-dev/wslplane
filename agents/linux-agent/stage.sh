# Invoked with sh -c. Both destination and expected length come from the host.
set -eu
umask 077
tmp=$(mktemp "$1.XXXXXXXXXX")
trap 'rm -f "$tmp"' EXIT
cat > "$tmp"
if [ "$(wc -c < "$tmp")" -ne "$2" ]; then
    echo "Incomplete collector transfer; previous executable left unchanged." >&2
    exit 1
fi
chmod 700 "$tmp"
if [ ! -x "$tmp" ]; then
    echo "Cannot execute the collector in /tmp. Check permissions and the noexec mount option." >&2
    exit 1
fi
mv -fT "$tmp" "$1"
