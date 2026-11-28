"""Generators for settile_clamp_locals (tests/module_diff.py): SetTile commands as macro calls or ->w0/->w1 stores."""
from .wave3_m_common import func

T = "((ts & 0xF) << 14)"
S = "((ws & 0xF) << 4)"
FIRST = ["0xF5100000", "0xF5000000 | ((fmt & 7) << 21)", "0xF5100000 | (((n + 7) >> 3) << 9)", "0xF6100000", "0xf5abcdef", "0xF5100000 ", "0xFD100000", "0xE6000000"]


def second(rng):
    parts = [T, S, rng.choice(["0x07000000", "((i & 7) << 24)", "(i & 0xF)", "0"])]
    if rng.random() < .1:
        parts.append(rng.choice(["((cm & 3) << 18)", "((c & 3) << 8)", "((x) << 8)"]))
    if rng.random() < .1:
        parts = [p for p in parts if p not in (T, S)] or ["0"]
        parts.append(rng.choice([T, S]))
    rng.shuffle(parts)
    word = " | ".join(parts)
    if rng.random() < .25:
        word = "(" + word + ")"
    if rng.random() < .2:
        word = "n, " + word if False else word
    if rng.random() < .15:
        word = "0x01000000 | (" + word + ")"
    return word


def command(rng):
    w0, w1 = rng.choice(FIRST), second(rng)
    form = rng.random()
    if form < .5:
        return "    G(gfx, %s, %s);" % (w0, w1)
    if form < .7:
        return "    CMD(%s, %s);" % (w0, w1)
    if form < .9:
        return "    g->w0 = %s;\n    g->w1 = %s;" % (w0, w1)
    if form < .95:
        return "    g.w0 = %s;\n    x = 1;\n    g.w1 = %s;" % (w0, w1)
    return "    foo(a, %s, %s, 3);" % (w0, w1)


def variants(rng):
    pre = rng.choice(["", "    s32 a;\n", "    int fmt;\n    unsigned char *p;\n", "    Gfx *g;\n    s32 a, b;\n", "\n", "    s32 cms;\n"] if rng.random() < .05
                     else ["", "    s32 a;\n", "    int fmt;\n    unsigned char *p;\n", "    Gfx *g;\n    s32 a, b;\n", "\n"])
    cmds = "\n".join(command(rng) for _ in range(rng.randint(0, 4)))
    if rng.random() < .1:
        cmds += "\n    /* G(gfx, 0xF5100000, %s | %s); */" % (T, S)
    body = pre + ("    a = 0;\n" if rng.random() < .3 else "") + cmds + "\n    return;"
    return [func(rng, body, name="func_80001234"), "func_80001234" if rng.random() < .96 else "zz"]


FUNCTIONS = {"settile_clamp_locals.variants": variants}
