"""Generators for loop_step_fold: endless loops whose paths each close with a counter step, with gotos to a shared step."""
from decomprepair import loop_step_fold as _m


def step(rng, v):
    return rng.choice([f"{v} += 1;", f"{v} += 1;", f"{v}++;", f"{v} = {v} + 2;", f"{v} += 4;", f"++{v};", f"{v}  +=  1 ;"])


def args(rng):
    v = rng.choice(["i", "i", "i", "j"])
    s = step(rng, v)
    s2 = s if rng.random() < .85 else step(rng, v)
    tail = rng.choice(["release(p);", "g();", f"use({v});", "x = y;", ""])
    forked = rng.random() < .55
    if forked:
        inner = rng.choice([
            f"""        if (first != 0) {{
            entry[1] = spawn(kind);
            if (entry[1] == 0) {{
                {s}
                {tail}
            }} else {{
                setup(entry, 1);
                goto step;
            }}
        }} else {{
step:
            {s2}
        }}""",
            f"""        if (first != 0) {{
            {s}
            {tail}
        }} else {{
            {s2}
        }}""",
            f"""        if (first != 0) {{
            {tail}
            {s}
        }} else {{
            return;
        }}""",
            f"""        if (first != 0) {{
            {s}
            break;
        }}
        {s2}""",
        ])
    else:
        inner = rng.choice([f"        use(table[{v}]);\n        {s}", f"        {s}\n        {tail}", f"        use({v});\n        {s}", f"        g();"])
    extra = rng.choice([""] * 6 + ["        if (first == 7) {\n            continue;\n        }\n", f"        h(&{v});\n", "        for (k = 0; k < 3; k++) { continue; }\n"])
    head = rng.choice(["for (;;)", "for (;;)", "while (1)", "while (1)", "while ((1))", "for (;;;)", "while (k)", "for (i = 0;;)"])
    tailfn = rng.choice(["", "    done();\n", "    done();\n"])
    pre = rng.choice([f"    {v} = 2;\n", f"    {v} = 0;\n", "    if (early) {\n        goto step;\n    }\n" if rng.random() < .3 else ""])
    src = f"void f(void) {{\n    s32 *entry;\n    s32 first;\n    s32 i;\n    s32 j;\n{pre}    {head} {{\n        if ({v} >= n) {{\n            break;\n        }}\n        first = spawn(kind);\n{extra}{inner}\n    }}\n{tailfn}}}\n"
    if rng.random() < .05:
        src = src.replace("done();", "asm(\"nop\");")
    if rng.random() < .04:
        src = src.replace("{\n", "{\n    /* c { */\n", 1)
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"loop_step_fold.variants": args}
