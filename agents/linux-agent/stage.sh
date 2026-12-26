# Invoked with sh -c. Both destination and expected length come from the host.
set -eu
umask 077
tmp=$(mktemp "$1.XXXXXXXXXX")
trap 'rm -f "$tmp"' EXIT
cat > "$tmp"
[ "$(wc -c < "$tmp")" -eq "$2" ]
chmod 700 "$tmp"
mv -fT "$tmp" "$1"
