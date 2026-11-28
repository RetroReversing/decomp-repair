"""Generators for pointer_byte_difference: `p - (s32) &sym` where p is a wide pointer or array."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    sites = []
    decls = []
    for k in range(rng.randint(1, 3)):
        p = rng.choice(["p", "q", "end", "buf"])
        t = rng.choice(["s32", "u8", "char", "void", "Foo", "unsigned", "s16", "u32"])
        shape = rng.random()
        if shape < .5:
            decls.append("    %s%s *%s%s;" % (rng.choice(["", "const ", "static ", "register "]), t, rng.choice(["", "*"]), p))
        elif shape < .8:
            decls.append("    %s %s[%s];" % (t, p, rng.choice(["4", ""])))
        elif shape < .9:
            decls.append("    %s %s;" % (t, p))
        cast = rng.choice(["(s32)", "(u32)", "( int )", "(unsigned int)", "(unsigned)", "(long)", "(s16)"])
        amp = rng.choice(["&", "& ", ""])
        pre = rng.choice(["", "x = ", "len = ", "return ", "foo(", "*", "&", "(s32)"])
        sites.append("    %s%s - %s %s%s%s;" % (pre, p, cast, amp, rng.choice(["start", "D_80001000"]), ")" if pre == "foo(" else ""))
    body = decls + noise(rng, 1) + sites + noise(rng, rng.randint(0, 1))
    pre = ""
    if rng.random() < .4:
        pre = "extern %s *p;\nextern s32 end[];\n" % rng.choice(["s32", "u8"])
    return [wrap(rng, NAME, "\n".join(body), pre=pre), NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"pointer_byte_difference.variants": make}
