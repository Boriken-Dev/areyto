"""Draw areyto's marks and render their PNGs with headless Chrome."""

import argparse
import math
from pathlib import Path
import struct
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parent.parent
APP = Path("clients/app")
DOCS = Path("docs/assets")
DARK = "#0A1A1A"
PALETTES = {
    "dark": ("#5FE0D8", "#FFB454", "#F4FAF9"),
    "light": ("#0B7E7C", "#D9691E", "#0A2B2A"),
    "mono": ("currentColor", "currentColor", "currentColor"),
}

# Hand-drawn lowercase letter outlines on a common baseline at y=76.
WORD = (
    (0, "M4 43Q6 26 27 26Q49 26 49 46V76H40V69Q34 77 22 77Q3 77 3 62"
        "Q3 47 24 47H39V45Q39 34 27 34Q16 34 14 43ZM24 55Q13 55 13 62"
        "Q13 69 24 69Q39 69 39 55Z"),
    (56, "M3 27H12V35Q18 25 31 26V36Q13 34 13 52V76H3Z"),
    (91, "M49 54H12Q13 69 28 69Q37 69 43 63L48 69Q40 77 27 77"
         "Q2 77 2 52Q2 26 27 26Q50 26 49 54ZM12 46H39Q38 34 27 34Q15 34 12 46Z"),
    (145, "M0 27H11L25 63L39 27H50L28 80Q23 94 11 94H4V86H10Q16 86 19 78L20 74Z"),
    (198, "M10 13H20V27H34V35H20V61Q20 69 28 69H34V76Q30 77 25 77"
          "Q10 77 10 63V35H1V27H10Z"),
    (236, "M27 26Q52 26 52 52Q52 77 27 77Q2 77 2 52Q2 26 27 26Z"
          "M27 35Q12 35 12 52Q12 68 27 68Q42 68 42 52Q42 35 27 35Z"),
)


def path(points, colour, width):
    return (f'<path d="{points}" fill="none" stroke="{colour}" stroke-width="{width:g}" '
            'stroke-linecap="round" stroke-linejoin="round"/>')


def group(transform, body):
    return f'<g transform="{transform}">\n{body}\n</g>'


def figure(colour, width, head, hand, *, small=False):
    # Joining the limbs at a shared point keeps the silhouette round when enlarged, and one shared thigh
    # stroke avoids a thin sliver between the knees at large sizes.
    legs = "L20 88L10 140" if small else "L34 100L30 148M12 100L4 138"
    body = f"M0 0L-17 37L-46 100{legs}M-17 37L22 44L{hand[0]} {hand[1]:.2f}"
    return path(body, colour, width) + f'\n<circle r="{head:g}" fill="{colour}"/>'


def ring(main, lead):
    radius, scale, width = 82, 1.03, 14
    # The hand lands on the circle at its local x coordinate.
    hand_x = 33
    hand_y = (math.sqrt(radius**2 - (hand_x * scale)**2) - radius) / scale
    dancers = [f'<circle cx="256" cy="256" r="{radius}" fill="none" '
               f'stroke="{main}" stroke-width="{width}"/>']
    for index in (1, 2, 3, 4, 5, 0):
        dancers.append(group(
            f"rotate({index * 60 + 9} 256 256) translate(256 {256 + radius}) scale({scale})",
            figure(lead if index == 0 else main, width / scale, 19, (hand_x, hand_y)),
        ))
    return "\n".join(dancers)


def row(main, lead):
    scale, width = 1.5, 18

    def line_y(x):
        t = (x - 44) / 430
        return (1 - t)**2 * 176 + 2 * (1 - t) * t * 214 + t**2 * 112

    dancers = [path("M44 176Q259 214 474 112", main, width)]
    for x in (94, 238, 382):
        y = line_y(x)
        dancers.append(group(
            f"translate({x} {y:.2f}) scale({scale})",
            figure(lead if x == 382 else main, width / scale, 18, (33, (line_y(x + 33 * scale) - y) / scale)),
        ))
    return "\n".join(dancers)


