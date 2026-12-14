#!/bin/sh
# Drives a running hugin-gtk through its actions over D-Bus, as a script
# would, and checks what came of it from the engine's side. Engine,
# simulator and client run in a headless sway with a session bus of their
# own; nothing appears on the real desktop and no sound is played.
#
#   scripts/gui-actions-test.sh [DIRECTORY FOR SCREENSHOTS]
#
# Run from the repository root inside the dev shell, after `cargo build`.
set -eu

if [ -z "${HUGIN_ACTIONS_INNER:-}" ]; then
    # Again, inside a session bus that lasts as long as this script.
    # The bus's own chatter is of no interest.
    HUGIN_ACTIONS_INNER=1 exec dbus-run-session -- "$0" "$@" 2>/dev/null
fi
exec 2>&1

shots=${1:-}
sway=$(nix build --no-link --print-out-paths nixpkgs#sway)/bin/sway
grim=$(nix build --no-link --print-out-paths nixpkgs#grim)/bin/grim

runtime=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/hugin-act.XXXXXX")
gtk_pid= sway_pid= engine_pid= second_pid=
cleanup() {
    kill $gtk_pid $second_pid $sway_pid $engine_pid 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$runtime"
}
trap cleanup EXIT

export XDG_RUNTIME_DIR=$runtime
export XDG_CONFIG_HOME=$runtime/config
# Nothing fetched earlier is shown, unless HUGIN_CACHE names a cache
# directory to show from, and nothing is fetched. SCREEN is the size of
# the screen, for screenshots of more than fits on 1280x720.
export XDG_CACHE_HOME=${HUGIN_CACHE:-$runtime/cache}
# The log of signals seen is this run's own.
export XDG_DATA_HOME=$runtime/data
unset WAYLAND_DISPLAY DISPLAY SWAYSOCK
printf 'output HEADLESS-1 mode --custom %s\ndefault_border none\n' "${SCREEN:-1280x720}" > "$runtime/sway.conf"

socket="unix:$runtime/hugind.sock"
target/debug/hugind --listen "$socket" --device sim 2> "$runtime/hugind.log" &
engine_pid=$!
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 "$sway" -c "$runtime/sway.conf" > "$runtime/sway.log" 2>&1 &
sway_pid=$!
for _ in $(seq 1 50); do
    [ -S "$runtime/wayland-1" ] && [ -S "$runtime/hugind.sock" ] && break
    sleep 0.1
done
export WAYLAND_DISPLAY=wayland-1 GDK_BACKEND=wayland

client() { target/debug/hugin-gtk --connect "$socket" --no-audio --offline "$@"; }
ctl() { target/debug/hugin-ctl --connect "$socket" "$@"; }
act() { gapplication action se.hugin.Gtk "$@"; sleep 0.4; }
channel() { ctl channel list | head -1; }

failed=0
# expect WHAT PATTERN: the channel as the engine has it must match.
expect() {
    now=$(channel)
    case "$now" in
        *"$2"*) echo "ok    $1" ;;
        *) echo "FAIL  $1: wanted '$2' in '$now'"; failed=1 ;;
    esac
}
shot() { [ -z "$shots" ] || "$grim" "$shots/$1.png"; }

client --tune 7180000 2> "$runtime/gtk.log" &
gtk_pid=$!
sleep 4

# (`gapplication list-actions` wants an installed desktop file; this does not.)
actions_of() {
    gdbus call --session --dest "$1" --object-path "/$(echo "$1" | tr . /)" \
        --method org.gtk.Actions.List | tr ',' '\n'
}
listed=$(actions_of se.hugin.Gtk | wc -l)
[ "$listed" -ge 30 ] && echo "ok    $listed actions listed over D-Bus" || { echo "FAIL  only $listed actions listed"; failed=1; }
expect "started tuned"              "7180000 Hz  hugin.demod.usb"

act tune 7100500.0;                 expect "tune"                "7100500 Hz"
act tune-step 100;                  expect "tune-step up"        "7100600 Hz"
# A negative number has to be told apart from an option.
act tune-step "int32 -1000"
                                    expect "tune-step lands on multiples" "7100000 Hz"
