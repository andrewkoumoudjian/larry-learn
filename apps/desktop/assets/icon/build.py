#!/usr/bin/env python3
"""Build Larry Learn's icons from the one source art.

Source: `docs/larry/brand/larry-icon-source.png` (1254x1254 RGBA): a pixel-art cat reading a
book on a rounded light plate, with a baked soft drop shadow and transparent corners.

Writes, from that one file:

- `art-512.png`            the plate, full bleed (the 512 hicolor icon; `package-linux.sh`
                           installs it as `dev.larrylearn.app.png`)
- `icon-1024.png`          the plate on Apple's macOS icon grid (body 824/1024, soft shadow)
- `linux/<size>.png`       hicolor 16..256
- `../icon.ico`            Windows: 16..256, BMP below 256 and PNG at 256
- `../icon.icns`           macOS: every iconset slot, PNG payloads (no `iconutil` needed)
- `apps/web/pwa/icons/*`   favicon 32/96, apple-touch 180, any 192/512, maskable 192/512

Resampling is pixel-art aware: NEAREST (point) for 48 px and up, BOX (area) for 16-32 px, where
a point sample of the source grid would alias the cat's ears and eyes into noise. The maskable
and apple-touch variants are fully opaque: the plate's interior sits on the plate's own
background colour, sampled from the art, so a launcher's circle/squircle mask only ever cuts
plate background.

Run: python3 apps/desktop/assets/icon/build.py
"""
import os
import struct
import sys

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", "..", ".."))
SRC = os.path.join(REPO, "docs", "larry", "brand", "larry-icon-source.png")

# The plate's box in the source, measured from its own alpha and edges: alpha >= 250 holds across
# it and nowhere outside it (the shadow is translucent, or dark under an opaque plate).
PLATE = (130, 120, 1105, 1142)  # left, top, right, bottom (exclusive): the plate edge,
# which leaves the source's baked drop shadow out of every icon.
# Apple's macOS icon grid: the body is 824/1024 of the canvas, centred, with a soft shadow.
BODY = 824 / 1024


def sampling(size):
    """NEAREST for the sizes where the source's pixel grid still resolves, BOX below it."""
    return Image.BOX if size <= 32 else Image.NEAREST


def load_art():
    with Image.open(SRC) as im:
        art = im.convert("RGBA").crop(PLATE)
    return art


ART = load_art()
ART_W, ART_H = ART.size


