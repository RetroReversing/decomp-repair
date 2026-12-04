"""Generator for record_lifetime_recovery.variants: a source with all three ingredients at once (two constructor results that can share a local,
paired field stores in two orders, a captured narrow store followed later by a foldable three-store sum), then random edits that break one
ingredient at a time, so the composition reaches its sequence in part of the cases and stops at each stage in the others."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen import narrow_store_repairs as ns, pointer_result_repairs as pr  # noqa: E402

GOOD = """void f(Rec *r, s32 x, s32 y, s32 n) {
    Obj *p;
    Obj *q2;
    s32 t;
    s32 k;
    s16 w;
    s32 s;
    p = make(x);
    use(p);
    q2 = make(y);
    use(q2);
    k = 5;
    w = k + 2;
    s = 3;
    r->a = 1;
    r->b = (t = x + y);
    r->c = 4;
    foo(n);
    r->a = s;
    r->a = r->a + w;
    r->a = r->a + 3;
    r->a = x;
    r->b = y;
    r->b = n;
    r->a = k;
}
"""
EDITS = [("q2 = make(y);", "q2 = y;"), ("use(p);", "use(p, q2);"), ("Obj *q2;", "Other *q2;"), ("r->b = (t = x + y);", "r->b = (t = foo(x));"),
         ("foo(n);", ""), ("r->a = r->a + w;", "r->a = r->a + n;"), ("r->a = r->a + 3;", "r->a = r->a + 99999999;"), ("r->b = n;", "r->c = n;"),
         ("r->b = y;", "r->b = bar(y);"), ("s16 w;", "s32 w;"), ("k = 5;", "k = 500000;"), ("r->a = k;", "r->a = n;")]


def args(rng):
    h = ns.TYPEDEFS if rng.random() < .95 else ""
    h += rng.choice(["typedef struct { s16 a; s16 b; s32 c; } Rec;\n"] * 6 + ["typedef struct { s32 a; s16 b; s32 c; } Rec;\n", "typedef struct { u8 a; s16 b; float c; } Rec;\n"])
    h += rng.choice(["typedef struct Obj { int v; } Obj;\n"] * 4 + ["#define use(x) sink(x)\n", ""])
    if rng.random() < .7:
        s = GOOD
        for _ in range(rng.choice((0, 0, 1, 1, 2))):
            old, new = rng.choice(EDITS)
            s = s.replace(old, new, 1)
    elif rng.random() < .5:
        s = "void f(Rec *r, s32 x, s32 y, s32 n) {\n" + ns.body(rng) + "}\n"
    else:
        s = pr.src(rng)
    return [s, rng.choice(["f"] * 30 + ["nope"]), h, rng.choice(["mips"] * 5 + ns.ARCHES)]


FUNCTIONS = {"record_lifetime_recovery.variants": args}
