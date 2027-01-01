#!/system/bin/sh
# Module uninstall cleanup -> Rust static binary `bin/opluschargeboost uninstall`
case "$0" in
    */*) _udir=${0%/*} ;;
    *)   _udir=. ;;
esac
MODDIR=$(cd "$_udir" 2>/dev/null && pwd)
[ -n "$MODDIR" ] || MODDIR=/data/adb/modules/opluschargeboost
export MODDIR
[ -x "$MODDIR/bin/opluschargeboost" ] && exec "$MODDIR/bin/opluschargeboost" uninstall
exit 0
