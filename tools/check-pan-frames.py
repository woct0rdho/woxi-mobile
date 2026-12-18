#!/usr/bin/env python3
"""Per-frame continuity of a plot gesture, from a screen recording.

Measures the blue ink inside the plot card on every frame along the pan's axis,
cross-correlates consecutive profiles to compute the pixel step, and checks
whether the card's background box moved or resized.

Usage: python tools/check-pan-frames.py <video> [--axis x|y] [--from N] [--to N]
       [--card x0,y0,x1,y1] [--background r,g,b] [--limit PX] [--tolerance N]
       [--montage PATH]
"""

import os
import shutil
import subprocess
import sys

import numpy as np
from PIL import Image

FRAMES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "screenshots", "pan-frames")
# Inside the plot card's border, for a single-entry notebook with the keyboard up, at
# 1080x2400. The border itself is blue, so it has to stay outside the crop.
CARD = (90, 560, 1070, 1200)


def ffmpeg_path():
    override = os.environ.get("WOXI_FFMPEG")
    if override:
        return override
    found = shutil.which("ffmpeg")
    if found:
        return found
    try:
        import imageio_ffmpeg
    except ImportError:
        raise SystemExit("ffmpeg not found: put it on PATH, set WOXI_FFMPEG, or pip install imageio-ffmpeg") from None
    return imageio_ffmpeg.get_ffmpeg_exe()


def load_crop(path, card):
    with Image.open(path) as img:
        return img.convert("RGB").crop(card)


def modal_color(crop):
    """The most common RGB triple inside `crop` (subsampled by 3 for speed)."""
    arr = np.asarray(crop, dtype=np.uint8)[::3, ::3].reshape(-1, 3)
    packed = (arr[:, 0].astype(np.int32) << 16) | (arr[:, 1].astype(np.int32) << 8) | arr[:, 2].astype(np.int32)
    vals, counts = np.unique(packed, return_counts=True)
    top = int(vals[int(np.argmax(counts))])
    return ((top >> 16) & 255, (top >> 8) & 255, top & 255)


def border_color(crop):
    """Modal RGB along the 2 px outer rim of `crop` (the surrounding page background)."""
    w, h = crop.size
    if w < 4 or h < 4:
        return modal_color(crop)
    arr = np.asarray(crop, dtype=np.uint8)
    rim = np.concatenate(
        [
            arr[:2, :, :].reshape(-1, 3),
            arr[-2:, :, :].reshape(-1, 3),
            arr[:, :2, :].reshape(-1, 3),
            arr[:, -2:, :].reshape(-1, 3),
        ],
        axis=0,
    )
    packed = (rim[:, 0].astype(np.int32) << 16) | (rim[:, 1].astype(np.int32) << 8) | rim[:, 2].astype(np.int32)
    vals, counts = np.unique(packed, return_counts=True)
    top = int(vals[int(np.argmax(counts))])
    return ((top >> 16) & 255, (top >> 8) & 255, top & 255)


def measure(path, card, background, tolerance, detect_card=True):
    crop = load_crop(path, card)
    x0, y0, _, _ = card
    arr = np.asarray(crop, dtype=np.int16)
    r = arr[:, :, 0]
    g = arr[:, :, 1]
    b = arr[:, :, 2]
    # Woxi's curve blue. The frame, ticks and labels are gray.
    mask = (b > 140) & ((b - r) > 70) & (g > 90) & (g < 220)
    total = int(mask.sum())
    if total < 60:
        return None
    col_arr = mask.sum(axis=0)
    row_arr = mask.sum(axis=1)
    xs = np.flatnonzero(col_arr)
    ys = np.flatnonzero(row_arr)
    box = (x0 + int(xs[0]), y0 + int(ys[0]), x0 + int(xs[-1]), y0 + int(ys[-1]))
    card_box = None
    if detect_card:
        bg = np.array(background, dtype=np.int16).reshape(1, 1, 3)
        bg_mask = np.max(np.abs(arr - bg), axis=2) <= tolerance
        r_hits = np.flatnonzero(bg_mask[:, ::2].mean(axis=1) >= 0.5)
        c_hits = np.flatnonzero(bg_mask[::2, :].mean(axis=0) >= 0.5)
        if r_hits.size and c_hits.size:
            card_box = (
                x0 + int(c_hits[0]),
                y0 + int(r_hits[0]),
                x0 + int(c_hits[-1]),
                y0 + int(r_hits[-1]),
            )
    return {
        "columns": col_arr.astype(np.int32),
        "rows": row_arr.astype(np.int32),
        "box": box,
        "pixels": total,
        "card": card_box,
    }


