#!/usr/bin/env bash
# Record docs/demo.gif and docs/screens/*.png: build mado, then run each
# tape on a freshly rebuilt demo repository. Run it in the dev shell,
# which has vhs and the tapes' fonts:
#
#   nix develop -c demo/record.sh
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
demo/setup.sh vhs --quiet demo/demo.tape
mkdir -p docs/screens
demo/setup.sh vhs --quiet demo/screens.tape
