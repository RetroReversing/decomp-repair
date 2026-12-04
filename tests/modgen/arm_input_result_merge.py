"""Generators for arm_input_result_merge (tests/module_diff.py): `T t = E; if (t >= 0) { v = f(t); } else { v = -f(-t); }` blocks with varied types, bodies and trailing uses."""


def block(rng, v, k):
    t = rng.choice(["pitch", "p"])
    kind = rng.choice(["s16", "s16", "u16", "s32", "u8", "short", "unsigned  short", "int", "register s16", "unsigned"])
    expr = rng.choice(["*((s16 *) (&G))", "*((s16 *) (&G))", "(s16) W", "W", "*((u16 *) (&G))", f"{t} + 1", f"{v}", "(int) W", "f(x)"])
    decl = rng.choice(["decl"] * 7 + ["assign"])
    then = rng.choice([f"{v} = conv({t});"] * 6 + [f"{v} = conv({t}); {v}++;", f"w = conv({t});", f"{v} == 1;", ""])
    other = rng.choice([f"{v} = -conv(-{t});"] * 6 + [f"{v} = 0;", f"{v} = conv({t}) + {v};"])
    gap = rng.choice(["\n", "\n", " \n  ", "\n// c\n"])
    els = rng.choice(["else"] * 12 + ["else if (x)"])
    body = f"if ({t} >= 0)\n    {{\n      {then}\n    }}\n    {els}\n    {{\n      {other}\n    }}"
    if rng.random() < .05:
        body = body.replace("{\n      ", "{\n      ", 1).replace("    }\n    else", "    } else", 1)
    first = f"{kind} {t} = {expr};" if decl == "decl" else f"{t} = {expr};"
    after = rng.choice([""] * 6 + [f"  use({t});\n"])
    return f"  {{\n    {first}\n    {body}\n  }}\n{after}" if decl == "decl" else f"  {first}\n  {body}\n{after}"


def args(rng):
    n = rng.choice([1, 2, 2, 3, 5, 7])
    vs = ["a", "b", "c", "d", "e", "g", "h"]
    decls = "".join(f"  {rng.choice(['s32', 's32', 'u32', 'int', 's16', 'unsigned int', 'long', 'unsigned long', 'char'])} {v};\n" for v in vs[:n] if rng.random() < .97)
    t = "  s16 pitch;\n" if rng.random() < .3 else ""
    blocks = "".join(block(rng, rng.choice(vs[:n]) if rng.random() < .3 else vs[i], i) for i in range(n))
    return [f"void f(u8 *v)\n{{\n{decls}{t}{blocks}}}\n", rng.choice(["f"] * 25 + ["g"]), ""]


FUNCTIONS = {"arm_input_result_merge.variants": args}
