#!/usr/bin/env python3
"""Play a VHS tape in kitty, so the recording shows kitty graphics.

VHS's terminal does not draw kitty images, and mado's log draws its graph
as one. This plays the part of the tape language demo/*.tape use, in a
kitty on the X display it is given (demo/record.sh starts an Xvfb):

    tape.py demo/demo.tape

`Output` records the frames between `Show` and the tape's end with
ffmpeg, then makes the GIF; `Screenshot` saves one frame as a PNG.
"""

import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

KEYS = {"Enter": "enter", "Tab": "tab", "Escape": "escape"}


def seconds(text: str) -> float:
    m = re.fullmatch(r"([\d.]+)(ms|s)?", text)
    if not m:
        sys.exit(f"tape: bad duration {text!r}")
    return float(m[1]) / (1000 if m[2] == "ms" else 1)


def commands(path: Path):
    """Each command of the tape, as its words: a line may hold several."""
    for n, line in enumerate(path.read_text().splitlines(), 1):
        words = shlex.split(line, comments=True)
        while words:
            word = words.pop(0)
            args = []
            if word in ("Type", "Sleep", "Output", "Screenshot"):
                args = [words.pop(0)]
            elif word == "Set":
                args, words = words[:2], words[2:]
            yield n, word, args


def main(tape: Path) -> None:
    script = list(commands(tape))
    settings = {a[0]: a[1] for _, w, a in script if w == "Set"}
    output = next((a[0] for _, w, a in script if w == "Output"), None)
    cols, rows = settings.get("Columns", "80"), settings.get("Rows", "24")
    typing = seconds(settings.get("TypingSpeed", "50ms"))
    rate = settings.get("Framerate", "50")

    tmp = Path(tempfile.mkdtemp(prefix="tape-"))
    sock = f"unix:{tmp}/kitty.sock"
    # kitty takes sizes in points at X's 96 dpi; the tape gives pixels.
    pt = lambda px: float(px) * 0.75
    kitty = subprocess.Popen(
        ["kitty", "--config", "NONE", "--listen-on", sock, "--title", "tape"]
        + [
            arg
            for o in (
                "allow_remote_control=yes",
                f"font_family={settings['FontFamily'].split(',')[0]}"
                if "FontFamily" in settings
                else "font_family=monospace",
                f"font_size={pt(settings.get('FontSize', '16'))}",
                f"window_padding_width={pt(settings.get('Padding', '0'))}",
                f"initial_window_width={cols}c",
                f"initial_window_height={rows}c",
                "remember_window_size=no",
                "placement_strategy=top-left",
                "cursor_blink_interval=0",
                "enable_audio_bell=no",
                "disable_ligatures=always",
                "confirm_os_window_close=0",
                # VHS's default colours.
                "background=#171717",
                "foreground=#dddddd",
            )
            for arg in ("-o", o)
        ]
        # As VHS starts it: the system's rc files would reset PATH.
        + [settings.get("Shell", "bash"), "--noprofile", "--norc"],
        stdout=subprocess.DEVNULL,
        stderr=open(tmp / "kitty.log", "w"),
        # No session bus: one autolaunched would start a document portal,
        # mounted in the demo HOME, which the next setup.sh cannot remove.
        env=os.environ | {"DBUS_SESSION_BUS_ADDRESS": "disabled:"},
    )

    def kitten(*args, text=None):
        subprocess.run(["kitten", "@", "--to", sock, *args], input=text, text=True, check=True)

    for _ in range(100):
        if subprocess.run(["kitten", "@", "--to", sock, "ls"], capture_output=True).returncode == 0:
            break
        time.sleep(0.1)
    else:
        sys.exit(f"tape: kitty did not start; see {tmp}/kitty.log")
    time.sleep(0.5)
    info = subprocess.run(
        ["xwininfo", "-name", "tape"], capture_output=True, text=True, check=True
    ).stdout
    field = lambda k: int(re.findall(rf"{k}:\s+(-?\d+)", info)[0])
    # x11grab wants even sizes for the GIF's encoder.
    w, h = field("Width") // 2 * 2, field("Height") // 2 * 2
    grab = ["-f", "x11grab", "-video_size", f"{w}x{h}"]
    screen = f"{os.environ['DISPLAY']}+{field('Absolute upper-left X')},{field('Absolute upper-left Y')}"

    video = None
    for n, word, args in script:
        if word in ("Set", "Output"):
            continue
        elif word == "Hide":
            if video:
                sys.exit(f"tape:{n}: Hide after Show is not supported")
        elif word == "Show":
            if output and not video:
                video = subprocess.Popen(
                    ["ffmpeg", "-loglevel", "error", "-y", *grab, "-framerate", rate]
                    + ["-i", screen, "-c:v", "ffv1", str(tmp / "video.mkv")],
                    stdin=subprocess.PIPE,
                )
        elif word == "Type":
            for ch in args[0]:
                kitten("send-text", "--stdin", text=ch)
                time.sleep(typing)
        elif word == "Sleep":
            time.sleep(seconds(args[0]))
        elif word == "Screenshot":
            Path(args[0]).parent.mkdir(parents=True, exist_ok=True)
            subprocess.run(
                ["ffmpeg", "-loglevel", "error", "-y", *grab, "-i", screen]
                + ["-frames:v", "1", args[0]],
                check=True,
            )
        elif word in KEYS or word.startswith("Ctrl+"):
            kitten("send-key", KEYS.get(word) or "ctrl+" + word[5:].lower())
        else:
            sys.exit(f"tape:{n}: unknown command {word}")

    if video and output:
        video.communicate(b"q")
        Path(output).parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            ["ffmpeg", "-loglevel", "error", "-y", "-i", str(tmp / "video.mkv"), "-vf"]
            + ["split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=none"]
            + [output],
            check=True,
        )
    kitty.terminate()
    kitty.wait()
    shutil.rmtree(tmp)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
