#!/system/bin/sh
# Boot-early stale state cleanup -> Rust static binary `bin/opluschargeboost post-fs-data`
case "$0" in
    */*) _pdir=${0%/*} ;;
    *)   _pdir=. ;;
esac
MODDIR=$(cd "$_pdir" 2>/dev/null && pwd)
[ -n "$MODDIR" ] || MODDIR=/data/adb/modules/opluschargeboost
export MODDIR
[ -x "$MODDIR/bin/opluschargeboost" ] && exec "$MODDIR/bin/opluschargeboost" post-fs-data
exit 0
