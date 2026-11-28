"""Generators for guarded_loop_repairs.sources/hints: a `while (({ int t = a < b; t; }))` bounds loop ending in `return b;`."""


def source(rng):
    left, bound, temp = rng.choice([("p", "q", "t"), ("src", "end", "cmp"), ("a", "b", "c")]) if rng.random() < .9 else ("p", "p", "t")
    ty = rng.choice(["int", "s32", "int", "s32", "u32"])
    sig = rng.choice([f"char *{left}, char *{bound}", f"char *{left}, char *{bound}, int n", f"char *{bound}, char *{left}", f"int {left}, char *{bound}", f"char * {left},char * {bound}"])
    inner = rng.choice(["", "x++;", f"{left}++;", f"{bound} = {left};", f"{bound}++;", f"if ({left} == 0) {bound}--;", f"{bound} += 2;"])
    label = ""
    gotos = ""
    if rng.random() < .5:
        label = "out_label:\n        "
        if rng.random() < .8:
            cond = rng.choice([f"if (!({left} < {bound}))", f"if ( ! ( {left} < {bound} ) )", f"if ({left} >= {bound})", f"if (!({left} < {bound})) {{ x++; }} if (!({left} < {bound}))"])
            owner = rng.choice([f"while (n) {{ {cond} goto out_label; }}", f"while (n) {{ x++; {cond} goto out_label; }}",
                                f"for (;;) {{ {cond} goto out_label; }}", f"while (n) {{ do {{ {cond} goto out_label; }} while (0); }}",
                                f"switch (n) {{ case 1: {cond} goto out_label; }}", f"{cond} goto out_label;", f"while (n) {{ {cond} goto other; }}",
                                f"while (n) {{ {cond} goto out_label; {cond} goto out_label; }}"])
            gotos = owner
    body = f"{label}{inner}\n        {gotos}"
    ret = rng.choice([f"return {bound};"] * 8 + [f"return {left};", "return 0;", f"return  {bound} ;", ""])
    mid = rng.choice(["", "", f"{ty} {temp}2;"])
    vol = rng.choice([""] * 15 + ["volatile int v;", "asm(\"nop\");"])
    pre = rng.choice([""] * 12 + ["#include <x.h>\n", "\n#define Q 1\n"])
    return (f"{pre}s32 f({sig}) {{\n    s32 x;\n    {mid} {vol}\n    while (({{ {ty} {temp} = {left} < {bound}; {temp}; }})) {{\n        {body}\n    }}\n    {ret}\n}}\n",
            left, bound, temp, ty)


def header(rng, left, bound, temp, ty):
    return rng.choice([""] * 10 + [f"#define {left} 1\n", f"#define {ty} int\n", f"typedef volatile int {ty};\n", f"#define while foo\n", f"typedef int {ty};\n", "#define OTHER 2\n"])


def sources(rng):
    src, left, bound, temp, ty = source(rng)
    return [src, rng.choice(["f"] * 19 + ["g"]), header(rng, left, bound, temp, ty)]


BRANCHES = ["beqz $v0, 0x40", "bnez $v0, 0x40", "beq $a0, $a1, 0x44", "bne $a0, $a1, 0x44", "beql $v0, $zero, 0x40", "beqzl $v0, 0x48", "nop", "sltu $v0, $a0, $a1", "addiu $a0, $a0, 1"]


def hints(rng):
    src, *_ = source(rng)
    rows = []
    for _ in range(rng.randint(0, 5)):
        a = rng.choice(BRANCHES)
        b = a if rng.random() < .5 else rng.choice(BRANCHES)
        if rng.random() < .5:
            b = b.replace("0x40", "0x44") if "0x40" in b else b
        rows.append([rng.choice([" ", "i", "r"]), a, b])
        if rng.random() < .5:
            rows.append([" ", rng.choice(BRANCHES), rng.choice(["nop", "addiu $a0, $a0, 1", "nop"])])
    return [src, "f", None if rng.random() < .2 else rows]


FUNCTIONS = {"guarded_loop_repairs.sources": sources, "guarded_loop_repairs.hints": hints}
