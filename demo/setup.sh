#!/usr/bin/env bash
# Rebuild the demo repository from scratch in target/demo, then run the
# given command, if any, in the same isolated environment:
#
#   demo/setup.sh                       # rebuild only
#   demo/setup.sh bash                  # rebuild, then a shell to look around
#   demo/setup.sh xvfb-run demo/tape.py demo/demo.tape
#                                       # record, as demo/record.sh does
#
# The repository is ~/lumen in a throwaway HOME: a colocated jj repository
# with a merge, a conflicted change, and changes in the working copy, part
# of them staged in git. Every id comes out the same on every run: jj gets
# a fixed seed and timestamp per command, and no git or jj config from the
# real HOME applies.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
demo=$root/target/demo

if [[ ${MADO_DEMO:-} != 1 ]]; then
	rm -rf "$demo"
	mkdir -p "$demo/home"
	# env -i drops the caller's GIT_*, JJ_*, EDITOR and the like. XDG_DATA_DIRS
	# stays: kitty finds the dev shell's fonts through it. The JJ_* set here fix
	# the ids of anything the jj that mado runs while recording writes.
	exec env -i \
		MADO_DEMO=1 \
		PATH="$root/target/release:$PATH" \
		XDG_DATA_DIRS="${XDG_DATA_DIRS:-}" \
		HOME="$demo/home" \
		XDG_CONFIG_HOME="$demo/home/.config" \
		GIT_CONFIG_GLOBAL="$demo/home/.gitconfig" \
		GIT_CONFIG_NOSYSTEM=1 \
		LANG=C.UTF-8 \
		TZ=UTC \
		JJ_RANDOMNESS_SEED=1000 \
		JJ_TIMESTAMP=2026-01-09T18:00:00+00:00 \
		JJ_OP_TIMESTAMP=2026-01-09T18:00:00+00:00 \
		"$0" "$@"
fi

mkdir -p "$XDG_CONFIG_HOME/jj" "$XDG_CONFIG_HOME/mado"
cat >"$GIT_CONFIG_GLOBAL" <<'EOF'
[user]
	name = Ana Lund
	email = ana@example.com
[init]
	defaultBranch = main
EOF
cat >"$XDG_CONFIG_HOME/jj/config.toml" <<'EOF'
user.name = "Ana Lund"
user.email = "ana@example.com"
# Operation ids hash these in.
operation.hostname = "demo"
operation.username = "ana"
EOF
cat >"$XDG_CONFIG_HOME/mado/config.toml" <<'EOF'
theme = "tokyo-night"
EOF

# jj with the next seed and a timestamp ten minutes on, as jj's own tests
# do: one seed for two commands would hand out the same change id twice.
start=$(date -u -d 2026-01-09T08:00:00Z +%s)
step=0
jj() {
	step=$((step + 1))
	local at
	at=$(date -u -d "@$((start + step * 600))" +%Y-%m-%dT%H:%M:%S+00:00)
	JJ_RANDOMNESS_SEED=$step JJ_TIMESTAMP=$at JJ_OP_TIMESTAMP=$at command jj "$@"
}
# Reads skip the wrapper: in $(...) its step count would not carry over.
read_jj() { command jj --ignore-working-copy "$@"; }
change_id() { read_jj log --no-graph -r "$1" -T change_id; }

repo=$HOME/lumen
mkdir -p "$repo/lumen"
cd "$repo"
jj git init --colocate --quiet

cat >README.md <<'EOF'
# lumen

A tiny static site generator: Markdown in, HTML out.

    lumen build site/
EOF
cat >pyproject.toml <<'EOF'
[project]
name = "lumen"
version = "0.1.0"
requires-python = ">=3.11"
dependencies = ["markdown"]

[project.scripts]
lumen = "lumen.cli:main"
EOF
echo '__version__ = "0.1.0"' >lumen/__init__.py
jj commit --quiet -m "Start lumen, a tiny static site generator"

cat >lumen/build.py <<'EOF'
from pathlib import Path

import markdown

TEMPLATE = """<!doctype html>
<title>{title}</title>
<main>{body}</main>
"""


