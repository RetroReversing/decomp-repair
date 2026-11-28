"""Generators for loop_vector_shapes (tests/module_diff.py): pointer-walking loops, read-only pointers, vector updates."""
from .wave3_m_common import func

IDS = ["k", "p", "base", "q", "tbl", "i", "v"]
TYPES = ["Joint", "struct Node", "Vec", "s32", "const Joint", "struct {"]


def walk_loop(rng):
    k, p, b = rng.sample(IDS, 3)
    swap = rng.random() < .35
    inc = f"{p}++, {k}++" if swap else f"{k}++, {p}++"
    cond = rng.choice([f"{p}->f >= 0", f"{p} != 0", f"*{p}", f"{p}->a.b > 1", f"{b}[0].f >= 0", f"x < 3"])
    inner = rng.choice([f"sum += {p}->f;", f"{p}++;", f"{p} = {b};", f"foo({p});", f"y = {p}[1].f;", "", f"{p} += 1;"])
    return f"    for ({k} = 0, {p} = {b}; {cond}; {inc}) {{\n        {inner}\n    }}"


def pointer_decls(rng):
    out = []
    for n in rng.sample(["p", "q", "tbl", "frame"], rng.randint(1, 3)):
        t = rng.choice(["Joint", "Joint", "Vec", "struct Node", "const Vec", "s32"])
        out.append(f"    {t} *{n};")
    return out


def uses(rng, names):
    out = []
    for n in names:
        out.append(rng.choice([f"    x = {n}->f + 1;", f"    {n}->f = 3;", f"    foo({n});", f"    y = {n}[2];", f"    z = foo({n}->f);",
                               f"    {n}++;", f"    w = &{n}->g;", f"    *{n} = 0;", f"    x = {n}->a.b;", "    bar(1);"]))
    return out


def vector(rng):
    v = rng.choice(["v", "sp->pos", "obj.pos", "a[0]", "(p)->v"])
    op = rng.choice(["+", "+", "-", "*"])
    fields = rng.choice([["x", "y", "z"], ["x", "y", "x"], ["a", "b", "c"]])
    ops = [rng.choice(["dx", "d.x", "2", "v.x", "a * b", "foo(1)"]) for _ in range(3)]
    ind = rng.choice(["    ", "  "])
    lines = [f"{ind}{v}.{f} {op}= {o};" for f, o in zip(fields, ops)]
    if rng.random() < .15:
        lines.insert(1, ind + "mid();")
    if rng.random() < .1:
        lines.append(f"{ind}{v}.w {op}= 1;")
    return "\n".join(lines)


def variants(rng):
    parts = []
    names = ["p", "q", "tbl", "frame"]
    if rng.random() < .5:
        parts.append(walk_loop(rng))
    decls = pointer_decls(rng)
    parts = decls + parts
    used = [l.split("*")[1].rstrip(";") for l in decls]
    parts += uses(rng, used)
    if rng.random() < .5:
        parts.append(vector(rng))
    if rng.random() < .05:
        parts.append("    volatile int vv;")
    if rng.random() < .05:
        parts.insert(0, "#define Q 1")
    src = func(rng, "\n".join(parts), name="func_80001234")
    arch = "mips" if rng.random() < .95 else "arm"
    return [src, "func_80001234" if rng.random() < .97 else "q", arch, "", ""]


FUNCTIONS = {"loop_vector_shapes.variants": variants}
