"""Generators for call_weight_ladder (tests/module_diff.py): the module's own list walk mutated by text edits (calls in switch arms,
initialised declarations, asm, directives, a call that names nothing) plus small random functions of declared locals and parameters
whose calls name them, in runs and apart, so the vectors' dedupe, depth limits and overlap rule all run.
`units` carries a dict whose order is the Python set's hash order (random per process), so its wrapper sorts the dict."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402
from decomprepair import call_weight_ladder  # noqa: E402

SOURCE = test_constants("call_weight_ladder")["SOURCE"]
EDITS = [("flag = 1;", "flag = 1; asm(\"nop\");"), ("void *obj;\n", "void *obj;\n    f32 cx = 160.0f;\n"), ("s32 flag;\n", ""),
         ("submit(kid, arg0);", "switch (flag) { case 1: submit(kid, arg0); break; default: finish(obj); }"),
         ("prepare(obj, arg0);", "#define Q 1\n prepare(obj, arg0);"), ("ready(obj, arg0);", "other(3);"),
         ("draw(arg0, kid);\n                    submit(", "draw(1, 2);\n                    submit("),
         ("void walk(s32 arg0)", "void walk(s32 arg0, void *sib2)"), ("kid = field(kid, 8);", "if (kid) f(kid);"),
         ("var_v0 = flag;\n                row", "row"), ("s32 var_v0;\n", "s32 var_v0 = 0;\n")]
NAMES = ["a", "b", "c", "p", "q"]


def small(rng):
    names = rng.sample(NAMES, rng.randint(1, 4))
    params = rng.choice(["s32 arg0", "void *arg0, s32 arg1", "void", "s32 arg0[]"])
    plist = [] if params == "void" else [x.split()[-1].split("[")[0].lstrip("*") for x in params.split(",")]
    lines = [f"    {rng.choice(['s32', 'u8 *', 'void *'])} {n}{rng.choice(['', '', ' = 0', ' = g(1)'])};".replace("* ", "*") for n in names]
    pool = names + plist + ["gHead", "7"]
    for _ in range(rng.randint(2, 8)):
        k = rng.random()
        args = ", ".join(rng.choice(pool) for _ in range(rng.randint(0, 3)))
        if k < .6:
            lines.append(f"    {rng.choice(['f', 'g', 'draw', 'if'])}({args});")
        elif k < .7:
            lines.append(f"    {rng.choice(names)} = {rng.choice(pool)};")
        elif k < .8:
            lines.append(f"    case {rng.randint(0, 12)}: h({args}); break;")
        elif k < .85:
            lines.append(f"    default: k({args});")
        elif k < .9:
            lines.append("    while (a) { m(a, b); }")
        else:
            lines.append(f"    return f({args});")
    if rng.random() < .04:
        lines.insert(rng.randint(1, len(lines)), '    asm("nop");')
    return f"void f({params}) {{\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    if rng.random() < .25:
        return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3)), rng.choice(["walk"] * 12 + ["nope"])]
    return [small(rng), rng.choice(["f"] * 25 + ["nope"])]


def units_sorted(source, name):
    return [(s, e, t, dict(sorted(c.items())), arm) for s, e, t, c, arm in call_weight_ladder.units(source, name)]


FUNCTIONS = {"call_weight_ladder.variants": args, "call_weight_ladder.units": args}
WRAPPERS = {"call_weight_ladder.units": units_sorted}
