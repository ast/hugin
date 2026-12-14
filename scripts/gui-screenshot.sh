#!/bin/sh
# Runs hugind (with the simulator, by default) and hugin-gtk inside a headless sway, and
# saves a screenshot. Nothing appears on the real desktop and no sound is
# played.
#
#   scripts/gui-screenshot.sh OUTPUT.png [hugin-gtk arguments...]
#
# Run from the repository root inside the dev shell, after `cargo build`.
# WAIT sets the seconds to let the waterfall fill before the shot (default 6).
# DEVICE selects the receiver (default "sim"), e.g. DEVICE=airspyhf.
set -eu

out=${1:?usage: gui-screenshot.sh OUTPUT.png [hugin-gtk arguments...]}
shift

sway=$(nix build --no-link --print-out-paths nixpkgs#sway)/bin/sway
grim=$(nix build --no-link --print-out-paths nixpkgs#grim)/bin/grim

# Socket paths are limited to about 100 characters, so this has to be short.
runtime=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/hugin-shot.XXXXXX")
cleanup() {
    kill $gtk_pid $sway_pid $engine_pid 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$runtime"
}
gtk_pid= sway_pid= engine_pid=
trap cleanup EXIT

export XDG_RUNTIME_DIR=$runtime
# The client's saved settings are left alone: it starts as on first use.
export XDG_CONFIG_HOME=$runtime/config
# Nothing fetched earlier is shown, unless HUGIN_CACHE names a cache
# directory to show from; nothing is fetched either, unless ONLINE is set.
# SCREEN is the size of the screen, 1280x720 if not given.
export XDG_CACHE_HOME=${HUGIN_CACHE:-$runtime/cache}
# The log of signals seen is this run's own.
export XDG_DATA_HOME=$runtime/data
unset WAYLAND_DISPLAY DISPLAY SWAYSOCK
printf 'output HEADLESS-1 mode --custom %s\ndefault_border none\n' "${SCREEN:-1280x720}" > "$runtime/sway.conf"

# LOCATION says where the receiver is, for what depends on the place.
target/debug/hugind --listen "unix:$runtime/hugind.sock" --device "${DEVICE:-sim}" \
    ${LOCATION:+--location "$LOCATION"} 2> "$runtime/hugind.log" &
engine_pid=$!
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 "$sway" -c "$runtime/sway.conf" > "$runtime/sway.log" 2>&1 &
sway_pid=$!
for _ in $(seq 1 50); do
    [ -S "$runtime/wayland-1" ] && [ -S "$runtime/hugind.sock" ] && break
    sleep 0.1
done

export WAYLAND_DISPLAY=wayland-1
# Under a name of its own: started as itself it would only bring up a
# hugin-gtk already running on the desktop, and show nothing here.
offline=--offline
[ -z "${ONLINE:-}" ] || offline=
GDK_BACKEND=wayland target/debug/hugin-gtk --instance "shot$$" \
    --connect "unix:$runtime/hugind.sock" --no-audio $offline "$@" &
gtk_pid=$!
sleep "${WAIT:-6}"
"$grim" "$out"
echo "saved $out"