def full_bleed(size):
    """The plate alone, in a square `size` canvas: uniform scale, centred, corners kept clear."""
    body = (round(size * ART_W / ART_H), size)
    scaled = ART.resize(body, sampling(size))
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.paste(scaled, ((size - scaled.width) // 2, 0))
    return out


def plate_colour(inset=0.06, band=0.02):
    """The plate's background where the interior cut meets it: the median of a thin frame.

    The plate is a soft vertical gradient (lighter at the top), so a single colour can only be
    right for one row; the frame the cut leaves behind is the one that touches the fill.
    """
    a = np.asarray(ART).astype(int)
    h, w, _ = a.shape
    y0, y1 = round(inset * h), round((1 - inset) * h)
    x0, x1 = round(inset * w), round((1 - inset) * w)
    t = max(1, round(band * h))
    frame = np.concatenate([
        a[y0:y0 + t, x0:x1].reshape(-1, 4),
        a[y1 - t:y1, x0:x1].reshape(-1, 4),
        a[y0:y1, x0:x0 + t].reshape(-1, 4),
        a[y0:y1, x1 - t:x1].reshape(-1, 4),
    ])
    frame = frame[frame[:, 3] > 200][:, :3]
    return tuple(int(v) for v in np.median(frame, axis=0))


def on_plate_colour(size, inset=0.08, scale=0.88):
    """`scale` of the plate's interior, centred on a `size` square of the plate's colour.

    The maskable and apple-touch variants must be opaque (a launcher masks them into a circle or
    squircle of its own): cutting the plate's margin and filling with its background colour keeps
    the cat and the book inside the 80% safe zone with plate background right to the edges.
    """
    with Image.open(SRC) as im:
        art = im.convert("RGBA").crop(PLATE)
        h, w = art.height, art.width
        box = tuple(round(v) for v in (
            inset * w, inset * h, (1 - inset) * w, (1 - inset) * h,
        ))
        cut = art.crop(box)
    side = round(size * scale)
    cut = cut.resize((side, side), sampling(size))
    out = Image.new("RGBA", (size, size), plate_colour(inset) + (255,))
    out.alpha_composite(cut, ((size - side) // 2, (size - side) // 2))
    return out


def macos_icon(size):
    """The plate on Apple's grid, the way `ART` sat on it: body plus a soft shadow beneath."""
    from scipy import ndimage as ndi

    body = round(size * BODY)
    art = full_bleed(body)
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    off = (size - body) // 2
    mask = np.zeros((size, size))
    mask[off : off + body, off : off + body] = np.asarray(art)[..., 3] / 255
    shadow = ndi.gaussian_filter(ndi.shift(mask, (12 * size / 1024, 0), order=1), 12 * size / 1024) * 0.35
    out.putalpha(Image.fromarray((shadow * 255 + 0.5).astype(np.uint8)))
    out.alpha_composite(art, (off, off))
    return out


# The iconset slots macOS reads, as `iconutil -c icns` lays them out (OSType -> pixels).
ICNS_SLOTS = [
    (b"icp4", 16, "16x16"),
    (b"icp5", 32, "16x16@2x"),
    (b"ic11", 32, "32x32"),
    (b"icp6", 64, "32x32@2x"),
    (b"ic12", 64, "64x64"),
    (b"ic07", 128, "128x128"),
    (b"ic13", 256, "128x128@2x"),
    (b"ic08", 256, "256x256"),
    (b"ic14", 512, "256x256@2x"),
    (b"ic09", 512, "512x512"),
    (b"ic10", 1024, "512x512@2x"),
]
ICO_SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)


def write_icns(path):
    """An .icns of PNG payloads, the format macOS has read since 10.7."""
    import io

    blocks = []
    for ostype, size, _name in ICNS_SLOTS:
        buf = io.BytesIO()
        macos_icon(size).save(buf, format="PNG", optimize=True)
        data = buf.getvalue()
        blocks.append(ostype + struct.pack(">I", len(data) + 8) + data)
    body = b"".join(blocks)
    with open(path, "wb") as f:
        f.write(b"icns" + struct.pack(">I", len(body) + 8) + body)


def dib(img):
    """A 32-bit bottom-up BMP DIB with an AND mask: the .ico frame format below 256 px."""
    s = img.width
    px = np.asarray(img.convert("RGBA"))
    header = struct.pack("<IiiHHIIiiII", 40, s, s * 2, 1, 32, 0, s * s * 4, 0, 0, 0, 0)
    rows = []
    for y in range(s - 1, -1, -1):
        row = px[y]
        rows.append(bytes(row[:, [2, 1, 0, 3]].tobytes()))
    mask_stride = ((s + 31) // 32) * 4
    return header + b"".join(rows) + b"\x00" * (mask_stride * s)


def write_ico(path):
    """A multi-size .ico: a BMP DIB per size below 256 and a PNG at 256 (as ImageMagick lays it out)."""
    import io

    frames = []
    for size in ICO_SIZES:
        art = full_bleed(size)
        if size >= 256:
            buf = io.BytesIO()
            art.save(buf, format="PNG", optimize=True)
            frames.append((size, buf.getvalue()))
        else:
            frames.append((size, dib(art)))
    header = struct.pack("<HHH", 0, 1, len(frames))
    offset = 6 + 16 * len(frames)
    entries = b""
    data = b""
    for size, payload in frames:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(payload), offset + len(data))
        data += payload
    with open(path, "wb") as f:
        f.write(header + entries + data)


def main():
    print("source", SRC)
    print("plate", PLATE, "art", ART.size, "plate colour", "#%02x%02x%02x" % plate_colour())

    full_bleed(512).save(os.path.join(HERE, "art-512.png"), optimize=True)
    macos_icon(1024).save(os.path.join(HERE, "icon-1024.png"), optimize=True)

    linux_dir = os.path.join(HERE, "linux")
    os.makedirs(linux_dir, exist_ok=True)
    for size in (16, 22, 24, 32, 48, 64, 128, 256):
        full_bleed(size).save(os.path.join(linux_dir, "%d.png" % size), optimize=True)

    write_ico(os.path.join(HERE, "..", "icon.ico"))
    write_icns(os.path.join(HERE, "..", "icon.icns"))

    pwa = os.path.join(REPO, "apps", "web", "pwa", "icons")
    os.makedirs(pwa, exist_ok=True)
    full_bleed(32).save(os.path.join(pwa, "favicon-32.png"), optimize=True)
    full_bleed(96).save(os.path.join(pwa, "favicon-96.png"), optimize=True)
    full_bleed(192).save(os.path.join(pwa, "icon-192.png"), optimize=True)
    full_bleed(512).save(os.path.join(pwa, "icon-512.png"), optimize=True)
    # Apple fills the corners itself and never shows transparency: the plate on its own colour.
    on_plate_colour(180, 0.04, 0.94).convert("RGB").save(os.path.join(pwa, "apple-touch-icon.png"), optimize=True)
    # Maskable: the plate's interior inside the 80% safe zone, on the plate's colour.
    for size in (192, 512):
        on_plate_colour(size).convert("RGB").save(os.path.join(pwa, "maskable-%d.png" % size), optimize=True)

    for path in [
        "art-512.png", "icon-1024.png", "../icon.ico", "../icon.icns",
        *(os.path.join("linux", "%d.png" % s) for s in (16, 22, 24, 32, 48, 64, 128, 256)),
    ]:
        full = os.path.normpath(os.path.join(HERE, path))
        print("%8d  %s" % (os.path.getsize(full), os.path.relpath(full, REPO)))
    for name in sorted(os.listdir(pwa)):
        full = os.path.join(pwa, name)
        print("%8d  %s" % (os.path.getsize(full), os.path.relpath(full, REPO)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
