#!/usr/bin/env bash
# Record docs/demo.gif: build mado, rebuild the demo repository, run the
# tape. Run it in the dev shell, which has vhs and the tape's fonts:
#
#   nix develop -c demo/record.sh
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
demo/setup.sh vhs --quiet demo/demo.tape
