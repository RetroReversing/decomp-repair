"""Generators for neighbour_store_spelling (tests/module_diff.py): menu-style arms ending in byte stores to adjacent globals."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"
TYPES = ["u8", "u8", "u8", "s16", "s32", "char", "float", "weird"]


def make(rng):
    base = 0x80001000
    decls = {}
    pre = []
    for k in rng.sample(range(0, 12), rng.randint(2, 6)):
        n = "D_%08X" % (base + k + rng.choice([0, 0, 0, 1, 2]))
        t = rng.choice(TYPES[:3]) if rng.random() < .7 else rng.choice(TYPES)
        decls[n] = t
        pre.append("extern %s %s;" % (t, n))
    names = list(decls)
    body = []
    for _ in range(rng.randint(1, 7)):
        n = rng.choice(names) if rng.random() < .93 else "D_%08X" % (base + 3)
        c = rng.random()
        if c < .6:
            body.append("    %s %s = %s;" % (rng.choice(["", "if (a) ", "} else "]) if False else "", n, rng.choice(["v", "0", "arg0 + 1", "x == 3"])) if False else "    %s = %s;" % (n, rng.choice(["v", "0", "arg0 + 1"])))
        elif c < .7:
            body.append("    x->%s = 1;" % n)
        elif c < .8:
            body.append("    if (%s == 1) { y = 2; }" % n)
        elif c < .9:
            body.append("    %s += 1;" % n)
        else:
            body.append("    { %s = v; }" % n)
        body += noise(rng, rng.randint(0, 1))
    hdr_decl = [p for p in pre if rng.random() < .5]
    in_src = [p for p in pre if p not in hdr_decl]
    header = "\n".join(hdr_decl)
    if rng.random() < .15:
        header = "/* " + header + " */ // " + "\n".join(pre[:1])
    src = "\n".join(in_src) + "\n" + wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "other"] + ([header] if rng.random() < .85 else [])


FUNCTIONS = {"neighbour_store_spelling.variants": make}