def sign_in_row(main, lead):
    """Eight dancers on a gently waving line that runs past both edges; the last but one leads."""
    scale, width, y_mid, amp, start, step = 0.94, 11.5, 42, 26, -60, 460

    def wave_y(x):
        span = int((x - start) // step)
        t = (x - (start + span * step)) / step
        sign = 1 if span % 2 == 0 else -1
        return y_mid + 2 * t * (1 - t) * sign * amp

    curve = (f"M{start} {y_mid}Q{start + step // 2} {y_mid + amp} {start + step} {y_mid}"
             f"T{start + 2 * step} {y_mid}T{start + 3 * step} {y_mid}")
    dancers = [path(curve, main, width)]
    positions = tuple(80 + index * 160 for index in range(8))
    for index, x in enumerate(positions):
        y = wave_y(x)
        dancers.append(group(
            f"translate({x} {y:.2f}) scale({scale})",
            figure(lead if index == 6 else main, width / scale, 18, (33, (wave_y(x + 33 * scale) - y) / scale)),
        ))
    return "\n".join(dancers)


def dancer(main, lead, *, small=False):
    scale, width = 2.35, 46 if small else 24
    # The middle of the quadratic lies directly under the head.
    y = (126 + 2 * 170 + 78) / 4
    hand_x = 33
    t = (268 + hand_x * scale - 78) / 380
    hand_y = ((1 - t)**2 * 126 + 2 * (1 - t) * t * 170 + t**2 * 78 - y) / scale
    mark = path("M78 126Q268 170 458 78", main, width)
    mark += "\n" + group(
        f"translate(268 {y}) scale({scale})",
        figure(lead, width / scale, 25 if small else 20, (hand_x, hand_y), small=small),
    )
    return group("translate(-12 0)", mark)


def word(colour):
    outlines = "\n".join(f'<path transform="translate({x})" d="{d}"/>' for x, d in WORD)
    return f'<g fill="{colour}" fill-rule="evenodd">\n{outlines}\n</g>'


def banner_lockup():
    return (group("translate(87 -106) scale(1.15)", row(*PALETTES["dark"][:2]))
            + "\n" + group("translate(678 95) scale(1.82)", word(PALETTES["dark"][2])))


def svg(body, box, size=None):
    x, y, width, height = box
    out_width, out_height = size or (width, height)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{out_width}" height="{out_height}" '
            f'viewBox="{x} {y} {width} {height}">\n{body}\n</svg>\n')


def tile(radius, scale, small=False):
    mark = (dancer("#FFFFFF", PALETTES["dark"][1], small=True) if small
            else ring("#FFFFFF", PALETTES["dark"][1]))
    return (f'<rect width="512" height="512" rx="{radius}" fill="{DARK}"/>\n'
            + group(f"translate(256 256) scale({scale}) translate(-256 -256)", mark))


def artwork():
    for name, draw, (top, height) in (
        ("ring", ring, (0, 512)), ("dancer", dancer, (38, 478)), ("row", row, (92, 340)),
    ):
        for mode, (main, lead, ink) in PALETTES.items():
            mark = draw(main, lead)
            yield Path(f"brand/{name}-{mode}.svg"), svg(mark, (0, top, 512, height))
            lettering = group(f"translate(550 {top + height / 2 - 116:g}) scale(2.6)", word(ink))
            yield Path(f"brand/{name}-{mode}-word.svg"), svg(mark + "\n" + lettering, (0, top, 1320, height))

    favicon = tile(104, 0.98, small=True)
    yield APP / "web/favicon.svg", svg(favicon, (0, 0, 512, 512), (32, 32))
    yield APP / "web/brand-ring.svg", svg(ring("#000000", "#000000"), (0, 0, 512, 512))
    yield APP / "assets/sign-in-row.svg", svg(sign_in_row("#a00001", "#a00002"), (0, 0, 1280, 208))
    yield DOCS / "logo.svg", svg(tile(104, 0.98, small=True), (0, 0, 512, 512))
    yield DOCS / "favicon.svg", svg(favicon, (0, 0, 512, 512), (32, 32))

    banner = f'<rect width="1280" height="400" rx="22" fill="{DARK}"/>\n{banner_lockup()}'
    yield Path("brand/banner.svg"), svg(banner, (0, 0, 1280, 400))


