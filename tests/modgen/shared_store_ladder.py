"""Generators for shared_store_ladder (tests/module_diff.py): the module's own m2c ladder source (goto form and a hand-flattened
form), mutated so each guard of the compound step (copy changes between, calls, effects in conditions, loops, narrow scratch
locals, other writes) fires or not."""
from . import common

C = common.test_constants("shared_store_ladder")
SOURCE = C["SOURCE"]
ONE = SOURCE.split('    M2C_FIELD(obj, s32 *, 0x14) = temp;')[0] + '}\n'
EDITS = [
    ("temp = 0;", "temp = 0;"), ("M2C_FIELD(obj, s32 *, 0x10) = temp;\n", "M2C_FIELD(obj, s32 *, 0x10) = temp;\n    temp = 0;\n"),
    ("M2C_FIELD(obj, s32 *, 0x10) = temp;\n", "M2C_FIELD(obj, s32 *, 0x10) = temp;\n    M2C_FIELD(obj, s32 *, 0x18) = 1;\n"),
    ("M2C_FIELD(obj, s32 *, 0x10) = temp;\n", "M2C_FIELD(obj, s32 *, 0x10) = temp;\n    M2C_FIELD(other, s32 *, 0x18) = 1;\n"),
    ("M2C_FIELD(obj, s32 *, 0x10) = temp;\n", "M2C_FIELD(obj, s32 *, 0x10) = temp;\n    obj->q = 1;\n"),
    ("var_v0 = 6;", "notify();\n        var_v0 = 6;"), ("gMode == 0", "get() == 0"), ("gMode == 0", "(gMode = 0) == 0"), ("gMode == 2", "gMode++ == 2"),
    ("s8 var_v0;", "u8 var_v0;"), ("s8 var_v0;", "s32 var_v0;"), ("s8 var_v0;", "int var_v0;"), ("var_v0 = 5;", "var_v0 = 0x85;"), ("var_v0 = 5;", "var_v0 = 05;"),
    ("var_v0 = 5;", "var_v0 = 5u;"), ("var_v0 = 7;", "var_v0 = temp;"), ("(s32) (temp + 0x100)", "(temp + 0x100)"), ("(s32) (temp + 0x100)", "temp - 0x100"),
    ("(s32) (temp + 0x200)", "temp * 2"), ("(s32) (temp + 0x300)", "(s32) (temp + 0x300);\n        temp = 1"), ("goto block_9;", "goto block_8;"),
    ("block_9:\n", "block_9:\n        count++;\n"), ("temp + 0x40", "temp + 0x40 + 1"), ("M2C_FIELD(obj, s32 *, 0x14) + 0x60", "temp + 0x60"),
    ("M2C_FIELD(obj, s32 *, 0x14) + 0x50", "temp + 0x50"), ("    if (gMode == 0) {\n        var_v0_2", "    while (go) {\n    if (gMode == 0) {\n        var_v0_2"),
    ("s32 var_v0_2;", "s32 var_v0_2;\n    s32 i;"), ("gMode != 1", "gMode != 1 && z"), ("} else {\n        M2C_FIELD(obj, s32 *, 0x10)", "} else if (z) {\n        M2C_FIELD(obj, s32 *, 0x10)"),
    ("var_v0_2", "var_v0"), ("0x100", "0x1"), ("0x200", "0x1"), ("s32 temp;", "s32 temp;\n    s32 temp2;"), ("temp = M2C_FIELD(src, s32 *, 0x10);", "temp = M2C_FIELD(src, s32 *, 0x10);\n    for (;;) { }"),
    ("spawn", "other"), ("M2C_FIELD(obj, s8 *, 0x20) = var_v0;", "M2C_FIELD(obj, s8 *, 0x20) = var_v0 + 1;"), ("M2C_FIELD(obj, s8 *, 0x20) = var_v0;", "M2C_FIELD(obj, s8 *, 0x20) = var_v0;\n        var_v0 = 1;"),
    ("M2C_FIELD(obj, s32 *, 0x10) = temp;", "obj->x = temp;"), ("M2C_FIELD(obj, s32 *, 0x10)", "obj->x"),
]


def flat(rng):
    """A ladder already written without goto: scratch locals and compound-able updates."""
    n = rng.randint(1, 4)
    wide = rng.choice(["s32", "u32", "int", "s8", "u8", "s16"])
    lines = ["    p->angle = t;"]
    for k in range(rng.randint(0, 2)):
        lines.append(rng.choice(["    p->spread = 0;", "    q->other = 1;", "    t2 = 4;", "    M2C_FIELD(p, s32 *, 0x4) = 2;"]))
    arms = []
    for i in range(n):
        upd = rng.choice([f"p->angle = t + {rng.choice(['0x10', '2', '3u', '40'])};", f"p->angle = p->angle + {i + 1};", f"p->angle = (s32) (t - {i + 1});", "p->angle = t * 2;"])
        arms.append(f"{upd}\n        v = {rng.choice(['1', '0x90', '3u', '04', 'x'])};\n        p->spread = v;")
    kw = "if (mode == 0) {\n        " + arms[0] + "\n    }"
    for i, a in enumerate(arms[1:], 1):
        kw += f" else if (mode == {i}) {{\n        {a}\n    }}"
    if rng.random() < .15:
        kw = kw.replace("mode == 1", "get(mode) == 1")
    if rng.random() < .1:
        kw = kw.replace("{\n        p->angle", "{\n        foo();\n        p->angle", 1)
    lines.append("    " + kw)
    return f"void f(s32 mode, struct S *p, s32 t) {{\n    {wide} v;\n    s32 t2;\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    r = rng.random()
    if r < .55:
        src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
        name = "spawn"
    elif r < .8:
        src = common.mutate(rng, ONE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
        name = "spawn"
    else:
        src = flat(rng)
        name = "f"
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return [src, name if rng.random() < .97 else "other"]


FUNCTIONS = {"shared_store_ladder.variants": args}
