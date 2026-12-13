#!/bin/sh
# Profiles the engine under a typical load with perf: a release hugind with
# the simulator, four channels each with a listener, and one spectrum viewer.
# Writes what each thread spends its time on to target/profile/report.txt.
#
#   scripts/profile.sh [SECONDS]
#
# Run from the repository root inside the dev shell. RATE sets the
# simulator's sample rate (default 768000).
#
# perf needs the kernel's leave: if it says that access is limited,
#   sudo sysctl kernel.perf_event_paranoid=1
set -eu

seconds=${1:-15}
rate=${RATE:-768000}
out=target/profile
mkdir -p "$out"

cargo build --release -p hugind -p hugin-ctl

# Socket paths are limited to about 100 characters, so this has to be short.
runtime=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/hugin-prof.XXXXXX")
engine_pid=
cleanup() {
    kill $engine_pid 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$runtime"
}
trap cleanup EXIT

endpoint=unix:$runtime/hugind.sock
ctl() {
    target/release/hugin-ctl --connect "$endpoint" "$@"
}

target/release/hugind --listen "$endpoint" --device "sim,rate=$rate" 2> "$out/hugind.log" &
engine_pid=$!
for _ in $(seq 1 50); do
    [ -S "$runtime/hugind.sock" ] && break
    sleep 0.1
done

ctl channel add 7100000 usb > /dev/null
ctl channel add 7150000 am > /dev/null
ctl channel add 7030000 cw > /dev/null
ctl channel add 7200000 lsb > /dev/null
for channel in 1 2 3 4; do
    ctl audio "$channel" --wav "$runtime/$channel.wav" --seconds $((seconds + 6)) > /dev/null 2>&1 &
done
ctl spectrum --bins 1920 --fps 20 --frames $(((seconds + 6) * 20)) > /dev/null 2>&1 &
sleep 2

if ! perf record -o "$out/perf.data" -F 999 --call-graph dwarf,16384 -p "$engine_pid" -- sleep "$seconds"; then
    echo "perf could not record. If access is limited: sudo sysctl kernel.perf_event_paranoid=1" >&2
    exit 1
fi
ctl stats --seconds 1 > "$out/stats.txt"

{
    echo "# hugind, simulator at $rate S/s, 4 channels with listeners, 1 spectrum viewer, $seconds s"
    echo
    cat "$out/stats.txt"
    echo
    echo "# Where the time goes, by thread and function (self time)"
    perf report -i "$out/perf.data" --stdio --no-children --sort comm,symbol \
        --percent-limit 0.5 --call-graph none 2> /dev/null | grep -v '^$'
    echo
    echo "# With callers, for the costliest functions"
    perf report -i "$out/perf.data" --stdio --no-children --sort symbol \
        --percent-limit 3 --call-graph caller,0.5,8 2> /dev/null | grep -v '^$'
} > "$out/report.txt"

echo "wrote $out/report.txt"
