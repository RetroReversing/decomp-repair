"""Generators for global_read_via_base (tests/module_diff.py): D_xxxxxxxx globals a few bytes apart, read in assorted ways."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"
ADDRS = [0x800AD1E4, 0x800AD200, 0x800AD204, 0x800AD2F0, 0x800AD400, 0x800AD1E8]
TYPES = ["s32", "u32", "s16", "extern s32", "unsigned int", "float", "u8", "return", "const u16", "struct Foo"]


def decl(rng, a):
    t = rng.choice(TYPES[:5] if GOOD[0] else TYPES)
    arr = rng.choice(["", "", "", "", "", "[]", "[4]"] if GOOD[0] else ["", "[]", "[4]"])
    ex = rng.choice(["extern ", "", "extern "])
    return "%s%s D_%08X%s;" % (ex if not t.startswith("extern") else "", t, a, arr)


GOOD = [True]


def make(rng):
    GOOD[0] = rng.random() < .7
    addrs = rng.sample(ADDRS, rng.randint(2, 4))
    decls = [decl(rng, a) for a in addrs]
    body = []
    for k in range(rng.randint(2, 5)):
        a = addrs[k] if k < len(addrs) and GOOD[0] else rng.choice(addrs)
        n = "D_%08X" % a
        body.append("    " + rng.choice([
            "x = %s;" % n, "foo(%s);" % n, "x = %s + %s;" % (n, n), "x = &%s;" % n, "y = %s[2];" % n, "x = %s - 1;" % n, "x = %s;" % n, "y = s.%s;" % n, "%s = 3;" % n, "x = %s [1];" % n, "x = a & %s;" % n]))
        body += noise(rng, rng.randint(0, 1))
    where = rng.random()
    inside = "\n".join(decls) if where < .2 else ""
    pre = "" if where < .2 else "\n".join(decls) + "\n"
    hdr = "\n".join(decls[:1]) + "\n/* c */ // x\n" if rng.random() < .3 else ""
    return [wrap(rng, NAME, inside + "\n" + "\n".join(body) if inside else "\n".join(body), pre=pre), NAME if rng.random() < .95 else "other", hdr]


FUNCTIONS = {"global_read_via_base.variants": make}
