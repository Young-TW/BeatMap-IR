"""Compare two dumps. Numbers may differ by display rounding only."""
import re
import sys


def same(left, right):
    # BMIR stores the file which exists; games also accept another letter case
    # or audio extension.
    left, right = (re.sub(r"\.(wav|ogg|mp3)\b", "", text.lower()) for text in (left, right))
    if left == right:
        return True
    try:
        a, b = float(left), float(right)
    except ValueError:
        return False
    return abs(a - b) <= max(0.02, 1e-5 * abs(a))


before, after = (open(path, encoding="utf-8").read().splitlines() for path in sys.argv[1:3])
changed = [(a, b) for a, b in zip(before, after)
           if len(a.split()) != len(b.split()) or not all(map(same, a.split(), b.split()))]
if len(before) != len(after):
    print(f"{len(before)} lines became {len(after)}")
for a, b in changed:
    print(f"< {a}\n> {b}")
sys.exit(bool(changed) or len(before) != len(after))
