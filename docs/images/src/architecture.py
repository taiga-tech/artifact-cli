"""Generate the README architecture diagram in light and dark variants.

Run from the repository root: `mise run docs:images`, or
`python3 docs/images/src/architecture.py`. Writes:

- docs/images/architecture-light.svg
- docs/images/architecture-dark.svg
- docs/images/src/architecture.html (both variants, for checking and review)

The layout follows the diagram-design skill's default skin, with system
fonts so the SVG renders the same inside a GitHub <img>.
"""

from pathlib import Path

OUT = Path(__file__).resolve().parent.parent
W, H = 912, 400

SANS = "system-ui, -apple-system, 'Segoe UI', Helvetica, Arial, sans-serif"
MONO = "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace"

SKINS = {
    "light": {
        "paper": "#f5f5f5",
        "ink": "#2d3142",
        "muted": "#4f5d75",
        "soft": "#5a6580",
        "accent": "#bf4520",
        "accent_tint": "rgba(191,69,32,0.08)",
        "link": "#2e5aa8",
        "rgb": "45,49,66",
        "store_fill": "#ffffff",
    },
    "dark": {
        "paper": "#2d3142",
        "ink": "#f5f5f5",
        "muted": "#bfc0c0",
        "soft": "#949eb2",
        "accent": "#f08a59",
        "accent_tint": "rgba(240,138,89,0.10)",
        "link": "#739fdf",
        "rgb": "245,245,245",
        "store_fill": "#393e53",
    },
}

# name, x, y, w, h, tag, title, sublabel, kind
NODES = [
    ("agent", 32, 48, 184, 64, "USER", "You or an AI agent", "artifact --json", "user"),
    ("local", 32, 168, 184, 64, "FILES", "Local project", ".artifact.toml + files", "store"),
    ("cli", 332, 158, 200, 84, "CLI", "artifact", "Rust binary", "focal"),
    ("creds", 322, 304, 220, 64, "AUTH", "Claude Code credentials", "Keychain or .credentials.json", "store"),
    ("api", 668, 108, 220, 64, "API", "api.anthropic.com", "list, publish, share, db", "ext"),
    ("host", 668, 248, 220, 64, "FILES", "Artifact file host", "*.frame.claudeusercontent.com", "ext"),
]

# path d, color role, label, label x, label y (baseline), double-headed
EDGES = [
    ("M 216,80 H 424 Q 432,80 432,88 V 158", "muted", "RUNS", 320, 70, False),
    ("M 216,200 H 332", "accent", "PULL / PUSH", 274, 190, True),
    ("M 432,304 V 242", "muted", "READ ONLY", 482, 277, False),
    ("M 532,186 H 552 Q 560,186 560,178 V 148 Q 560,140 568,140 H 668", "link", "OAUTH BEARER", 618, 130, False),
    ("M 532,214 H 552 Q 560,214 560,222 V 272 Q 560,280 568,280 H 668", "muted", "ASSET TOKEN", 618, 270, False),
]

ZONES = [
    (16, 20, 540, 364, "YOUR MACHINE"),
    (652, 80, 252, 260, "CLAUDE SERVICES"),
]


def node(s, n):
    _, x, y, w, h, tag, title, sub, kind = n
    rgb = s["rgb"]
    if kind == "focal":
        fill, stroke, tag_stroke, tag_fill = s["accent_tint"], s["accent"], s["accent"], s["accent"]
    elif kind == "store":
        fill, stroke, tag_stroke, tag_fill = s["store_fill"], s["ink"], f"rgba({rgb},0.40)", s["ink"]
    elif kind == "user":
        fill, stroke, tag_stroke, tag_fill = "rgba(79,93,117,0.10)", s["soft"], s["soft"], s["soft"]
    else:
        fill, stroke, tag_stroke, tag_fill = f"rgba({rgb},0.03)", f"rgba({rgb},0.30)", f"rgba({rgb},0.30)", s["soft"]
    tag_w = 8 + 7 * len(tag)
    cx = x + w / 2
    name_y = y + h / 2 + 4
    return f"""
  <rect x="{x}" y="{y}" width="{w}" height="{h}" rx="6" fill="{s['paper']}"/>
  <rect x="{x}" y="{y}" width="{w}" height="{h}" rx="6" fill="{fill}" stroke="{stroke}" stroke-width="1"/>
  <rect x="{x + 8}" y="{y + 8}" width="{tag_w}" height="14" rx="2" fill="none" stroke="{tag_stroke}" stroke-width="0.8"/>
  <text x="{x + 8 + tag_w / 2}" y="{y + 18.5}" fill="{tag_fill}" font-size="9" font-family="{MONO}" text-anchor="middle" letter-spacing="0.08em">{tag}</text>
  <text x="{cx}" y="{name_y + 2}" fill="{s['ink']}" font-size="15" font-weight="600" font-family="{SANS}" text-anchor="middle">{title}</text>
  <text x="{cx}" y="{name_y + 20}" fill="{s['muted']}" font-size="11" font-family="{MONO}" text-anchor="middle">{sub}</text>"""


