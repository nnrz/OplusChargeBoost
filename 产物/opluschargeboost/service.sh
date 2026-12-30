#!/system/bin/sh
# Boot daemon wrapper -> Rust static binary `bin/opluschargeboost service`
case "$0" in
    */*) _sdir=${0%/*} ;;
    *)   _sdir=. ;;
esac
MODDIR=$(cd "$_sdir" 2>/dev/null && pwd)
[ -n "$MODDIR" ] || MODDIR=/data/adb/modules/opluschargeboost
MODDIR=${MODDIR%/}
[ -n "$MODDIR" ] || MODDIR=/
export PATH="/system/bin:/vendor/bin:/data/adb/ksu/bin:/data/adb/magisk:$PATH"
export MODDIR
export LOG_DIR="$MODDIR/logs"
export CONF="$MODDIR/opluschargeboost.conf"
exec "$MODDIR/bin/opluschargeboost" service
