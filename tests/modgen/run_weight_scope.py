"""Generators for run_weight_scope (tests/module_diff.py): the module's own spawner mutated by text edits (labels, case arms,
initialised declarations, struct locals, typeof table bases, asm, directives, do-scopes already there) plus small random functions of
nested if/else/loops/blocks over declared locals, so the unit kinds, the statement-end reading and the refusals all run.
`units` carries a dict in the Python set's (random) order: its wrapper sorts it."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402
from decomprepair import run_weight_scope  # noqa: E402

SOURCE = test_constants("run_weight_scope")["SOURCE"]
EDITS = [("scale = 0.5f;", "scale = 0.5f; asm(\"nop\");"), ("f32 scale;\n", "f32 scale;\n    union { u8 *p; s32 v; } ph;\n"),
         ("s32 buf;\n", "s32 buf, other = 3;\n"), ("finish(*arg0);", "L: finish(*arg0); goto L;"),
         ("build(rec, buf, count);", "do { build(rec, buf, count); } while (0);"), ("} else {", "} else if (count) {"),
         ("count = *(u16", "scale = rec; count = *(u16"), ("f32 scale;\n", "f32 scale;\n    __typeof__(rec + 0) base;\n"),
         ("scale = 0.5f;", "base = rec; scale = 0.5f;"), ("if (count > 3) {", "while (count > 3) {"), ("void *rec;\n", "void *rec;\n    f32 q = 1.0f;\n"),
         ("rec = alloc(*arg0, 1);", "switch (count) { case 1: rec = alloc(*arg0, 1); break; }"), ("*arg0 = rec;", "#define Z 1\n *arg0 = rec;"),
         ("finish(*arg0);", "volatile_use(*arg0); for (;;) { count++; }")]
NAMES = ["a", "b", "c", "n"]


def block(rng, names, depth, lines, indent):
    pad = "    " * indent
    for _ in range(rng.randint(1, 4)):
        k = rng.random()
        n, m = rng.choice(names), rng.choice(names + ["7"])
        if k < .3 or depth > 2:
            lines.append(pad + rng.choice([f"{n} = {m};", f"g({n}, {m});", f"{n}++;", f"{n} += {m};", f"{n} = h({m}) + {n};", "other(1);"]))
        elif k < .5:
            lines.append(pad + f"if ({n} > {m}) {{")
            block(rng, names, depth + 1, lines, indent + 1)
            if rng.random() < .4:
                lines.append(pad + "} else {")
                block(rng, names, depth + 1, lines, indent + 1)
            lines.append(pad + "}")
        elif k < .6:
            lines.append(pad + f"if ({n}) {rng.choice(['g(a);', 'b = 1;', 'return;'])}")
            if rng.random() < .3:
                lines.append(pad + "else g(c);")
        elif k < .7:
            lines.append(pad + f"while ({n} < {m}) {{")
            block(rng, names, depth + 1, lines, indent + 1)
            lines.append(pad + "}")
        elif k < .76:
            lines.append(pad + "do {")
            block(rng, names, depth + 1, lines, indent + 1)
            lines.append(pad + f"}} while ({n});")
        elif k < .82:
            lines.append(pad + "{")
            block(rng, names, depth + 1, lines, indent + 1)
            lines.append(pad + "}")
        elif k < .86:
            lines.append(pad + f"for ({n} = 0; {n} < 4; {n}++) {{ g({n}); }}")
        elif k < .9:
            lines.append(pad + rng.choice(["break;", "continue;", "goto out;", "out: g(1);", f"switch ({n}) {{ case 1: g(1); break; default: g(2); }}"]))
        elif k < .95:
            lines.append(pad + f"do {{ {n} += 1; }} while (0);")
        else:
            lines.append(pad + f"s32 t{depth} = {n};")


def small(rng):
    names = rng.sample(NAMES, rng.randint(2, 4))
    params = rng.choice(["s32 a", "void *a, s32 b", "void"])
    decl = [f"    {rng.choice(['s32', 'u8 *', 'f32'])} {n}{rng.choice(['', '', '', ' = 0'])};".replace("* ", "*") for n in names if n not in
            (["a"] if params != "void" else []) + (["b"] if params.count(",") else [])]
    if rng.random() < .1:
        decl.append("    struct { s32 x; } loc;")
    lines = []
    block(rng, names, 0, lines, 1)
    if rng.random() < .03:
        lines.insert(rng.randint(0, len(lines)), '    asm("nop");')
    if rng.random() < .03:
        lines.insert(rng.randint(0, len(lines)), '#if 1')
    return f"void f({params}) {{\n" + "\n".join(decl + lines) + "\n}\n"


def args(rng):
    if rng.random() < .3:
        return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3)), rng.choice(["spawn"] * 12 + ["nope"])]
    return [small(rng), rng.choice(["f"] * 25 + ["nope"])]


def units_sorted(source, name):
    return [(s, e, t, dict(sorted(c.items())), kind) for s, e, t, c, kind in run_weight_scope.units(source, name)]


FUNCTIONS = {"run_weight_scope.variants": args, "run_weight_scope.units": args}
WRAPPERS = {"run_weight_scope.units": units_sorted}
