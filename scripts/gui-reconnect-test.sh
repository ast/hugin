#!/bin/sh
# Checks that hugin-gtk outlives its engine: an engine on a QUIC port of
# this machine is started, killed and started again while the client runs
# in a headless sway, and the client must be back with it by itself. Then
# the client is told to go to another engine, and must be found there.
# Nothing appears on the real desktop, no sound is played, and neither
# the user's key nor the user's list of known engines is touched.
#
#   scripts/gui-reconnect-test.sh [DIR]
#
# Run from the repository root inside the dev shell, after `cargo build`.
# With a directory, screenshots are saved there: with the engine, without
# it, with it again, and with the other engine.
set -eu

# A session bus of its own, for telling the client what to do.
if [ -z "${HUGIN_BACK_INNER:-}" ]; then
    HUGIN_BACK_INNER=1 exec dbus-run-session -- "$0" "$@"
fi

shots=${1:-}
sway=$(nix build --no-link --print-out-paths nixpkgs#sway)/bin/sway
grim=$(nix build --no-link --print-out-paths nixpkgs#grim)/bin/grim

runtime=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/hugin-back.XXXXXX")
cleanup() {
    kill $gtk_pid $sway_pid $engine_pid $other_pid 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$runtime"
}
gtk_pid= sway_pid= engine_pid= other_pid=
trap cleanup EXIT

export XDG_RUNTIME_DIR=$runtime
export XDG_CONFIG_HOME=$runtime/config
export XDG_CACHE_HOME=$runtime/cache
export XDG_STATE_HOME=$runtime/state
unset WAYLAND_DISPLAY DISPLAY SWAYSOCK
printf 'output HEADLESS-1 mode --custom 1280x720\ndefault_border none\n' > "$runtime/sway.conf"

port=$((20000 + $$ % 20000))
engine=quic:127.0.0.1:$port
# The script's own look at the engines trusts them unasked, and keeps
# what it knows apart from the client's, which is to ask.
hugin_ctl() {
    XDG_CONFIG_HOME=$runtime/ctl-config target/debug/hugin-ctl --accept-new "$@"
}
ctl="hugin_ctl -c $engine"

start_engine() {
    target/debug/hugind --listen "$engine" --allow-anyone --device sim 2>> "$runtime/hugind.log" &
    engine_pid=$!
    for _ in $(seq 1 50); do
        $ctl ping --count 1 > /dev/null 2>&1 && return
        sleep 0.1
    done
    echo "FAIL: the engine did not start"; cat "$runtime/hugind.log"; exit 1
}

shot() {
    [ -z "$shots" ] || { mkdir -p "$shots"; "$grim" "$shots/$1.png"; }
}

# Whether the engine has the client among those connected.
client_is_there() {
    $ctl stats 2> /dev/null | grep -q hugin-gtk
}

start_engine
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 "$sway" -c "$runtime/sway.conf" > "$runtime/sway.log" 2>&1 &
sway_pid=$!
for _ in $(seq 1 50); do
    [ -S "$runtime/wayland-1" ] && break
    sleep 0.1
done
export WAYLAND_DISPLAY=wayland-1
GDK_BACKEND=wayland target/debug/hugin-gtk --instance "back$$" \
    --connect "$engine" --no-audio --offline 2> "$runtime/gtk.log" &
gtk_pid=$!
sleep 4
# An engine not met before is asked about, and not connected to unasked.
client_is_there && { echo "FAIL: the client trusted an engine it had not met"; exit 1; }
shot 0-asking
# The answer names the key: one about another key changes nothing.
gapplication action "se.hugin.Gtk.back$$" engine-trust "'SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA'"
sleep 2
client_is_there && { echo "FAIL: the client trusted an engine on an answer about another key"; exit 1; }
# What the engine says of itself when it starts.
fingerprint=$(grep -o 'SHA256:[A-Za-z0-9+/]*' "$runtime/hugind.log" | head -n 1)
gapplication action "se.hugin.Gtk.back$$" engine-trust "'$fingerprint'"
for _ in $(seq 1 50); do
    client_is_there && break
    sleep 0.1
done
client_is_there || { echo "FAIL: the client did not connect when told to trust"; cat "$runtime/gtk.log"; exit 1; }
echo "ok: the client asked before it trusted the engine"
sleep 2
shot 1-connected

kill "$engine_pid"; wait "$engine_pid" 2> /dev/null || true
sleep 3
kill -0 "$gtk_pid" 2> /dev/null || { echo "FAIL: the client died with its engine"; exit 1; }
shot 2-lost

start_engine
for _ in $(seq 1 150); do
    client_is_there && break
    sleep 0.1
done
client_is_there || { echo "FAIL: the client did not come back"; cat "$runtime/gtk.log"; exit 1; }
sleep 3
shot 3-back
echo "ok: the client came back to its engine"

# Another engine, and the client sent there by its `engine` action.
other=quic:127.0.0.1:$((port + 1))
target/debug/hugind --listen "$other" --allow-anyone --device sim,center=14100000 2>> "$runtime/other.log" &
other_pid=$!
sleep 1
gapplication action "se.hugin.Gtk.back$$" engine "'$other'"
sleep 2
gapplication action "se.hugin.Gtk.back$$" engine-trust "'$(grep -o 'SHA256:[A-Za-z0-9+/]*' "$runtime/other.log" | head -n 1)'"
there=
for _ in $(seq 1 100); do
    if hugin_ctl -c "$other" stats 2> /dev/null | grep -q hugin-gtk; then
        there=1; break
    fi
    sleep 0.1
done
[ -n "$there" ] || { echo "FAIL: the client did not go to the other engine"; cat "$runtime/gtk.log"; exit 1; }
sleep 1
client_is_there && { echo "FAIL: the client is still with the first engine"; exit 1; }
sleep 3
shot 4-other
echo "ok: the client went to another engine when told"
