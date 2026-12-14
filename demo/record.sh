#!/usr/bin/env bash
# Record docs/demo.gif and docs/screens/*.png: build mado, then play each
# tape in kitty on an Xvfb, on a freshly rebuilt demo repository. kitty
# draws the log graph's images; VHS's terminal does not. Run it in the
# dev shell on Linux, which has kitty, Xvfb, ffmpeg and the tapes' fonts:
#
#   nix develop -c demo/record.sh
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
for tape in demo/demo.tape demo/screens.tape; do
	demo/setup.sh xvfb-run -a -s "-screen 0 3000x2000x24" demo/tape.py "$tape"
done