def svg(variant):
    s = SKINS[variant]
    slug = f"architecture-{variant}"
    rgb = s["rgb"]
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-labelledby="{slug}-title {slug}-desc">',
        f'<title id="{slug}-title">How artifact-cli works</title>',
        f'<desc id="{slug}-desc">You or an AI agent run the artifact CLI, which pulls and pushes a local project, reads Claude Code credentials read-only, calls api.anthropic.com with the OAuth token, and downloads files from the artifact file host with a separate asset token only.</desc>',
        "<defs>",
    ]
    for marker, role in (("arrow", "muted"), ("arrow-accent", "accent"), ("arrow-link", "link")):
        out.append(
            f'<marker id="{slug}-{marker}" markerWidth="8" markerHeight="6" refX="7" refY="3" orient="auto-start-reverse"><polygon points="0 0, 8 3, 0 6" fill="{s[role]}"/></marker>'
        )
    out.append("</defs>")
    out.append(f'<rect width="100%" height="100%" fill="{s["paper"]}"/>')
    for x, y, w, h, label in ZONES:
        lw = 16 + 7 * len(label)
        out.append(
            f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="8" fill="none" stroke="rgba({rgb},0.14)" stroke-width="0.8"/>'
            f'<rect x="{x + 12}" y="{y - 7}" width="{lw}" height="14" rx="2" fill="{s["paper"]}"/>'
            f'<text x="{x + 12 + lw / 2}" y="{y + 3.5}" fill="{s["soft"]}" font-size="9" font-family="{MONO}" text-anchor="middle" letter-spacing="0.14em">{label}</text>'
        )
    for d, role, *_rest in EDGES:
        double = _rest[-1]
        marker = {"muted": "arrow", "accent": "arrow-accent", "link": "arrow-link"}[role]
        start = f' marker-start="url(#{slug}-{marker})"' if double else ""
        width = "1.4" if role == "accent" else "1.2"
        out.append(
            f'<path d="{d}" fill="none" stroke="{s[role]}" stroke-width="{width}"{start} marker-end="url(#{slug}-{marker})"/>'
        )
    for _d, role, label, lx, ly, _double in EDGES:
        lw = 12 + 6.4 * len(label)
        out.append(
            f'<rect x="{lx - lw / 2:.1f}" y="{ly - 10}" width="{lw:.1f}" height="14" rx="2" fill="{s["paper"]}"/>'
            f'<text x="{lx}" y="{ly}" fill="{s[role]}" font-size="10" font-family="{MONO}" text-anchor="middle" letter-spacing="0.08em">{label}</text>'
        )
    for n in NODES:
        out.append(node(s, n))
    out.append("</svg>")
    return "\n".join(out) + "\n"


def main():
    light, dark = svg("light"), svg("dark")
    (OUT / "architecture-light.svg").write_text(light, encoding="utf-8")
    (OUT / "architecture-dark.svg").write_text(dark, encoding="utf-8")
    html = f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>How artifact-cli works</title>
<style>
body {{ margin: 0; padding: 32px; background: #f5f5f5; font-family: {SANS}; }}
.wrap {{ overflow-x: auto; margin-bottom: 32px; }}
svg {{ display: block; width: 100%; min-width: {W}px; }}
</style>
</head>
<body>
<h1>How artifact-cli works</h1>
<div class="wrap">
{light}</div>
<div class="wrap">
{dark}</div>
</body>
</html>
"""
    (Path(__file__).resolve().parent / "architecture.html").write_text(html, encoding="utf-8")


if __name__ == "__main__":
    main()
