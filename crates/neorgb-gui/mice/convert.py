#!/usr/bin/env -S uv run --script
# /// script
# dependencies = ["svgelements", "lxml"]
# ///
"""Make the drawings of mice for the button window from those of Piper.

    git clone https://github.com/libratbag/piper
    uv run crates/neorgb-gui/mice/convert.py piper/data/svgs

Reads the SVGs there and in own/ (same format, see Piper's data/svgs/README.md) and writes
next to this file one SVG per drawing, in dark colours and without lines, and
../qml/MouseDrawings.js with the outline of each button and where its line starts.
"""
import configparser, copy, json, re, sys
from pathlib import Path

from lxml import etree
from svgelements import SVG, Group, Matrix, Path as Outline, Rect, Shape

HERE = Path(__file__).parent
SVGNS = "{http://www.w3.org/2000/svg}"
NAMES = {"white": "#ffffff", "black": "#000000", "gray": "#808080", "grey": "#808080"}


def dark(m):
    """Piper draws light grey on white; the app is dark."""
    h = m.group(1)
    if len(h) == 3:
        h = "".join(c * 2 for c in h)
    r, g, b = (int(h[i : i + 2], 16) / 255 for i in (0, 2, 4))
    light = 0.3 * r + 0.59 * g + 0.11 * b
    # Piper mostly uses the lightest greys: spread them.  Lines come out brighter than areas.
    light = light**2.5
    lo, hi = (0x24, 0x2A, 0x39), (0x7C, 0x88, 0xA6)
    return "#" + "".join(f"{round(h_ + (l_ - h_) * light):02x}" for l_, h_ in zip(lo, hi))


def recolour(text):
    text = re.sub(r"(?<=[:\"'\s])(white|black|gr[ae]y)(?=[;\"'])", lambda m: NAMES[m.group(1)], text)
    return re.sub(r"#([0-9a-fA-F]{6}|[0-9a-fA-F]{3})(?![0-9a-zA-Z_-])", dark, text)


def shapes(node):
    if isinstance(node, Group):
        for child in node:
            yield from shapes(child)
    elif isinstance(node, Shape):
        yield node


def by_id(node, found):
    if getattr(node, "id", None) is not None:
        found.setdefault(node.id, node)
    if isinstance(node, Group):
        for child in node:
            by_id(child, found)
    return found


def outline(node):
    """Everything the button consists of, as polygons."""
    out = []
    for s in shapes(node):
        for part in Outline(s).as_subpaths():
            part, points = Outline(part), []
            for seg in part:
                n = 1 if type(seg).__name__ in ("Move", "Line", "Close") else 8
                points += [seg.point(i / n) for i in range(1, n + 1)] if seg.end is not None else []
            xy = []
            for p in points:
                q = (round(p.x, 1), round(p.y, 1))
                if not xy or q != xy[-1]:
                    xy.append(q)
            if len(xy) > 2:
                out.append(xy)
    return out


