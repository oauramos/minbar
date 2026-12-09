#!/bin/sh
# fonts/HackNerdFont-MinBar.ttf: Hack Nerd Font Regular cut down to ASCII,
# Latin-1 and the icons MinBar's code draws (every private-use character in
# crates/), so the bar ships its icon font instead of asking for a cask.
# Run it again after adding an icon to the code.
#
#   scripts/hack-subset.sh <HackNerdFont-Regular.ttf>
#
# The source is HackNerdFont-Regular.ttf from a Nerd Fonts release (Hack.zip;
# the committed subset comes from Nerd Fonts 3.5.1, Hack 3.003). Needs
# pyftsubset (fonttools): `nix shell nixpkgs#python3Packages.fonttools`.
set -eu
src=${1:?usage: scripts/hack-subset.sh <HackNerdFont-Regular.ttf>}
cd "$(dirname "$0")/.."
icons=$(python3 - <<'PY'
import pathlib, re
cps = set()
for p in pathlib.Path("crates").rglob("*.rs"):
    t = p.read_text(errors="ignore")
    cps.update(ord(c) for c in t if 0xE000 <= ord(c) <= 0xF8FF or 0xF0000 <= ord(c) <= 0xFFFFD)
    for m in re.finditer(r"\\u\{([0-9a-fA-F]+)\}", t):
        o = int(m.group(1), 16)
        if 0xE000 <= o <= 0xF8FF or 0xF0000 <= o <= 0xFFFFD:
            cps.add(o)
print(",".join(f"U+{c:04X}" for c in sorted(cps)))
PY
)
echo "icons: $icons"
"${PYFTSUBSET:-pyftsubset}" "$src" \
  --unicodes="U+0020-007E,U+00A0-00FF,$icons" \
  --layout-features='*' --name-IDs='*' --name-languages='*' --name-legacy \
  --notdef-outline --output-file=fonts/HackNerdFont-MinBar.ttf
ls -l fonts/HackNerdFont-MinBar.ttf