act mode "'cw'";                    expect "mode by short name"  "hugin.demod.cw"
act mode-next;                      expect "mode-next goes round" "hugin.demod.am"
act mode "'hugin.demod.usb'";       expect "mode by id"          "hugin.demod.usb"
act preset "'2.4k'";                expect "preset"              "passband +200..+2600"
act preset-wider;                   expect "preset-wider"        "passband +150..+2850"
act preset-narrower; act preset-narrower
                                    expect "preset-narrower twice" "passband +300..+2100"
act preset-narrower;                expect "narrowest stays"     "passband +300..+2100"
act channel-param-step "('high_cut', 4)"
                                    expect "channel-param-step"  "passband +300..+2300"
act channel-param "('low_cut', '100')"
                                    expect "channel-param"       "passband +100..+2300"

streaming() { ctl hello | grep -c "streaming: true" || true; }
act stream
[ "$(streaming)" = 0 ] && echo "ok    stream switched off" || { echo "FAIL  stream still on"; failed=1; }
act stream
[ "$(streaming)" = 1 ] && echo "ok    stream switched on again" || { echo "FAIL  stream not back on"; failed=1; }

act device-param-step "('noise', 10)"
# The simulator's noise floor starts at -110 dBFS and steps by 1.
if ctl hello | tr -d ' \n' | grep -q 'Float(-100.0,)'; then
    echo "ok    device-param-step"
else
    echo "FAIL  the noise floor is not at -100 dBFS"; failed=1
fi

shot whole
act view-channel; act zoom 0.05;    shot zoomed
act view-all; act panel;            shot no-panel
act panel; act decay 0.0; act ref-step 20; act range-step "int32 -40"
shot display

# Keys are not tried here: neither a virtual keyboard nor a virtual pointer
# gets through to the client in a headless sway. `hugin-gtk --list-actions`
# shows what is bound; trying the keys takes a real keyboard.

# The menu, as the secondary button brings it up.
act mode "'usb'"; act preset "'2.7k'"; act decay 30.0
act menu; sleep 0.6; shot menu
act focus-display

# The band plan: stepping through known frequencies and bands, switching
# what is drawn, and bookmarks, which are kept in a file.
state_of() {
    gdbus call --session --dest se.hugin.Gtk --object-path /se/hugin/Gtk \
        --method org.gtk.Actions.Describe "$1"
}
act tune 7040000.0
act station-step 1;                 expect "station-step up"     "7047500 Hz"
act station-step "int32 -1";        expect "station-step down"   "7038600 Hz"
act band-step 1;                    expect "band-step up"        "7200000 Hz"
act band-step "int32 -1";           expect "band-step down"      "7000000 Hz"
state_of bands | grep -q true && echo "ok    the band strip starts shown" || { echo "FAIL  bands is not on"; failed=1; }
act bands
state_of bands | grep -q false && echo "ok    bands switched off" || { echo "FAIL  bands still on"; failed=1; }
act bands; act labels; act labels
bookmarks="$XDG_CONFIG_HOME/hugin/bookmarks.toml"
act tune 7123000.0; act bookmark-add "'test net'"
grep -q 'test net' "$bookmarks" 2>/dev/null && echo "ok    bookmark-add" || { echo "FAIL  no bookmark in $bookmarks"; failed=1; }
act tune 7100000.0; act station-step 1
                                    expect "a bookmark is a station" "7123000 Hz"
act view-all; shot plan
act bookmark-remove
grep -q 'test net' "$bookmarks" 2>/dev/null && { echo "FAIL  bookmark-remove left it"; failed=1; } || echo "ok    bookmark-remove"

# The signals the engine finds: the simulator's six stations, of which the
# strongest line of each is stepped to, to within the width of an FFT bin.
# A report comes every second.
found=$(ctl signals --seconds 2 | tail -1)
case "$found" in
    # Six stations; the lines of some are told apart, and whether those of
    # the AM station with the 1 kHz tone are, differs from report to report.
    "9 signals"|"10 signals"|"11 signals") echo "ok    the engine finds the scene's signals" ;;
    *) echo "FAIL  the engine found '$found'"; failed=1 ;;
