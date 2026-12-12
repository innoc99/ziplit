
"""ZipLit의 창·패키지 아이콘을 같은 원본 도형으로 생성한다."""
from io import BytesIO
from pathlib import Path
import struct

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "package" / "Assets"
BLUE = "#005784"
WHITE = "#f4f8fb"
INK = "#294961"
PALE = "#96c9e8"


# 선택한 투명 원본을 모든 크기의 공통 입력으로 사용한다.
with Image.open(ROOT / "package" / "ZipLit.png") as source:
    BRAND = source.convert("RGBA")


def brand(size):
    # 알파를 곱한 상태로 축소하고 배경의 미세한 잔여 픽셀을 제외한다.
    result = BRAND.resize((size, size), Image.Resampling.LANCZOS)
    result.putalpha(result.getchannel("A").point(lambda a: 0 if a <= 5 else a))
    return result


def artwork(name, size):
    if name == "ziplit":
        return brand(size)
    scale = size * 4 / 64
    image = Image.new("RGBA", (size * 4, size * 4))
    draw = ImageDraw.Draw(image)

    def box(xy, **kw):
        draw.rounded_rectangle(tuple(round(n * scale) for n in xy), **kw)

    def path(points, color, width=4.5):
        draw.line(
            [(round(x * scale), round(y * scale)) for x, y in points],
            fill=color, width=max(1, round(width * scale)), joint="curve",
        )

    def archive(color, accent):
        box((12, 15, 52, 25), radius=round(3 * scale), outline=color, width=round(4.5 * scale))
        path([(16, 26), (16, 49), (48, 49), (48, 26)], color)
        path([(27, 34), (37, 34)], accent, 5)

    if name in {"archive", "extract", "extract-on-dark"}:
        color = WHITE if name.endswith("-on-dark") else BLUE
        archive(color, color)
        if name.startswith("extract"):
            path([(32, 36), (32, 55), (25, 48)], color)
            path([(32, 55), (39, 48)], color)
    elif name in {"folder", "open", "open-on-dark"}:
        color = WHITE if name.endswith("-on-dark") else BLUE
        path([(8, 21), (8, 50), (53, 50), (56, 27), (29, 27), (24, 20), (8, 20)], color)
        if name.startswith("open"):
            path([(8, 49), (16, 32), (56, 32)], color)
    elif name == "file":
        path([(16, 10), (35, 10), (49, 24), (49, 54), (16, 54), (16, 10)], INK)
        path([(35, 10), (35, 24), (48, 24)], INK)
        path([(24, 35), (41, 35)], INK, 3.5)
        path([(24, 43), (37, 43)], INK, 3.5)
    elif name == "home":
        path([(9, 30), (32, 11), (55, 30)], INK)
        path([(15, 28), (15, 52), (27, 52), (27, 37), (38, 37), (38, 52), (49, 52), (49, 28)], INK)
    elif name == "download":
        path([(31, 11), (31, 37), (20, 27)], INK)
        path([(31, 37), (42, 27)], INK)
        path([(12, 39), (12, 51), (51, 51), (51, 39)], INK)
    elif name == "add":
        path([(31, 14), (31, 50)], BLUE)
        path([(13, 32), (49, 32)], BLUE)
    elif name == "up":
        path([(32, 49), (32, 16), (20, 28)], INK)
        path([(32, 16), (44, 28)], INK)
    return image.resize((size, size), Image.Resampling.LANCZOS)


def png(image):
    buf = BytesIO()
    image.save(buf, format="PNG")
    return buf.getvalue()


def resource(kind, rid, data):
    header = struct.pack("<IIHHHHIHHII", len(data), 32, 0xFFFF, kind, 0xFFFF, rid, 0, 0x1030, 0, 0, 0)
    return header + data + b"\0" * (-len(data) % 4)


def main():
    ASSETS.mkdir(exist_ok=True)
    sizes = (16, 20, 24, 28, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 256)
    definitions = {
        101: "ziplit", 102: "archive", 103: "folder", 104: "file", 105: "home",
        106: "download", 107: "open", 108: "add", 109: "up", 110: "extract", 111: "open-on-dark", 112: "extract-on-dark",
    }
    resources = [resource(0, 0, b"")]
    image_id = 1
    for group, name in definitions.items():
        dimensions = sizes if group == 101 else (16, 20, 24, 32, 48)
        icons = bytearray(struct.pack("<HHH", 0, 1, len(dimensions)))
        ico_headers = bytearray(icons)
        ico_body = bytearray()
        for size in dimensions:
            data = png(artwork(name, size))
            if name == "ziplit":
                (ASSETS / f"Square44x44Logo.targetsize-{size}.png").write_bytes(data)
            header = struct.pack("<BBBBHHI", size % 256, size % 256, 0, 0, 1, 32, len(data))
            icons.extend(header + struct.pack("<H", image_id))
            ico_headers.extend(header + struct.pack("<I", 6 + 16 * len(dimensions) + len(ico_body)))
            ico_body.extend(data)
            resources.append(resource(3, image_id, data))
            image_id += 1
        resources.append(resource(14, group, icons))
        if group == 101:
            (ASSETS / "ZipLit.ico").write_bytes(ico_headers + ico_body)
    (ASSETS / "ZipLit.res").write_bytes(b"".join(resources))
    for name, size in (("StoreLogo", 50), ("Square44x44Logo", 44), ("Square150x150Logo", 150)):
        artwork("ziplit", size).save(ASSETS / (name + ".png"))


if __name__ == "__main__":
    main()
