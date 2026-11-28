"""Generators for call_index_temps_pointer (tests/module_diff.py): m2c's temporaries line followed by the call that uses them once each."""
from . import common

KINDS = ["u16", "u8", "s16", "u32", "s32"]
BASES = ["tri", "D_80001000", "(arg0 + 4)", "p->idx", "sp10"]
IDS = ["a1", "a2", "v0", "t0", "a3"]


def read(rng, kind, base, off):
    off_s = rng.choice([str(off), hex(off)]) if rng.random() < .998 else "010"
    return f"(*((%s *) (((char *) (%s)) + %s)))" % (kind, base, off_s)


def source(rng):
    ind = "  "
    out = ["void f(void) {", ind + "s32 a1, a2, v0, t0;"]
    for _ in range(rng.randint(1, 2)):
        kind = rng.choice(KINDS)
        if rng.random() < .15:
            kind2 = rng.choice(KINDS)
        else:
            kind2 = kind
        base = rng.choice(BASES)
        size = {"u8": 1, "s8": 1, "u16": 2, "s16": 2, "u32": 4, "s32": 4}[kind]
        idsx = rng.sample(IDS, rng.randint(2, 4))
        stmts = []
        for k, v in enumerate(idsx):
            off = size * k + (1 if rng.random() < .05 else 0)
            r = read(rng, kind2 if k == 1 else kind, base, off)
            e = rng.choice([f"{r} * 3", f"{r}", f"F + (({r}) * 0xC)", f"{r} * 0xC", f"{r} + 1", f"{r} * 2"])
            stmts.append(f"{v} = {e};")
        sep = rng.choice([" ", " ", "  "])
        line = ind + sep.join(stmts)
        if rng.random() < .05:
            line = line.replace(";", "", 1)
        out.append(line)
        args = []
        for v in idsx:
            args.append(rng.choice([f"F + ({v} * 4)", f"F + ({v} * 0xC)", f"{v}", f"G + ({v} * 3)", f"({v})", f"{v} + {v}"]))
        call = f"func({', '.join(['&plane'] + args)});"
        if rng.random() < .2:
            call = call.replace("func", "x = func")
        out.append(ind + call)
        if rng.random() < .15:
            out.append(ind + rng.choice(idsx) + rng.choice([" = 1;", " + 1;", " == 2;"]))
        if rng.random() < .15:
            out.append(ind + common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"call_index_temps_pointer.variants": variants}
