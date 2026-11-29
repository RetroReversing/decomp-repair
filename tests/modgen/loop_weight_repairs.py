"""Generators for loop_weight_repairs: loop counters set and stepped (in place and under `if` guards), pointer loads,
equal-value increments, quotient assignments and macro-safety headers."""
from decomprepair import loop_weight_repairs as _m

HEADERS = [""] * 8 + ["#define FOO 1\n", "#define i (x)\n", "#define STEP(v) ((v) + 1)\n", "#define k j++\n", "#define BIG (n / 2)\n"]


def update(rng, v):
    return rng.choice([f"{v}++;", f"{v} += 1;", f"++{v};", f"{v} = {v} + 1;", f"{v} += step;", f"{v} = {v} + 4;", f"{v}++ ;"])


def stmt(rng, ind):
    r = rng.random()
    if r < .2:
        return ind + rng.choice(["sink(i);", "g();", "setup(1);", "g_flag = 2;", "r = count(n);", "step(i & 0xFFFF);", "x = y;", "setup(&q);"])
    if r < .3:
        return ind + f"a = *{rng.choice(['p', 'q', '(s32 *) p', '(unsigned int *) q', '(const volatile s32 *) p'])};"
    if r < .38:
        return ind + f"x = y = {rng.choice(['a', 'b'])};"
    if r < .5:
        return ind + f"t = {rng.choice(['a / b', '(a + 1) / b', 'a / 2', 'arr[i] / 3', 'f(a) / b', 'a / b, 1', 'a ? b / 2 : 1', 'a % b / c', '(s32)a / (s32)b'])};"
    if r < .6:
        e, c = rng.sample(["x", "y", "a", "b", "i"], 2)
        return ind + f"{e} = {c};\n" + ind + rng.choice([f"{c}++;", f"{c} += 1;", f"++{c};", f"{c} += 2;"])
    return ind + update(rng, rng.choice(["i", "j", "k", "m"]))


def loop(rng, ind):
    kind = rng.choice(["do", "while", "for"])
    body = "\n".join(stmt(rng, ind + "    ") for _ in range(rng.randint(1, 3)))
    inc = ind + "    " + update(rng, "i")
    if kind == "do":
        return f"{ind}do {{\n{body}\n{inc}\n{ind}}} while (i < n);"
    if kind == "while":
        return f"{ind}while (i < n) {{\n{body}\n{inc}\n{ind}}}"
    return f"{ind}for (j = 0; j < n; j++) {{\n{body}\n{ind}}}"


def args(rng):
    lines = []
    pre = [stmt(rng, "    ") for _ in range(rng.randint(0, 4))]
    start = rng.choice(["    i = 0;", "    i = 0;", "    i = 0x10;", "    i = 7;", "    i = n;"])
    guard = rng.random() < .55
    if guard:
        lines += pre
        if rng.random() < .8:
            lines.append(start)
        inner = []
        if rng.random() < .5:
            inner.append("        k = 1;")
        inner.append("        i = 0;" if rng.random() < .7 else "        j = 0;")
        inner.append(loop(rng, "        "))
        lines.append(f"    if (n {rng.choice(['>', '!=', '<'])} 0) {{")
        lines += inner
        lines.append("    }")
    else:
        lines.append(start)
        lines += pre
        lines.append(loop(rng, "    "))
    if rng.random() < .3:
        lines.append(stmt(rng, "    "))
    if rng.random() < .15:
        lines.append("    sink(i);")
    decls = ["    s32 i;"] + [f"    s32 {v};" for v in rng.sample(["j", "k", "m", "n", "x", "y", "a", "b", "c", "t", "r", "step"], 12)] + ["    s32 *p;", "    u32 *q;", "    s32 arr[4];"]
    if rng.random() < .3:
        decls[3] = "    u8 x;"
    if rng.random() < .2:
        decls.insert(0, rng.choice(["    volatile unsigned short pad;", "    volatile s32 pad;", "    volatile s32 pad2; s32 z = pad2;"]))
    if rng.random() < .05:
        decls.append("    s32 i2 = 0;")
    if rng.random() < .05:
        decls[0] = "    s32 i = 0;"
    src = "void f(s32 arg0) {\n" + "\n".join(decls) + "\n" + "\n".join(lines) + "\n}\n"
    x = rng.random()
    if x < .03:
        src = src.replace("    s32 i;", "    s32 i;\n    s32 *i3 = &i;", 1)
    elif x < .06:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    elif x < .09:
        src = src.replace("sink(i);", "goto top; top: sink(i);", 1)
    elif x < .11:
        src = src.replace("i = 0;", "/*__repair_loop_weight*/i = 0;", 1)
    focus = rng.choice([[], [], [], [rng.randint(1, 12)], [rng.randint(1, 6), rng.randint(6, 14)]])
    depths = rng.choice([[1, 2, 3]] * 5 + [[3], [1, 3], [2, 1], [4, 1], []])
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS), focus, depths]


FUNCTIONS = {"loop_weight_repairs.variants": args}
WRAPPERS = {"loop_weight_repairs.variants": lambda s, n, h, focus, depths: _m.variants(s, n, h, focus_lines=tuple(focus), depths=tuple(depths))}
