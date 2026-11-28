"""Generators for loop_repairs (tests/module_diff.py): string-style latches, `do { p[0]; p += 4; i++ } while (i < n)` loops
over a stepped pointer, and `base[i * stride + k]` loops, with the guards and tails the module tests for."""
from . import common

TYPES = ["s32", "u32", "f32", "u8", "s16", "int", "char", "double", "void", "T"]


def latch(rng):
    lab, ptr, val, needle = rng.sample(["again", "loop", "p", "s", "c", "ch", "needle", "x"], 4)
    mid = f"    {lab}: {ptr} += 1; if ({val} == 0) return NULL; {val} = *{ptr}; if ({val} == {needle}) return {ptr}; goto {lab};"
    if rng.random() < .1:
        mid = mid.replace("NULL", rng.choice(["0", "NULL"]), 1).replace("+= 1", rng.choice(["+= 2", "+= 1"]))
    tail = rng.choice(["}\n    return " + ptr + ";\n}"] * 6 + ["}\n    return q;\n}", "}\n}"])
    extra = f"    {lab}2: x;\n" if rng.random() < .1 else ""
    return f"char *f(char *{ptr}) {{\n{extra}    while (1) {{\n{mid}\n    {tail}\n"


def stepped(rng, void=False):
    idx, bound = rng.choice([("i", "n"), ("j", "count"), ("k", "len")])
    ptr = rng.choice(["p", "q"])
    ty = rng.choice(TYPES[:8])
    base = rng.choice(["arg0", "buf", "data"])
    stride = rng.choice(["4", "8", "2", "16"] * 3 + ["65", "0", "08"])
    init = rng.choice([f"    {ty} *{ptr} = {base};", f"    {ty} *{ptr};\n    {ptr} = {base};", f"    {ty} *{ptr};", f"    int {ptr} = {base};"])
    accs = ", ".join(f"{ptr}[{rng.choice(['0', '1', '2'])}]" for _ in range(rng.randint(1, 3)))
    inner = [f"        sum += {accs};", f"        {ptr} += {stride};"]
    if rng.random() < .8:
        inner.append(f"        {idx}++;")
    else:
        inner.append(rng.choice([f"        {idx} += 1;", f"        {idx} += 2;", f"        {idx} = {idx} + 1;", f"        {idx}++; {idx}++;"]))
    if rng.random() < .1:
        inner.append(f"        {ptr} += 1;")
    if rng.random() < .1:
        inner.append(f"        y = {ptr};")
    if rng.random() < .1:
        inner.append("        break;")
    pre = f"    {idx} = {rng.choice(['0', '1'])};" if rng.random() < .9 else ""
    guard = f"    if ({bound} > 0) " if rng.random() < .8 else "    "
    post = rng.choice(["", "", "", f"    z = {ptr};"])
    rtype = "void" if void else "int"
    return f"{rtype} f({TYPES[0]} {bound}, {ty} *{base}) {{\n{init}\n{pre}\n{guard}do {{\n" + "\n".join(inner) + f"\n    }} while ({idx} < {bound});\n{post}\n}}\n"


def strided(rng):
    idx, bound = rng.choice([("i", "n"), ("j", "count")])
    base = rng.choice(["a", "buf"])
    ty = rng.choice(TYPES[:8])
    stride = rng.choice(["2", "4", "8", "70", "4"])
    accs = []
    for _ in range(rng.randint(1, 3)):
        accs.append(f"{base}[{idx} * {stride}{rng.choice(['', '', ' + 1', ' + 2', '+3'])}]")
    if rng.random() < .05:
        accs.append(f"{base}[{idx} * {rng.choice(['3', '8'])}]")
    if rng.random() < .03:
        accs.append(base)
    head = rng.choice([f"{ty} *{base}", f"{ty} * {base}", f"{ty} {base}"])
    pre = f"    {idx} = 0;" if rng.random() < .9 else ""
    guard = rng.choice(["    if (" + bound + " > 0) "] * 4 + ["    ", "    f(1);\n    "])
    void = "void" if rng.random() < .85 else "int"
    return f"{void} f({head}, s32 {bound}) {{\n{pre}\n{guard}do {{\n        y += {' + '.join(accs)};\n        {idx}++;\n    }} while ({idx} < {bound});\n}}\n"


def source(rng):
    r = rng.random()
    if r < .25:
        text = latch(rng)
    elif r < .6:
        text = stepped(rng, rng.random() < .8)
    else:
        text = strided(rng)
    if rng.random() < .04:
        text = text.replace("{\n", "{\n#define Q 1\n", 1)
    if rng.random() < .04:
        text = text.replace("{\n", "{\n    volatile int v;\n", 1)
    if rng.random() < .05:
        text += common.c_text(rng, 3)
    return text


def variants(rng):
    text = source(rng)
    if rng.random() < .85:
        text = text.rstrip("\n")  # the span of the function then ends at its last brace: the guard and latch tails can match
    return [text, "f"]


FUNCTIONS = {"loop_repairs.variants": variants}
