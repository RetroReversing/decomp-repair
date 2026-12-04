"""Generators for block_accumulator_repairs (tests/module_diff.py): functions with outer scalar locals that a nested block
fills (`x = expr;`) and then accumulates into (`x += ...`), with and without later uses, loops, jumps, shadowing and
address-taking, so the split fires in most branches."""
from .integer_lifetime_repairs import NAME, pick, function


def accumulator_block(rng, v, t):
    first = pick(rng, [f"{v} = {pick(rng, ['get()', '0', 'a + 1', 'p[0]', 'b'])};", f"{v} = {v} + 1;", f"{v} = a;"])
    ops = [f"{v} {pick(rng, ['+=', '-=', '*=', '/=', '+=', '='])} {pick(rng, ['b', '2', 'c[i]', v])};" for _ in range(rng.randint(1, 3))]
    if rng.random() < .15:
        ops.insert(rng.randint(0, len(ops)), pick(rng, ["if (a) b = 1;", "goto out;", "return;", "while (a) a--;", f"{t} {v};", f"{v} = {v}++;"]))
    lines = [first] + ops
    if rng.random() < .3:
        lines.insert(0, pick(rng, ["step();", "a = 1;", "if (a) { b = 2; }"]))
    return "{\n" + "".join(f"        {x}\n" for x in lines) + "    }"


def block_function(rng):
    names = ["acc", "sum", "total", "x"]
    decls = []
    types = {}
    for n in rng.sample(names, rng.randint(1, 3)):
        t = pick(rng, ["s32", "u32", "int", "u8", "f32", "s16"])
        types[n] = t
        decls.append(f"    {t} {n};")
    decls.append("    s32 a, b;" if rng.random() < .2 else "    s32 a;")
    lines = [f"void {NAME}(s32 *p, s32 *c) {{"] + decls
    if rng.random() < .3:
        lines.append(f"    {pick(rng, list(types))} = 5;")
    for _ in range(rng.randint(1, 3)):
        v = pick(rng, list(types))
        pre = rng.choice(["", "", "if (a)", "while (a)", "for (i = 0; i < 4; i++)", "else"])
        lines.append("    " + (pre + " " if pre else "") + accumulator_block(rng, v, types[v]))
        if rng.random() < .5:
            lines.append("    " + pick(rng, [f"use({v});", f"{v} = get();", f"sink(&{v});", f"b = {v};", "out:", "step();"]))
    if rng.random() < .15:
        lines.append(f"    sink(&{pick(rng, list(types))});")
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    src = block_function(rng) if rng.random() < .85 else function(rng)
    return [src, NAME if rng.random() < .97 else "g"]


FUNCTIONS = {"block_accumulator_repairs.variants": args}
