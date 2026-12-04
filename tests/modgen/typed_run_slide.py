"""Generators for typed_run_slide (tests/module_diff.py): a typed entity updater of tests/test_typed_run_slide.py, composed from random
statements over a struct pointer, a stepped local, a chain, a table read and calls."""
from . import common

STRUCT = "typedef struct { u16 x; s16 scale; s32 vx, vy; u16 type; u8 slot, flag, state; s32 arr[2]; } Ent;\n"
MEMBERS = ["x", "scale", "vx", "vy", "type", "slot", "flag", "state", "arr", "missing"]


def stmt(rng):
    m = rng.choice(MEMBERS)
    k = rng.random()
    if k < .3:
        return f"self->{m} = {rng.choice(['0', '1', '0x1400', 'tries'])};"
    if k < .4:
        return f"self->{m} += {rng.randint(1, 3)};"
    if k < .5:
        return f"self->{m} = self->{rng.choice(MEMBERS)} = 0;"
    if k < .6:
        return f"self->{m} = next[self->{rng.choice(['slot', 'flag', 'x'])}];"
    if k < .7:
        return rng.choice(["tries++;", "++tries;", "tries--;", "n++;"])
    if k < .78:
        return rng.choice(["step(self);", "step(&tries);", "g();"])
    if k < .86:
        return f"self->{m} = self->{rng.choice(MEMBERS)};"
    if k < .93:
        return f"tries = tries + {rng.randint(1, 3)};"
    return f"n = {rng.choice(['tries', '0', 'self->x'])};"


def args(rng):
    decl = [STRUCT.replace(" s32 arr[2];", "") if rng.random() < .3 else STRUCT,
            "void step(Ent *);", "extern u16 next[];" if rng.random() < .85 else "extern u16 next;"]
    body = [stmt(rng) for _ in range(rng.randint(3, 8))]
    if rng.random() < .3:
        body.insert(rng.randint(0, len(body)), "if (tries > 1000) { break; }")
    inner = "\n".join("        " + b for b in body)
    loop = f"    while (touching(self)) {{\n{inner}\n    }}\n" if rng.random() < .4 else "\n".join("    " + b for b in body) + "\n"
    local = "    u16 tries;\n    s32 n;\n    tries = 0;\n" + ("    use(&tries);\n" if rng.random() < .1 else "")
    src = "".join(l + "\n" for l in decl[:1] + ["s32 touching(Ent *);", "void g(void);"] + decl[1:]) + f"void f(Ent *self) {{\n{local}{loop}}}\n"
    header = rng.choice(["", "", "extern Ent gEnt;"])
    return [src, rng.choice(["f"] * 14 + ["h"]), header]


FUNCTIONS = {"typed_run_slide.variants": args}