esac
state_of signals | grep -q true && echo "ok    signals are looked for from the start" || { echo "FAIL  signals is not on"; failed=1; }
sleep 1.5
act tune 7040000.0
act signal-step 1;                  expect "signal-step up"      "70500"
act signal-step "int32 -1";         expect "signal-step down"    "70300"
act unknown-step 2;                 expect "unknown-step"        "71181"
act view-all; shot signals
act signals
state_of signals | grep -q false && echo "ok    signals switched off" || { echo "FAIL  signals still on"; failed=1; }
act signals

# Identifying the signal the channel is on. Without the catalogue, and
# fetching nothing, there is only that to say; the program carries on.
act tune 7050000.0; sleep 1.2
act identify; sleep 0.5; shot identify
expect "identify leaves the channel alone" "7050000 Hz"

# Where the receiver is, is the engine's to know.
ctl location | grep -q "not set" && echo "ok    no location to begin with" || { echo "FAIL  a location from nowhere"; failed=1; }
ctl location 57.71,11.97
ctl location | grep -q "JO57xr" && echo "ok    location set" || { echo "FAIL  location not set"; failed=1; }
sleep 0.5; shot conditions
ctl location none
ctl location | grep -q "not set" && echo "ok    location forgotten" || { echo "FAIL  location still set"; failed=1; }

# Tuning far outside the receiver's band moves the receiver, so that the
# frequency lies a quarter of the sample rate from its centre, and the view
# shows the frequency wherever it was looking before.
center() { ctl hello | grep -m1 "center_hz" | tr -d ' ,'; }
act tune 7150000.0
[ "$(center)" = "center_hz:7100000.0" ] && echo "ok    within reach the receiver stays" || { echo "FAIL  the receiver moved to $(center)"; failed=1; }
act zoom 0.2; act pan 4.0
act tune 14074000.0;                expect "tune far away"       "14074000 Hz"
sleep 0.6
[ "$(center)" = "center_hz:14266000.0" ] && echo "ok    the receiver is moved a quarter band off" || { echo "FAIL  the receiver is at $(center)"; failed=1; }
shot retuned
act tune 14100000.0
[ "$(center)" = "center_hz:14266000.0" ] && echo "ok    and stays for what is now within reach" || { echo "FAIL  the receiver moved to $(center)"; failed=1; }

# Going to a band, as a click on it in the conditions does: its middle is
# tuned, by the same rule, and the whole of it shown.
act band-at 7100000.0;              expect "band-at"             "7100000 Hz"
act band-at 21200000.0;             expect "band-at far away"    "21225000 Hz"
sleep 0.6
[ "$(center)" = "center_hz:21417000.0" ] && echo "ok    and the receiver follows" || { echo "FAIL  the receiver is at $(center)"; failed=1; }
shot band

# A second start brings up the first and goes away; another name runs beside it.
if client 2> "$runtime/second.log"; then
    grep -q "already running" "$runtime/second.log" && echo "ok    a second start defers to the first" || { echo "FAIL  second start said nothing"; failed=1; }
else
    echo "FAIL  second start failed"; failed=1
fi
client --instance two 2> "$runtime/two.log" &
second_pid=$!
sleep 3
if kill -0 $second_pid 2>/dev/null && actions_of se.hugin.Gtk.two | grep -q tune; then
    echo "ok    --instance two runs beside it"
else
    echo "FAIL  --instance two is not there"; failed=1
fi
gapplication action se.hugin.Gtk.two quit; sleep 1
kill -0 $second_pid 2>/dev/null && { echo "FAIL  quit did not end the second"; failed=1; } || echo "ok    quit ends the program"
second_pid=

kill -0 $gtk_pid 2>/dev/null && echo "ok    the first is still running" || { echo "FAIL  the first died"; failed=1; }
grep -v "portal" "$runtime/gtk.log" | grep . | sed 's/^/gtk:  /' || true
exit $failed
