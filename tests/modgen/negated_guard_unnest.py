"""Generators for negated_guard_unnest: a nest of negated guards over one value, in void and value functions."""
from . import common


def arm(rng, ind, depth):
    lit = rng.choice(["1", "3", "4", "5"])
    cond = rng.choice([f"G == {lit}", f"G != {lit}", f"G != {lit}", f"G < {lit}", f"a && b", f"(G == {lit})", f"!(G >= {lit})", f"G == {lit} || x"])
    pad = "    " * depth
    inner = ""
    if depth < 3 and rng.random() < .75:
        inner = arm(rng, ind, depth + 1)
    body = f"{pad}    D = {rng.randint(0, 9)};\n"
    end = rng.choice(["return;", "return;", "return;", "return 1;", "break;"])
    extra = rng.choice(["", "", "", f"{pad}    int t = 1;\n", f"{pad}    /* c */\n", f"{pad}lbl:\n", f"{pad}#if 1\n"])
    first = rng.random() < .5
    seq = (inner + body) if first or inner == "" else (body + inner)
    tail = f"{pad}    {end}\n" if rng.random() < .85 else ""
    return f"{pad}if ({cond}) {{\n{extra}{seq if inner else body}{tail}{pad}}}\n"


def variants(rng):
    void = rng.random() < .7
    parts = []
    for _ in range(rng.randint(1, 3)):
        parts.append(arm(rng, "", 1))
    end = rng.choice(["    D = 1;\n", "    return;\n", "    return 2;\n", "", "    D = 1;\n    return;\n"])
    mid = rng.choice(["", "", "    else\n"])
    head = "extern int G;\nextern int D;\n\n" + ("void" if void else "int") + " f(void) {\n"
    src = head + "".join(p.replace("\n    ", "\n    ", 1) for p in parts) + mid + end + "}\n"
    if rng.random() < .15:
        src = src.replace("    if (", "    if (", 1)
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"negated_guard_unnest.variants": variants}
