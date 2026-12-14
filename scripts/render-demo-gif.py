#!/usr/bin/env python3
"""
Renders an animated terminal demo GIF (assets/demo.gif) using live output from scripts/demo-synthetic.sh.
Zero real user data is used; matches TabRele's graphite/white/turquoise visual identity.
"""
import os
import subprocess
import sys
from PIL import Image, ImageDraw, ImageFont

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
OUT_GIF = os.path.join(REPO_ROOT, "assets", "demo.gif")
FONT_REG = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"
FONT_BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"

BG = (13, 15, 19)
CARD = (22, 26, 32)
BORDER = (45, 51, 59)
WHITE = (248, 250, 252)
MUTED = (148, 163, 184)
TURQ = (45, 212, 191)
AMBER = (251, 191, 36)

WIDTH, HEIGHT = 920, 500


def color_for(line: str):
    if line.startswith("$ "):
        return TURQ
    if "PASSED" in line or "verified:" in line or "Connected profiles:" in line:
        return TURQ
    if line.startswith("[") and "/6]" in line:
        return AMBER
    if line.startswith("# "):
        return MUTED
    return WHITE


def render_frame(font, font_bold, lines, cursor=False):
    img = Image.new("RGB", (WIDTH, HEIGHT), BG)
    draw = ImageDraw.Draw(img)

    # Terminal window frame
    draw.rounded_rectangle([(18, 18), (WIDTH - 18, HEIGHT - 18)], radius=14, fill=CARD, outline=BORDER, width=2)
    # Header bar
    draw.line([(20, 56), (WIDTH - 20, 56)], fill=BORDER, width=1)
    for idx, col in enumerate([(239, 68, 68), (245, 158, 11), (16, 185, 129)]):
        cx = 44 + idx * 20
        draw.ellipse([(cx - 6, 31), (cx + 6, 43)], fill=col)
    draw.text((120, 29), "tabrele — synthetic multi-agent orchestration demo (v0.1.0-rc.1)", fill=MUTED, font=font_bold)

    y = 74
    lh = 24
    for line in lines[-16:]:
        text = line[:96]
        draw.text((38, y), text, fill=color_for(line), font=font_bold if line.startswith("$ ") else font)
        y += lh
    if cursor:
        draw.rectangle([(38, y + 4), (48, y + 20)], fill=TURQ)
    return img


def main():
    demo_out = subprocess.check_output(
        ["bash", os.path.join(REPO_ROOT, "scripts", "demo-synthetic.sh")],
        cwd=REPO_ROOT,
        text=True,
    )
    script_lines = [
        "$ tabrele doctor --json | jq .tabrele_version",
        '"0.1.0-rc.1"',
        "$ ./scripts/demo-synthetic.sh",
    ] + [line.rstrip() for line in demo_out.splitlines() if line.strip()] + [
        "# Safe local sandbox torn down — 0 personal Chrome tabs touched."
    ]

    font = ImageFont.truetype(FONT_REG, 15)
    font_bold = ImageFont.truetype(FONT_BOLD, 15)

    frames = []
    durations = []
    for i in range(1, len(script_lines) + 1):
        frames.append(render_frame(font, font_bold, script_lines[:i], cursor=(i == len(script_lines))))
        if i in (1, 3):
            durations.append(750)
        elif i == len(script_lines):
            durations.append(2600)
        else:
            durations.append(550)

    os.makedirs(os.path.dirname(OUT_GIF), exist_ok=True)
    frames[0].save(
        OUT_GIF,
        save_all=True,
        append_images=frames[1:],
        duration=durations,
        loop=0,
        optimize=True,
    )
    print(f"Wrote {OUT_GIF} ({os.path.getsize(OUT_GIF)} bytes, {len(frames)} frames)")


if __name__ == "__main__":
    main()