def convert(file):
    svg = SVG.parse(str(file), reify=True)
    ids = by_id(svg, {})
    buttons = {}
    for key in ids:
        m = re.fullmatch(r"button(\d+)-leader", key or "")
        if not m or f"button{m[1]}" not in ids:
            continue
        end = ids[key].bbox()
        path = ids.get(f"button{m[1]}-path")
        rects = [s for s in shapes(path) if isinstance(s, Rect) and s.id != key] if path is not None else []
        polygons = outline(ids[f"button{m[1]}"])
        if not polygons or end is None:
            print(f"  {file.name}: button {m[1]} has no outline", file=sys.stderr)
            continue
        if rects:
            box = max((r.bbox() for r in rects), key=lambda b: (b[2] - b[0]) * (b[3] - b[1]))
        else:
            xs, ys = zip(*(p for poly in polygons for p in poly))
            box = (min(xs), min(ys), max(xs), max(ys))
        at = [round((box[0] + box[2]) / 2, 1), round((box[1] + box[3]) / 2, 1)]
        buttons[int(m[1])] = {"at": at, "left": end[0] < at[0], "y": end[1], "p": polygons}

    tree = etree.parse(str(file), etree.XMLParser(remove_comments=True, remove_blank_text=True))
    root = tree.getroot()
    for child in list(root):
        if child.tag not in (SVGNS + "defs", SVGNS + "style") and child.get("id") != "Device":
            root.remove(child)
    device = root.find(f"{SVGNS}g[@id='Device']")
    if device is None:
        raise ValueError("no layer Device")
    for el in root.iter():
        for a in list(el.attrib):
            if "inkscape" in a or "sodipodi" in a:
                del el.attrib[a]
    etree.cleanup_namespaces(root)
    box = Group(ids["Device"]).bbox() if "Device" in ids else None
    w, h = float(svg.width), float(svg.height)
    text = etree.tostring(root, encoding="unicode")
    if file.parent.name != "own":  # ours are drawn for the dark window
        text = recolour(text)
    if box:  # only the mouse itself; the lines next to it took up the rest
        x, y, x2, y2 = max(0, box[0] - 4), max(0, box[1] - 4), min(w, box[2] + 4), min(h, box[3] + 4)
        vb = svg.viewbox
        k = (vb.width / w) if vb is not None and vb.width else 1
        ox, oy = (vb.x or 0, vb.y or 0) if vb is not None else (0, 0)
        new = f'width="{x2 - x:.1f}" height="{y2 - y:.1f}" viewBox="{ox + x * k:.3f} {oy + y * k:.3f} {(x2 - x) * k:.3f} {(y2 - y) * k:.3f}"'
        head = re.search(r"<svg[^>]*>", text).group(0)
        text = text.replace(head, re.sub(r'\s(width|height|viewBox)="[^"]*"', "", head).replace("<svg", "<svg " + new, 1), 1)
    else:
        x, y, x2, y2 = 0, 0, w, h
    moved = {}
    for b, d in sorted(buttons.items()):
        moved[b] = {
            "at": [round(d["at"][0] - x, 1), round(d["at"][1] - y, 1)],
            "p": [[round(v, 1) for q in poly for v in (q[0] - x, q[1] - y)] for poly in d["p"]],
        }
    side = lambda left: [b for b, d in sorted(buttons.items(), key=lambda t: t[1]["y"]) if d["left"] == left]
    return text, {"w": round(x2 - x, 1), "h": round(y2 - y, 1), "left": side(True), "right": side(False), "buttons": moved}


def main(piper):
    look = configparser.ConfigParser()
    look.read([piper / "svg-lookup.ini", HERE / "own" / "svg-lookup.ini"])
    match = {}
    for s in look.sections():
        for m in look[s]["DeviceMatch"].split(";"):
            if len(m.split(":")) >= 3:
                match[":".join(m.split(":")[1:3])] = Path(look[s]["Svg"]).stem
    for old in HERE.glob("*.svg"):
        old.unlink()
    drawings = {}
    files = {f.name: f for d in (piper, HERE / "own") for f in d.glob("*.svg")}  # ours win
    for _, file in sorted(files.items()):
        try:
            text, drawings[file.stem] = convert(file)
        except Exception as e:
            print(f"  {file.name} left out: {e!r}", file=sys.stderr)
            continue
        (HERE / file.name).write_text(text)
    match = {k: v for k, v in sorted(match.items()) if v in drawings}
    js = ["// Written by mice/convert.py from the drawings of Piper (GPL-2.0-or-later) and mice/own.",
          ".pragma library", "", "var match = " + json.dumps(match, separators=(",", ":")), "", "var drawings = {"]
    js += [f"{json.dumps(k)}: {json.dumps(v, separators=(',', ':'))}," for k, v in drawings.items()]
    (HERE.parent / "qml" / "MouseDrawings.js").write_text("\n".join(js) + "\n}\n")
    print(len(drawings), "drawings for", len(match), "devices")


main(Path(sys.argv[1]))