def shift_of(profile, reference, limit):
    """The offset that best explains `profile` as `reference` moved by it, in pixels."""
    best = 0
    best_cost = None
    length = len(profile)
    for offset in range(-limit, limit + 1):
        start = -offset if offset < 0 else 0
        end = length - offset if offset > 0 else length
        if end <= start:
            continue
        cost = int(np.abs(profile[start:end] - reference[start + offset : end + offset]).sum())
        if best_cost is None or cost < best_cost:
            best_cost = cost
            best = offset
    return best


def main():
    arguments = sys.argv[1:]
    if not arguments:
        raise SystemExit(__doc__)
    video = arguments[0]
    axis = "x"
    first = 0
    last = None
    montage = None
    card = CARD
    background = None
    limit = 90
    tolerance = None
    index = 1
    while index < len(arguments):
        if arguments[index] == "--axis":
            axis = arguments[index + 1]
            index += 2
        elif arguments[index] == "--from":
            first = int(arguments[index + 1])
            index += 2
        elif arguments[index] == "--to":
            last = int(arguments[index + 1])
            index += 2
        elif arguments[index] == "--montage":
            montage = arguments[index + 1]
            index += 2
        elif arguments[index] == "--card":
            card = tuple(int(value) for value in arguments[index + 1].split(","))
            index += 2
        elif arguments[index] == "--background":
            background = tuple(int(value) for value in arguments[index + 1].split(","))
            index += 2
        elif arguments[index] == "--limit":
            limit = int(arguments[index + 1])
            index += 2
        elif arguments[index] == "--tolerance":
            tolerance = int(arguments[index + 1])
            index += 2
        else:
            raise SystemExit(f"unknown argument {arguments[index]}")
    ffmpeg = ffmpeg_path()
    if os.path.isdir(FRAMES):
        for name in os.listdir(FRAMES):
            os.remove(os.path.join(FRAMES, name))
    else:
        os.makedirs(FRAMES)
    subprocess.run(
        [
            ffmpeg,
            "-nostdin",
            "-loglevel",
            "error",
            "-i",
            video,
            "-fps_mode",
            "passthrough",
            os.path.join(FRAMES, "f%05d.png"),
        ],
        check=True,
    )
    names = sorted(os.listdir(FRAMES))
    if last is None:
        last = len(names)
    names = names[first:last]
    print(f"{len(names)} frames from {video}")
    if background is None:
        votes = {}
        for name in names[::4]:
            color = modal_color(load_crop(os.path.join(FRAMES, name), card))
            votes[color] = votes.get(color, 0) + 1
        background = max(votes, key=votes.get)
    sample_border = border_color(load_crop(os.path.join(FRAMES, names[0]), card)) if names else background
    contrast = max(abs(background[i] - sample_border[i]) for i in range(3))
    # Dark-mode H.264 encodes the card bg (~26) and page bg (~29) within 3-4 luma steps of each
    # other, so macroblock noise causes false card-edge jitter with tolerance=3.
    detect_card = tolerance is not None or contrast > 8
    eff_tol = tolerance if tolerance is not None else min(3, max(1, contrast // 3))
    print(
        f"background: {background} border: {sample_border} contrast={contrast} "
        + (f"tolerance={eff_tol}" if detect_card else "(card edge check skipped: low contrast)")
    )
    measured = [(name, measure(os.path.join(FRAMES, name), card, background, eff_tol, detect_card)) for name in names]
    known = [(name, result) for name, result in measured if result]
    if not known:
        raise SystemExit("no curve found in the card")
    box0 = known[0][1]["box"]
    card0 = known[0][1]["card"]
    print(f"reference box: {box0} pixels={known[0][1]['pixels']} card={card0}")

    steps = []
    previous = None
    for name, result in measured:
        if not result:
            steps.append((name, None, None))
            previous = None
            continue
        profile = result["columns"] if axis == "x" else result["rows"]
        if previous is None:
            steps.append((name, None, result))
        else:
            steps.append((name, shift_of(profile, previous, limit), result))
        previous = profile

    shifts = [step for _, step, _ in steps if step is not None and step != 0]
    print(f"  {'frame':>10}  {'step':>6}  {'box':>26}  {'pixels':>7}  card")
    card_changes = []
    for name, step, result in steps:
        if result is None:
            print(f"  {name:>10}  {'-':>6}  no curve")
            continue
        box = result["box"]
        gaps = (box[0] - box0[0], box[1] - box0[1], box0[2] - box[2], box0[3] - box[3])
        crossed = all(-2 <= value <= 2 for value in gaps)
        shown = "-" if step is None else f"{step:+d}"
        cbox = result["card"]
        if not detect_card:
            card_note = "-"
        elif cbox is None:
            card_note = "?"
        elif card0 is None or all(abs(cbox[i] - card0[i]) <= 1 for i in range(4)):
            card_note = "ok"
        else:
            card_changes.append((name, cbox))
            card_note = ",".join(str(value) for value in cbox) + (
                " resized"
                if (cbox[2] - cbox[0], cbox[3] - cbox[1]) != (card0[2] - card0[0], card0[3] - card0[1])
                else " moved"
            )
        print(
            f"  {name:>10}  {shown:>6}  {box!s:>26}  {result['pixels']:>7}  {card_note}"
            + ("" if crossed else f"  short by {gaps}")
        )
    if card0 is not None:
        width = card0[2] - card0[0] + 1
        height = card0[3] - card0[1] + 1
        print(f"card: {width}x{height} aspect {width / height:.4f}")
    print(f"card changes: {len(card_changes)} {card_changes[:6]}")
    if shifts:
        moves = sorted(abs(step) for step in shifts)
        median = moves[len(moves) // 2]
        print(f"moves: {len(moves)} frames, median {median} px, smallest {moves[0]}, largest {moves[-1]}")
        identical = 0
        real = []
        previous_bytes = None
        for name, step, result in steps:
            if result:
                with open(os.path.join(FRAMES, name), "rb") as f:
                    data = f.read()
            else:
                data = None
            same = data is not None and data == previous_bytes
            previous_bytes = data
            if step == 0 and same:
                identical += 1
            elif step is not None and abs(step) < max(1, median / 3):
                real.append(name)
        print(f"  of the still frames, {identical} are repeated by the recorder")
        print(f"stalled frames (curve still while the finger moves): {len(real)} {real[:8]}")
        jumps = [name for name, step, _ in steps if step is not None and abs(step) > max(3, median * 3)]
        print(f"jumping frames (>{max(3, median * 3):.3f} px): {len(jumps)} {jumps[:8]}")
    if montage:
        ranked = []
        for name, _, result in steps:
            if result is None:
                continue
            box = result["box"]
            gaps = (box[0] - box0[0], box[1] - box0[1], box0[2] - box[2], box0[3] - box[3])
            ranked.append((max(gaps), name))
        ranked.sort(reverse=True)
        picks = [name for _, name in ranked[:6]]
        images = [Image.open(os.path.join(FRAMES, name)) for name in picks]
        width, height = images[0].size
        sheet = Image.new("RGB", (width * len(images), height), "black")
        for position, image in enumerate(images):
            sheet.paste(image, (position * width, 0))
        sheet.save(montage)
        print("montage:", montage, picks)


if __name__ == "__main__":
    main()
