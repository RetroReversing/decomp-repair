"""Generators for loop_counter_block_scope (tests/module_diff.py): an inner `for (k = ...)` loop whose counter the
function reuses (assigned again later, or read), in the shape of a display-list interpreter's parts pass."""


def variants_args(rng):
    kt = rng.choice(["s32"] * 6 + ["int", "u8", "unsigned int", "float", "s16", "unsigned  short"])
    first_loop_body = rng.choice(["        for (k = 0; k < parts[i].n; k++) {\n        }\n"] * 4 +
                                 ["        for (k = 0; k < parts[i].n; k++) {\n            parts[i].p = k;\n        }\n",
                                  "        for (k = 0; k < 4; k++)\n            parts[i].p = k;\n", "        for (k = n; k > 0; k--) {\n            f(k);\n        }\n",
                                  "        for (k == 0; k < 4; k++) {\n        }\n", "        for (i = 0; i < 2; i++) {\n        }\n", "        do {\n            k++;\n        } while (k < 3);\n",
                                  "        for (k = 0; k < 3; k++) {\n            g(&k);\n        }\n"])
    second = rng.choice(["        if ((k = texs[i].kind) <= 0) {\n            texs[i].tex = k;\n        }\n"] * 4 +
                        ["        if ((k += texs[i].kind) <= 0) {\n            texs[i].tex = k;\n        }\n", "        if (nt && (k = texs[i].kind) <= 0) {\n            texs[i].tex = k;\n        }\n",
                         "        k = texs[i].kind;\n        texs[i].tex = k;\n", "        texs[i].tex = k;\n", "        t = k ? 1 : (k = 2);\n", "        switch (nt) {\n        case 1:\n            k = 1;\n            break;\n        case 2:\n            t = k;\n            break;\n        }\n",
                         "        if (c) {\n            k = 1;\n        }\n        t = k;\n", "        y = (x && (k = 3)) + 1;\n", "        k = k + 1;\n", "        foo(k = 4, k);\n", "        t = k;\n"])
    mid = rng.choice([""] * 6 + ["    if (nt) {\n        k = 1;\n    }\n    t[0] = k;\n", "    k = 0;\n"])
    decls = f"    s32 i;\n    {kt} k;\n"
    if rng.random() < .15:
        decls += rng.choice(["    s32 t;\n", "    {\n        s32 k;\n    }\n", "    s32 k_1;\n", "    volatile s32 v;\n"])
    shape = rng.choice(["nested", "nested", "flat"])
    if shape == "nested":
        head = f"    for (i = 0; i < np; i++) {{\n        parts[i].p = parts[i].p + 1;\n{first_loop_body}    }}\n"
    else:
        head = "".join(l[4:] + "\n" if l.strip() else "" for l in first_loop_body.split("\n"))
        head = first_loop_body.replace("        ", "    ", 1) if first_loop_body else ""
    src = f"void f(Part *parts, Tex *texs, s32 np, s32 nt)\n{{\n{decls}{head}{mid}    for (i = 0; i < nt; i++) {{\n{second}    }}\n}}\n"
    if rng.random() < .08:
        src = "#define M(a, b) ((k) + a)\n" + src
    if rng.random() < .05:
        src = src.replace("g(&k)", "g(&k)")
    if rng.random() < .05:
        src = src.replace("    for (i = 0; i < nt", "    goto end;\n    for (i = 0; i < nt")
    if rng.random() < .4:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 30 + ["z"])]


def assigned(rng):
    pre = rng.choice(["", "x = 1;\n", "if (c) {\n", "{\n", "t = foo(", "y = z ? ", "a && ", "case 1:\n", "k_ = 1;\n"])
    stmt = rng.choice(["k = 2;", "k = k + 1;", "k += 1;", "(k = f(2))", "if ((k = 3) > 1) {", "k == 2;", "foo(k);", "k = g(k);", "k++;", "k = 1, k = 2;", "t = (k = 1) + k;", "x = k;", "k = (y ? 1 : 2);"])
    post = rng.choice(["", "\n}\n", "\n}\nk = 5;\n", "\nbreak;\ncase 2:\nk = 1;\n", "\ncase 3:\nx = k;\n", "\n} else {\nk = 1;\n}\n", "\n}\nx = k;", ")", ";"])
    tail = rng.choice(["", "", "\nk = 9;", "\nx = k;"])
    return [pre + stmt + post + tail, rng.choice(["k"] * 9 + ["x", "t"])]


FUNCTIONS = {"loop_counter_block_scope.variants": variants_args, "loop_counter_block_scope.assigned_first": assigned}
