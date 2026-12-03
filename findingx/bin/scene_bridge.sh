#!/system/bin/sh
# Scene -> FindingX root bridge.
# Scene custom commands can call this script with a controlled key/value pair.

DATA=/data/adb/findingx
OVERRIDE="$DATA/scene.override.conf"
TMP="$OVERRIDE.tmp.$$"

die() { echo "scene_bridge: $*" >&2; exit 1; }

valid_key() {
    case "$1" in
        PROFILE|LEVEL|TARGET_FPS|ENABLE_GPU_POLICY|ENABLE_GPU_EVENTS|GPU_GUARD|SCENE_AUTO|TOUCH_BOOST|SF_COMPAT) return 0 ;;
    esac
    return 1
}

valid_value() {
    case "$1" in
        *[!A-Za-z0-9_.+-]*) return 1 ;;
    esac
    [ -n "$1" ]
}

write_pair() {
    K=$1
    V=$2
    valid_key "$K" || die "unsupported key: $K"
    valid_value "$V" || die "invalid value"
    mkdir -p "$DATA" || die "cannot create data directory"
    : > "$TMP" || die "cannot create temporary file"
    if [ -f "$OVERRIDE" ]; then
        while IFS= read -r line || [ -n "$line" ]; do
            case "$line" in
                "$K"=*) ;;
                *) printf '%s\n' "$line" >> "$TMP" ;;
            esac
        done < "$OVERRIDE"
    fi
    printf '%s=%s\n' "$K" "$V" >> "$TMP"
    mv "$TMP" "$OVERRIDE" || die "cannot replace override file"
    chmod 600 "$OVERRIDE"
    printf 'ok: %s=%s\n' "$K" "$V"
}

case "$1" in
    set)
        [ $# -eq 3 ] || die "usage: scene_bridge.sh set KEY VALUE"
        write_pair "$2" "$3"
        ;;
    clear)
        rm -f "$OVERRIDE"
        echo "ok: scene override cleared"
        ;;
    status)
        if [ -f "$OVERRIDE" ]; then cat "$OVERRIDE"; else echo "scene override: none"; fi
        ;;
    *)
        die "usage: scene_bridge.sh set KEY VALUE | clear | status"
        ;;
esac
