"""Builds the platform icons from the 1024 px icon.png master.

    python assets/icon/make_icon.py

Needs Pillow. Regenerate the committed files after replacing the master.
"""

from pathlib import Path

from PIL import Image, ImageFilter

HERE = Path(__file__).resolve().parent
MASTER_SIZE = 1024
WINDOWS_SIZES = (16, 24, 32, 48, 64, 128, 256)


def macos_icon(master):
    """Fits the tile on the macOS icon grid and adds a soft drop shadow."""
    alpha = master.getchannel("A")
    # Ignore faint resampling fringes when measuring the tile.
    left, top, right, bottom = alpha.point(lambda a: 255 if a >= 128 else 0).getbbox()
    scale = 824 / max(right - left, bottom - top)
    scaled_size = round(MASTER_SIZE * scale)
    art = master.resize((scaled_size, scaled_size), Image.Resampling.LANCZOS)
    x = round(MASTER_SIZE / 2 - (left + right) / 2 * scale)
    y = round(MASTER_SIZE / 2 - (top + bottom) / 2 * scale)

    canvas = Image.new("RGBA", (MASTER_SIZE, MASTER_SIZE))
    shadow = Image.new("L", canvas.size)
    shadow_alpha = art.getchannel("A").point(lambda a: round(a * 0.45))
    shadow.paste(shadow_alpha, (x, y + 12))
    canvas.putalpha(shadow.filter(ImageFilter.GaussianBlur(14)))
    canvas.alpha_composite(art, (x, y))
    return canvas


def main():
    with Image.open(HERE / "icon.png") as source:
        master = source.convert("RGBA")
    if master.size != (MASTER_SIZE, MASTER_SIZE):
        raise ValueError("icon.png must be 1024 by 1024 pixels")

    master.resize((256, 256), Image.Resampling.LANCZOS).save(HERE / "icon-256.png")
    master.save(HERE / "ModelViewer.ico", sizes=[(size, size) for size in WINDOWS_SIZES])
    macos_icon(master).save(HERE / "ModelViewer.icns")
    print("wrote icon-256.png, ModelViewer.ico, ModelViewer.icns")


if __name__ == "__main__":
    main()
