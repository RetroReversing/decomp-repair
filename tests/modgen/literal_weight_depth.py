"""Generators for literal_weight_depth (tests/module_diff.py): the module's own tick loop mutated by text edits, plus small
random functions of loops (for/while/do/do-while-0) holding statements with float literals (zero, exponent, `1.`, `.5`)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("literal_weight_depth")["SOURCE"]
EDITS = [("1.0f", "0.0f"), ("2.0f", "0.0e5f"), ("1.0f", ".5"), ("0.0f", "1e3f"), ("for (i = 0; i < 7; i++) {", "while (i < 7) {"),
         ("for (i = 0; i < 7; i++) {", "do {"), ("        *(f32 *)(p + 12) = 0.0f;\n    }", "        *(f32 *)(p + 12) = 0.0f;\n    } while (i);"),
         ("*(f32 *)(arg0 + 4) = 2.0f;", "do { *(f32 *)(arg0 + 4) = 2.0f; } while (0);"), ("p = arg0 + i * 16;", "p = arg0 + i * 16; asm(\"nop\");"),
         ("s32 i;", "s32 i; f32 z;"), ("arg1 != 0", "arg1 != 0.5f"), ("u8 *p;", "u8 *p;\n#if 1"), ("1.0f", "1.f"), ("1.0f", "a1.0f"),
         ("0.0f;", "0.0f; do { p = arg0; } while (0);"), ("    s32 i;", "    s32 i, j;"), ("1.0f", "1.5e-400"), ("{\n        p", "{\n        while (i) { i = 2.5f; }\n        p")]
NAMES = ["a", "b", "c", "n"]
LITS = ["0.0f", "1.0f", "2.5", ".5f", "1.", "0.", "1e3f", "0.0e5", ".0", "3.25F", "7"]


def block(rng, depth, lines, pad):
    for _ in range(rng.randint(1, 4)):
        k, n = rng.random(), rng.choice(NAMES)
        lit = rng.choice(LITS)
        if k < .4 or depth > 2:
            lines.append(pad + rng.choice([f"{n} = {lit};", f"g({n}, {lit});", f"{n} = {n} * {lit};", f"{n}++;", f"{n} = {n} + 1;"]))
        elif k < .55:
            lines.append(pad + f"for ({n} = 0; {n} < {rng.randint(2, 9)}; {n}++) {{")
            block(rng, depth + 1, lines, pad + "  ")
            lines.append(pad + "}")
        elif k < .7:
            lines.append(pad + f"while ({n} < {lit}) {{")
            block(rng, depth + 1, lines, pad + "  ")
            lines.append(pad + "}")
        elif k < .8:
            lines.append(pad + "do {")
            block(rng, depth + 1, lines, pad + "  ")
            lines.append(pad + rng.choice(["} while (a);", "} while (0);", "} while ( 0 ) ;"]))
        elif k < .9:
            lines.append(pad + f"if ({n} > {lit}) {{")
            block(rng, depth + 1, lines, pad + "  ")
            lines.append(pad + "}")
        else:
            lines.append(pad + f"if ({n}) {n} = {lit};")


def small(rng):
    decl = [f"  f32 {n};" for n in rng.sample(NAMES, rng.randint(2, 4))]
    lines = []
    block(rng, 0, lines, "  ")
    if rng.random() < .03:
        lines.insert(rng.randint(0, len(lines)), '  asm("nop");')
    return "void f(s32 x) {\n" + "\n".join(decl + lines) + "\n}\n"


def args(rng):
    if rng.random() < .4:
        return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3)), rng.choice(["tick"] * 12 + ["nope"])]
    return [small(rng), rng.choice(["f"] * 25 + ["nope"])]


FUNCTIONS = {"literal_weight_depth.variants": args}
