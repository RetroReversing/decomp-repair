"""Generators for masked_select_steps (tests/module_diff.py): `c = (u8) -(x != 0xFF) | 0x60;` selects (plain and masked,
with spoilers) and loaded narrow table values in call loops."""
import random


def select(rng, out):
    cond = rng.choice(["x != 0xFF", "x == 0xFF", "(f & 0x1000) == 0", "(arr[i] & 0x10) != 0", "(f & 0x1000) == 0x0", "g[2] != 7",
                       "x != 010", "(a & b) == 0", "x", "(t[u[1]] & 4) == 0", "v != 0x1234567890123456789012345678901234567890"])
    bits = rng.choice(["0x60", "0x7F", "96", "0"])
    form = rng.choice(["(u8) -(%s) | %s;"] * 8 + ["(u8) -(%s) %s;", "(u8) -(%s | %s);"])
    if "|)" in form or form.endswith("%s;") and "|" not in form:
        return f"    {out} = (u8) -({cond}) {bits};"
    if form.startswith("(u8) -(%s | "):
        return f"    {out} = (u8) -({cond} | {bits});"
    lead = rng.choice(["    "] * 6 + ["\t", ""])
    return f"{lead}{out} = (u8) -({cond}) | {bits};"


def loop(rng, v):
    table = rng.choice(["tab", "tab", "other"])
    head = rng.choice(["for (i = 0; i < n; i++) {", "while (i < n) {", "do {", "for (;;) {"])
    callee = rng.choice(["draw(v);", "f(v, 1);", "v = 3;", "if (v) { g(); }", "while (z) { h(); }"])
    load = rng.choice([f"    {v} = {table}[i];", f"    {v} = {table}[i + 1] ;", f"    {v} = {table};", f"    q = {table}[i];"])
    end = "} while (i < n);" if head == "do {" else "}"
    return f"    {head}\n    {load}\n        {callee}\n    {end}"


def args(rng):
    v = rng.choice(["c", "c", "w"])
    decl = rng.choice([f"    s32 {v};", f"    u32 {v};", f"    int {v};", f"    unsigned int {v};", f"    u8 {v};", f"    s32 {v} = 0;"])
    body = []
    for _ in range(rng.randint(0, 3)):
        body.append(select(rng, v))
    if rng.random() < .8:
        body.append(loop(rng, v))
    if rng.random() < .3:
        body.append(select(rng, v))
    src = "void func_80001(u8 *arr, int n) {\n" + decl + "\n    int i;\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .1:
        src = "#define X 1\n" + src.replace("\n}\n", "\n#if 1\n}\n#endif\n")
    header = rng.choice(["extern u8 tab[];", "extern u16 tab[8];", "extern s32 tab[];", "", "extern u16 tab[]; extern u8 tab[];", "extern u8 other [4];"])
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), header]


FUNCTIONS = {"masked_select_steps.variants": args}
