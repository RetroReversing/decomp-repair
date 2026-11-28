"""Generator for inline_float_vector_scale.variants (tests/module_diff.py): three scaled components and the target's loads."""
from . import jcommon


def case(rng):
    kind = rng.choice(["f32", "f32", "float"])
    arr = rng.choice(["vector", "v", "p"])
    scale = rng.choice(["0.125f", "0.125f", "1.f", ".5F", "2.0e3f", "3.", "7", ".25f"])
    sc = [scale] * 3
    if rng.random() < .1:
        sc[2] = rng.choice(["0.25f", scale])
    names = rng.choice([("x", "y", "z"), ("a", "b", "c")])
    idx = ["0", "1", "2"] if rng.random() < .9 else ["0", "2", "1"]
    sp = rng.choice([" ", "  ", "\n    "])
    decl = rng.choice([f"{kind} *{arr}", f"{kind} * {arr}", f"s32 *{arr}", f"{kind} {arr}", f"u8 *q, {kind} *{arr}"])
    stmts = "\n    ".join(f"{kind} {n} = {arr}[{i}] * {s};" for n, i, s in zip(names, idx, sc))
    src = f"void f({decl}) {{{sp}\n    {stmts}\n    output(x, y, z);\n}}"
    if rng.random() < .1:
        src = "inline static float __repair_float_mul(f32 a, f32 b) { return a; }\n" + src
    src = jcommon.mutate(rng, src, [("f32", ["float", "f64"]), ("0]", ["0 ]", "3]"]), ("void", ["static void", "extern void"])], .05, .05)
    r = rng.sample(["$f2", "$f4", "$f6", "$f8", "$f10"], 3)
    base = rng.choice(["$a0", "$a0", "$a1"])
    off = [rng.choice(["0", "", "0x0"]), rng.choice(["4", "0x4"]), rng.choice(["8", "0x8"])]
    if rng.random() < .05:
        off[0] = rng.choice(["00", "010", "0x0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"])
    lines = []
    sc_reg = "$f0"
    for k in range(3):
        lines.append(f"lwc1 {r[k]}, {off[k]}({base})")
        lines.append(f"mul.s {r[k]}, {r[k]}, {sc_reg if rng.random() < .93 else '$f12'}")
    if rng.random() < .15:
        lines = lines[:2] + ["nop"] * rng.randint(0, 20) + lines[2:]
    asm = "\n".join(lines) + "\n"
    if rng.random() < .1:
        asm = "/* 0 */ " + asm.replace("\n", " /* x */\n")
    asm = jcommon.mutate(rng, asm, [("$a0", ["$a1"]), ("mul.s", ["add.s"])], .05, .05)
    header = rng.choice(["", "", "extern float __repair_float_mul;", "f32 x;"])
    return [src, rng.choice(["f"] * 9 + ["g"]), rng.choice(["mips"] * 9 + ["arm"]), asm, header]


FUNCTIONS = {"inline_float_vector_scale.variants": case}