def build(src: Path, out: Path) -> int:
    """Render every Markdown file under src into out; return the page count."""
    count = 0
    for page in sorted(src.rglob("*.md")):
        html = markdown.markdown(page.read_text())
        target = out / page.relative_to(src).with_suffix(".html")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(TEMPLATE.format(title=page.stem, body=html))
        count += 1
    return count
EOF
cat >lumen/cli.py <<'EOF'
import argparse
from pathlib import Path

from lumen.build import build


def main() -> None:
    parser = argparse.ArgumentParser(prog="lumen")
    parser.add_argument("command", choices=["build"])
    parser.add_argument("src", type=Path)
    parser.add_argument("--out", type=Path, default=Path("public"))
    args = parser.parse_args()
    pages = build(args.src, args.out)
    print(f"built {pages} pages into {args.out}")
EOF
jj commit --quiet -m "Build pages from Markdown"
base=$(change_id @-)

cat >lumen/serve.py <<'EOF'
import functools
import http.server
from pathlib import Path


def serve(out: Path, port: int = 8000) -> None:
    """Serve the built site on localhost until interrupted."""
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=out)
    with http.server.ThreadingHTTPServer(("127.0.0.1", port), handler) as httpd:
        print(f"serving {out} on http://127.0.0.1:{port}")
        httpd.serve_forever()
EOF
jj commit --quiet -m "Serve the built site on localhost"
jj bookmark create --quiet serve -r @-

jj new --quiet "$base"
sed -i \
	-e 's/^from pathlib import Path$/import tomllib\nfrom pathlib import Path/' \
	-e 's|<title>{title}</title>|<title>{title} · {site}</title>|' \
	-e 's/^    count = 0$/    site = tomllib.loads((src \/ "lumen.toml").read_text())["title"]\n    count = 0/' \
	-e 's/title=page.stem, body=html/title=page.stem, site=site, body=html/' \
	lumen/build.py
jj commit --quiet -m "Read the site title from lumen.toml"
jj bookmark create --quiet main -r @-

jj new --quiet "$base"
sed -i \
	-e 's/page.read_text()/page.read_text(encoding="utf-8")/' \
	-e 's/body=html))/body=html), encoding="utf-8")/' \
	lumen/build.py
jj commit --quiet -m "Read and write pages as UTF-8"
utf8=$(change_id @-)

jj new --quiet main serve -m "Merge serve into main"
jj bookmark set --quiet main -r @
# Both sides edit the line that writes a page, so this one conflicts.
jj rebase --quiet -r "$utf8" -o main
[[ $(read_jj log --no-graph -r "$utf8" -T conflict) == true ]] || {
	echo "setup.sh: $utf8 should be conflicted" >&2
	exit 1
}

jj new --quiet main -m "Add an Atom feed"
sed -i \
	-e 's/Markdown file under src into out; return the page count/Markdown page under src into out, and return how many were built/' \
	lumen/build.py
sed -i -e 's/print(f"built {pages} pages into {args.out}")/print(f"lumen: built {pages} pages into {args.out}\/")/' lumen/cli.py
cat >lumen/feed.py <<'EOF'
from pathlib import Path

ENTRY = "<entry><title>{title}</title><link href=\"{href}\"/></entry>"


def feed(pages: list[Path], base: str) -> str:
    """An Atom feed listing pages, newest first."""
    entries = (ENTRY.format(title=p.stem, href=f"{base}/{p.name}") for p in pages)
    return "<feed xmlns=\"http://www.w3.org/2005/Atom\">" + "".join(entries) + "</feed>"
EOF
cat >>README.md <<'EOF'
    lumen serve public/
EOF
# Snapshot now, so mado finds nothing to snapshot and leaves the index be.
jj status >/dev/null
git add README.md

# Equal lines from two runs mean equal repositories.
echo "demo op: $(read_jj op log --no-graph -n1 -T 'id.short()')" >&2
echo "demo commits: $(read_jj log --no-graph -r 'all()' -T 'commit_id.short() ++ " "')" >&2
echo "demo index: $(git ls-files --stage | git hash-object --stdin)" >&2

if (($#)); then
	cd "$root"
	exec "$@"
fi
