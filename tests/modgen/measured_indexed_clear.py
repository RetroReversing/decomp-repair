"""Generators for measured_indexed_clear (tests/module_diff.py): a masked clearing loop and the measured rows around its global."""
from . import common


def variants(rng):
    c, slot, g = rng.choice([("i", "arg0", "D_80001000"), ("var_v1", "slot", "gTable"), ("n", "s", "g")])
    off = rng.choice(["0x10", "16", "0x10", "0x20U", "0x1cL", "0x10", "032", "0"])
    sp = rng.choice(["", " ", "\n        "])
    mask = rng.choice(["0xFF", "0xff", "0xFF", "0x7F"])
    loop = (f"{c} = 0;{sp}do {{{sp}*(s32 *) ((({c} & {mask}) * 4) + ((({slot} & 0xFF) * 0x400) + {g} + {off})) = 0;{sp}{c} += 1;{sp}}} "
            f"while ((u32) ({c} & 0xFF) < 0x100U);")
    if mask == "0x7F":
        loop = loop.replace("0x7F", "0xFF", 1) if rng.random() < .5 else loop
    decl = f"s32 {c};" if rng.random() < .93 else rng.choice([f"u32 {c};", f"s32 {c}, k;", ""])
    tail = rng.choice([""] * 8 + ["\n    return;"])
    body = f"    {decl}\n    {loop}{tail}"
    if rng.random() < .08:
        body = body.replace("= 0;", "= 0; /* z */", 1)
    sig_t = rng.choice([f"void func_80001234(s32 {slot}) {{"] * 6 + [f"void func_80001234(u32 {slot}) {{", f"void func_80001234(s32 {slot}, s32 b) {{"])
    ext = f"extern s32 {g};\n" if rng.random() < .93 else ""
    pre = ext + rng.choice([""] * 6 + ["#define FOO 1\n", f"#define X {c}\n", "typedef volatile s32 vs32;\n"])
    src = pre + sig_t + "\n" + body + "\n}\n"
    header = rng.choice(["", "", "", f"extern s32 {g};", "typedef volatile u32 V;", "#define __repair_clear_x 1"])
    try:
        o = int(off.rstrip("uUlL"), 0)
    except ValueError:
        o = 16
    rows = [(" ", "lui $v1, %hi(" + g + ")", ""), (" ", "lw $v1, %lo(" + g + ")($v1)", ""), (" ", f"addiu $v1, $v0, {o}", "nop"), (" ", "", "lui $v1, %hi(" + g + ")"),
            (" ", "", "lw $v1, %lo(" + g + ")($v1)"), (" ", "nop", f"sw $zero, 0x{o:x}($v0)")]
    # a hex offset in the rows reads back as the decimal the loop wrote
    if rng.random() < .1:
        rows[0] = (" ", "", rows[0][1])
    if rng.random() < .1:
        rows.pop(rng.randrange(len(rows)))
    if rng.random() < .1:
        rows.insert(2, (" ", "nop", ""))
    if rng.random() < .05:
        rows.append((" ", "lui $v1, %hi(" + g + ")", ""))
    return [src, "func_80001234" if rng.random() < .95 else "missing", header, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_indexed_clear.variants": variants}
