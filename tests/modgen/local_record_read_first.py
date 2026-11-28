"""Generators for local_record_read_first: a local record with two zero stores before a read-derived field."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n"


def make(rng):
    types = ["s16", "u16", "s32", "u32", "s8", "u8"]
    names = ["a", "b", "c", "d"]
    obj = rng.choice(["sp10", "rec", "cfg"])
    f = [rng.choice(names) for _ in range(3)] if rng.random() < .15 else rng.sample(names, 3)
    decl_fields = " ".join("%s %s;" % (rng.choice(types), n) for n in names if n in f or rng.random() < .5)
    if rng.random() < .1:
        decl_fields += " s32 *p;"
    rhs = rng.choice(["M2C_FIELD(arg0, s32 *, 8)", "(s16) M2C_FIELD(arg0, s16 *, 4)", "arg0", "M2C_FIELD(arg0, s32 *, 8) + 1",
                      "foo(M2C_FIELD(arg0, s32 *, 8))", "M2C_FIELD(%s, s32 *, 8)" % obj, "x = M2C_FIELD(arg0, s32 *, 8)"])
    decl = "    %sstruct { %s } %s;" % (rng.choice(["", "", "", "static "]), decl_fields, obj)
    body = [decl] + noise(rng, rng.randint(0, 1))
    if rng.random() < .1:
        body.append("    foo(&%s);" % obj)
    sep = rng.choice(["\n", " ", "\n\n    "])
    body.append("    %s.%s = 0;%s%s.%s = 0;%s%s.%s = %s;" % (obj, f[0], sep, obj if rng.random() < .95 else "zz", f[1], sep, obj, f[2], rhs))
    body += noise(rng, rng.randint(0, 2))
    pre = MACRO if rng.random() < .93 else ""
    if rng.random() < .05:
        pre += "typedef volatile s32 s32;\n"
    src = wrap(rng, NAME, "\n".join(body), pre=pre)
    return [src, NAME if rng.random() < .95 else "other", rng.choice(["", "", "typedef int T;\n"])]


FUNCTIONS = {"local_record_read_first.variants": make}