def raster_artwork():
    regular = tile(104, 0.82)
    # At 0.77 scale the entire ring and its strokes fit in the central 40%-radius circle.
    maskable = tile(0, 0.77)
    for name, size, body in (
        ("favicon.png", 32, tile(104, 0.98, small=True)),
        ("icons/apple-touch-icon.png", 180, tile(0, 0.82)),
        ("icons/icon-192.png", 192, regular),
        ("icons/icon-512.png", 512, regular),
        ("icons/maskable-192.png", 192, maskable),
        ("icons/maskable-512.png", 512, maskable),
    ):
        yield APP / "web" / name, (size, size), svg(body, (0, 0, 512, 512), (size, size))
    yield APP / "assets/sign-in-ring.png", (168, 168), svg(regular, (0, 0, 512, 512), (168, 168))
    social = (f'<rect width="1280" height="640" fill="{DARK}"/>\n'
              + group("translate(0 120)", banner_lockup()))
    yield DOCS / "social.png", (1280, 640), svg(social, (0, 0, 1280, 640))


def screenshot(chrome, scratch, size, source):
    width, height = size
    page = scratch / "render.html"
    png = scratch / "render.png"
    png.unlink(missing_ok=True)
    page.write_text(
        '<!doctype html><meta charset="utf-8"><style>body{margin:0}svg{display:block}</style>\n' + source,
        encoding="utf-8",
    )
    with subprocess.Popen(
        [str(chrome), "--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars",
         "--force-device-scale-factor=1", "--default-background-color=00000000",
         f"--user-data-dir={scratch / 'chrome'}", f"--window-size={width},{height}",
         f"--screenshot={png}", page.as_uri()],
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    ) as browser:
        deadline = time.monotonic() + 45
        try:
            while time.monotonic() < deadline:
                if png.is_file():
                    try:
                        data = png.read_bytes()
                    except OSError:
                        data = b""
                    # Chrome may leave its process alive after writing the last chunk.
                    if data.endswith(b"IEND\xaeB\x60\x82"):
                        return data
                if browser.poll() is not None:
                    raise RuntimeError(f"Chrome exited without a complete PNG ({browser.returncode})")
                time.sleep(0.1)
            raise TimeoutError(f"Chrome did not render {width}x{height}")
        finally:
            try:
                browser.wait(timeout=2)
            except subprocess.TimeoutExpired:
                browser.terminate()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="check generated files without rewriting them")
    parser.add_argument("--chrome", type=Path, help="Chrome executable to render and compare PNGs")
    args = parser.parse_args()
    mismatches = []

    def output(name, data):
        dest = ROOT / name
        if args.check:
            if not dest.is_file() or dest.read_bytes() != data:
                mismatches.append(name)
        else:
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)

    for name, source in artwork():
        output(name, source.encode("utf-8"))
    for name, size, source in raster_artwork():
        if args.chrome:
            with tempfile.TemporaryDirectory(prefix="areyto-brand-", ignore_cleanup_errors=True) as temp:
                output(name, screenshot(args.chrome.resolve(), Path(temp), size, source))
        elif args.check:
            dest = ROOT / name
            header = dest.read_bytes()[:24] if dest.is_file() else b""
            expected = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" + struct.pack(">II", *size)
            if header != expected:
                mismatches.append(name)
    for name in mismatches:
        print(f"Out of date: {name}")
    return int(bool(mismatches))


if __name__ == "__main__":
    raise SystemExit(main())
