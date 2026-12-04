"""Generators for loop_goto_form_repairs: do/while/for loops with breaks, continues, labels, nested switches and shared update copies."""
from decomprepair import loop_goto_form_repairs as _m


def body(rng, depth=0):
    parts = []
    for _ in range(rng.randint(1, 4)):
        r = rng.random()
        if r < .25:
            parts.append(f"p[{rng.randint(0, 3)}] = 0xDA380003;")
        elif r < .35:
            parts.append("p += 2;")
        elif r < .5:
            parts.append(f"if (n > {rng.randint(1, 9)}) {{ {rng.choice(['break;', 'continue;', 'break;'])} }}")
        elif r < .56:
            parts.append("switch (n) { case 1: g(); break; default: break; }")
        elif r < .6:
            parts.append("again:" if rng.random() < .5 else "h(a);")
        elif r < .66 and depth < 1:
            parts.append(rng.choice(["while (m) { m--; break; }", "for (j = 0; j < 2; j++) { if (m) continue; }", "do { m--; } while (m);"]))
        elif r < .72:
            parts.append("if (c) { cur = nxt; continue; }")
        elif r < .76:
            parts.append("s32 k = 1;")
        elif r < .8:
            parts.append("goto out;")
        else:
            parts.append(f"{rng.choice(['x', 'cur', 'nxt'])} = {rng.choice(['y', 'nxt', '2'])};")
    if rng.random() < .35:
        parts.append(rng.choice(["cur = nxt;", "cur = nxt;", "x = y;"]))
    return "\n        ".join(parts)


def args(rng):
    kind = rng.choice(["do", "while", "for", "for", "while1"])
    b = body(rng)
    if rng.random() < .15:
        blk = "        " + rng.choice(["p[0] = 1;", "break;", "h(1);", "continue;"])
        loop = {"do": f"do\n{blk}\n    while (n);", "while": f"while (n)\n{blk}", "for": f"for (i = 0; i < n; i++)\n{blk}", "while1": f"while (1)\n{blk}"}[kind]
    else:
        loop = {
            "do": f"do {{\n        {b}\n    }} while (--n != 0);",
            "while": f"while (n > 0) {{\n        {b}\n    }}",
            "while1": f"while (1) {{\n        {b}\n    }}",
            "for": rng.choice([f"for (i = 0; i < n; i++) {{\n        {b}\n    }}", f"for (;;) {{\n        {b}\n    }}", f"for (i = 0; ; i++) {{\n        {b}\n    }}", f"for (i = 0; i < n; ) {{\n        {b}\n    }}"]),
        }[kind]
    src = f"void f(s32 *p, s32 n, s32 c) {{\n    s32 i, j, m, x, y;\n    s32 *cur, *nxt;\n    {loop}\n    h(p);\nout:\n    return;\n}}\n"
    if rng.random() < .1:
        src = src.replace("h(p);", "loop_goto_1: h(p);")
    if rng.random() < .05:
        src = src.replace("{\n", "{\n#ifdef Q\n#endif\n", 1)
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"loop_goto_form_repairs.variants": args}
