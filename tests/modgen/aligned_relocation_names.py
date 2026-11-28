"""Generators for aligned_relocation_names (tests/module_diff.py)."""
from . import common

NAMES = ["D_80001000", "gVar", "func_8000", "foo", "bar_1", "baz"]


def ins(rng, missing=None, name=None, kind=None):
    name = name or rng.choice(NAMES)
    q = "?" if (rng.random() < .5 if missing is None else missing) else ""
    kind = kind or rng.choice(["hi", "lo", "call", "call", "junk"])
    if kind == "call":
        return rng.choice(["jal ", "jal  ", "jal\t"]) + q + name + rng.choice(["", "", "", "\n", " "])
    if kind == "junk":
        return rng.choice(["lw v0, 0(a0)", "addiu a0, a0, 4", "jal 0x80000000", ""])
    off = rng.choice(["", "", "+0x10", "+0x4"])
    return rng.choice(["lui a0, ", "lw v0, ", "addiu a0, a0, "]) + f"%{kind}({q}{name}{off})" + rng.choice(["", "(a0)", ""])


def rows(rng, names):
    out = []
    for _ in range(rng.randint(0, 5)):
        name = rng.choice(names + NAMES[:2])
        cand = ins(rng, missing=rng.random() < .85, name=name)
        tgt = cand.replace("?", "")
        if rng.random() < .8:
            tgt = tgt.replace(name, rng.choice(NAMES) if rng.random() < .3 else "T_" + name)
        if rng.random() < .1:
            tgt = ins(rng)
        out.append([rng.choice(["i", "i", "i", "r", ""]) if rng.random() < .15 else "i", tgt, cand])
    return out


def reference(rng):
    return [ins(rng)]


def replacement(rng):
    names = rng.sample(NAMES, rng.randint(0, 3))
    src = "\n".join(rng.choice(["x = {n};", "{n}(0);", "// {n}", "#define {n} 1", "{c}", "y = {n} + {m};"]).format(
        n=rng.choice(names or NAMES), m=rng.choice(NAMES), c=common.c_text(rng, 3)) for _ in range(rng.randint(1, 4)))
    if rng.random() < .85:
        src += "\n" + "\n".join(f"u32 {n};" for n in names)
    rs = rows(rng, names)
    # make every name appear with evidence most of the time
    for n in names:
        if rng.random() < .85:
            kind = rng.choice(["hi", "call"])
            cand = ins(rng, True, n, kind)
            rs.append(["i", cand.replace("?", "").replace(n, "T_" + n), cand])
            if kind == "hi" and rng.random() < .8:
                cand = ins(rng, True, n, "lo")
                rs.append(["i", cand.replace("?", "").replace(n, "T_" + n), cand])
    header = rng.choice(["", "", "extern u32 T_x;", "extern u32 %s;" % rng.choice(NAMES)])
    args = [src, rs, names + ([names[0]] if names and rng.random() < .2 else [])]
    if rng.random() < .6:
        args.append(header)
    return args


FUNCTIONS = {"aligned_relocation_names.reference": reference, "aligned_relocation_names.replacement": replacement}
