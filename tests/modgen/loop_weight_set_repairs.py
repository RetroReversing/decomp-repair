"""Generators for loop_weight_set_repairs (tests/module_diff.py): the module's own two-loop initialiser mutated by text edits, plus
small random functions of declared locals with starts (`x = 0;`), steps (`x += 4;`, `x++;`, `t = x; x += 1;`), goto loops, reused
counters and a union, so the shared-counter parts, the deep wrapper and the refusals (volatile, marks, one local) all fire."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("loop_weight_set_repairs")["SOURCE"]
EDITS = [("counter += 1;", "counter++;"), ("walker += 2;", "walker = walker + 2;"), ("  u32 arg;\n", "  volatile u32 arg;\n"),
         ("phase.value = 0;", "phase.value = 0; phase.value = 1;"), ("cursor += 8;", "--cursor;"), ("first_offset = 0;\n  cursor", "cursor"),
         ("counter = 0;\n  phase.value", "phase.value"), ("arg = counter;", "arg = other;"), ("void *walker;", "void *walker, *z;"),
         ("  u32 counter;\n", "  u32 counter;\n  asm(\"nop\");\n"), ("first_loop", "second_loop"), ("  void *cursor;\n", "")]
NAMES = ["a", "b", "c", "i", "p", "q"]


def small(rng):
    names = rng.sample(NAMES, rng.randint(2, 4))
    lines = [f"    {rng.choice(['s32', 'u32', 'int', 'u8 *', 'void *'])} {n};".replace("* ", "*") if rng.random() < .8
             else f"    unsigned int {n};" for n in names]
    body = []
    for loop in range(rng.randint(1, 2)):
        for n in names:
            if rng.random() < .6:
                body.append(f"{n} = {rng.choice(['0', '1', '0x10', 'p0'])};")
        body.append(f"L{loop}:")
        body.append("{")
        for _ in range(rng.randint(1, 4)):
            n = rng.choice(names)
            k = rng.random()
            if k < .4:
                body.append(f"{n} += {rng.choice(['1', '4', '8', 'k', '0x20'])};")
            elif k < .55:
                body.append(f"{n}++;")
            elif k < .65:
                body.append(f"{n} = {n} - 2;")
            elif k < .75:
                m = rng.choice(names)
                body.append(f"{m} = {n}; {n} += 1;")
            elif k < .85:
                body.append(f"call({n});")
            elif k < .9:
                body.append(f"--{n};")
            else:
                body.append(f"{n} = g({n});")
        body.append("}")
        body.append(f"if ({rng.choice(names)} < 4) {{ goto L{loop}; }}")
    if rng.random() < .05:
        body.insert(rng.randint(0, len(body)), 'asm("nop");')
    return "void f(void *p0)\n{\n" + "\n".join(lines) + "\n" + "\n".join("    " + b for b in body) + "\n}\n"


def args(rng):
    r = rng.random()
    if r < .3:
        return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2)), rng.choice(["init_tables"] * 12 + ["nope"])]
    return [small(rng), rng.choice(["f"] * 25 + ["nope"])]


FUNCTIONS = {"loop_weight_set_repairs.variants": args, "loop_weight_set_repairs.sites": args}
