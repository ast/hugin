#!/bin/sh
# Starts the Hugin MCP server, building it first if it is out of date. This
# is what .mcp.json runs. Arguments are passed on, for example
#
#   scripts/hugin-mcp.sh --engine lab=quic:lab.example:7373
#
# Only protocol messages may go to standard output, so the build reports to
# standard error. The server has no native dependencies, so it builds with
# any cargo; without one on the path, the dev shell's is used.
set -eu
cd "$(dirname "$0")/.."
if command -v cargo >/dev/null 2>&1; then
    cargo build --quiet -p hugin-mcp >&2
elif command -v nix >/dev/null 2>&1; then
    nix develop -c cargo build --quiet -p hugin-mcp >&2
elif [ ! -x target/debug/hugin-mcp ]; then
    echo "hugin-mcp: neither cargo nor nix was found, and there is no built server" >&2
    exit 1
fi
exec target/debug/hugin-mcp "$@"
