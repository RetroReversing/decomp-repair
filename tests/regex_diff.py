"""Differential test of the Rust regex engine (rust/src/pyre.rs) against Python's `re`, on every literal pattern the
library uses (tools/harvest_patterns.py -> tools/patterns.tsv). For each pattern, texts are generated that match it
(by walking Python's own parse tree) and then mutated, so both matches and near-misses are compared, with the capture
spans of every group. Patterns the engine refuses (`err`) are listed: those keep Python's `re`.
Run: cargo build --release in rust/, then  python tests/regex_diff.py [texts-per-pattern] [only-substring]"""
import random
import re
import re._constants as C
import re._parser as P
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUNNER = ROOT / "rust" / "target" / "release" / "redif"
POOL = list("abcxyz_ABC019 \t\n(){}[];,=+-*/&|<>!.:#$%^~?'\"\\@é")


def hexs(s):
    return ".".join(f"{ord(c):x}" for c in s) or "-"


def unhex(h):
    return "" if h == "-" else "".join(chr(int(x, 16)) for x in h.split("."))


class Gen:
    def __init__(self, rng, flags):
        self.rng, self.flags, self.groups = rng, flags, {}

    def pick(self, ok):
        cands = [c for c in POOL if ok(c)]
        return self.rng.choice(cands) if cands else self.rng.choice(POOL)

    def in_items(self, items, ch):
        neg = False
        hit = False
        for op, av in items:
            if op is C.NEGATE:
                neg = True
            elif op is C.LITERAL:
                hit |= ord(ch) == av
            elif op is C.RANGE:
                hit |= av[0] <= ord(ch) <= av[1]
            elif op is C.CATEGORY:
                hit |= self.cat(av, ch)
        return hit != neg

    def cat(self, av, ch):
        name = str(av)
        base = ch.isdigit() if "DIGIT" in name else ch.isspace() if "SPACE" in name else (ch.isalnum() or ch == "_")
        return (not base) if "NOT" in name else base

    def swap(self, s):
        return "".join(c.swapcase() if self.flags & re.I and self.rng.random() < .5 else c for c in s)

    def run(self, p):
        out = []
        for op, av in p:
            if op is C.LITERAL:
                out.append(self.swap(chr(av)))
            elif op is C.NOT_LITERAL:
                out.append(self.pick(lambda c, av=av: c != chr(av)))
            elif op is C.ANY:
                out.append(self.pick(lambda c: c != "\n" or self.flags & re.S))
            elif op is C.IN:
                out.append(self.pick(lambda c, av=av: self.in_items(av, c)) if self.rng.random() < .5 or any(o is C.NEGATE for o, _ in av)
                           else self.from_set(av))
            elif op is C.CATEGORY:
                out.append(self.pick(lambda c, av=av: self.cat(av, c)))
            elif op is C.BRANCH:
                out.append(self.run(self.rng.choice(av[1])))
            elif op is C.SUBPATTERN:
                s = self.run(av[3])
                if av[0]:
                    self.groups[av[0]] = s
                out.append(s)
            elif op in (C.MAX_REPEAT, C.MIN_REPEAT, C.POSSESSIVE_REPEAT):
                lo, hi, sub = av
                hi = min(hi, lo + 3) if hi != C.MAXREPEAT else lo + 3
                out.append("".join(self.run(sub) for _ in range(self.rng.randint(lo, max(lo, hi)))))
            elif op is C.GROUPREF:
                out.append(self.groups.get(av, ""))
            elif op is C.GROUPREF_EXISTS:
                out.append(self.run(av[1] if av[0] in self.groups else (av[2] or [])))
            elif op is C.ATOMIC_GROUP:
                out.append(self.run(av))
            # AT, ASSERT, ASSERT_NOT: zero width, no text
        return "".join(out)

    def from_set(self, items):
        opts = []
        for op, av in items:
            if op is C.LITERAL:
                opts.append(chr(av))
            elif op is C.RANGE:
                opts.append(chr(self.rng.randint(av[0], min(av[1], av[0] + 200))))
        return self.rng.choice(opts) if opts else self.pick(lambda c: self.in_items(items, c))


def texts_for(pattern, flags, rng, count):
    try:
        tree = P.parse(pattern, flags)
    except Exception:
        return []
    out = []
    for _ in range(count):
        g = Gen(rng, flags)
        body = g.run(tree)
        pre = "".join(rng.choice(POOL) for _ in range(rng.randint(0, 6)))
        suf = "".join(rng.choice(POOL) for _ in range(rng.randint(0, 6)))
        t = pre + body + suf if rng.random() < .7 else body
        if t and rng.random() < .25:
            i = rng.randrange(len(t))
            t = t[:i] + rng.choice(["", rng.choice(POOL)]) + t[i + 1:]
        out.append(t)
    out.append("")
    out.append("".join(rng.choice(POOL) for _ in range(rng.randint(1, 20))))
    return out


def py_answer(rx, text, pos):
    m = rx.search(text, pos)
    if not m:
        return "none"
    return "m:" + " ".join("-" if m.span(g)[0] < 0 else "%d,%d" % m.span(g) for g in range(rx.groups + 1))


sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_dump  # noqa: E402  (with GOLDEN_OUT set, keeps agreeing cases for the pure-Rust tests)


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 12
    only = sys.argv[2] if len(sys.argv) > 2 else ""
    rng = random.Random(7)
    rows = [l.rstrip("\n").split("\t") for l in open(ROOT / "tools" / "patterns.tsv")]
    bad = refused = checked = hits = total = 0
    refusals = []
    for flags, ph in rows:
        flags, pattern = int(flags), unhex(ph)
        if only and only not in pattern:
            continue
        rx = re.compile(pattern, flags)
        cases = [(t, rng.choice([0, 0, 0, rng.randint(0, len(t))])) for t in texts_for(pattern, flags, rng, count)]
        if not cases:
            continue
        lines = "".join(f"{flags}\t{ph}\t{hexs(t)}\t{pos}\n" for t, pos in cases)
        try:
            got = subprocess.run([RUNNER], input=lines, capture_output=True, text=True, timeout=30)
        except subprocess.TimeoutExpired:
            print("TIMEOUT", repr(pattern))
            bad += 1
            continue
        answers = got.stdout.split("\n")
        if got.returncode:
            print("RUNNER FAILED", repr(pattern), got.stderr[-200:])
            bad += 1
            continue
        if answers[0] == "err":
            refused += 1
            refusals.append(pattern)
            continue
        checked += 1
        for (t, pos), a in zip(cases, answers):
            want = py_answer(rx, t, pos)
            total += 1
            hits += want != 'none'
            if want != a:
                bad += 1
                print(f"MISMATCH {pattern!r} flags={flags} text={t!r} pos={pos}: python {want} rust {a}")
                break
            golden_dump.offer("regex", ph, "regex", f"{flags}\t{ph}\t{hexs(t)}\t{pos}", a, "idle" if a == "none" else "fire")
    print(f"{hits}/{total} compared cases matched in Python")
    print(f"{checked} patterns agree or were checked, {bad} mismatching, {refused} refused by the engine")
    if refusals:
        Path(ROOT / "tools" / "refused.txt").write_text("\n".join(map(repr, refusals)) + "\n")
    sys.exit(1 if bad else 0)


main()
