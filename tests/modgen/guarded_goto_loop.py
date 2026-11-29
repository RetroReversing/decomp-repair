"""Generators for guarded_goto_loop (tests/module_diff.py): a label, a body (plain statements, nested switch/loops, stray break/continue)
and one `goto` ending the label's block as `if (B) goto L;` or inside `if (A) { S if (B) goto L; }`, with literal-staged locals before the label."""
NAME = "func_80001234"


def body_stmt(rng, local):
    return rng.choice([
        "r = f(r);", "n = n + 1;", "t = n + 1;", "g(r);", f"r = r + {local};", "k += r;",
        "switch (r) {\n    case 1:\n        g(1);\n        break;\n    default:\n        break;\n    }",
        "while (r) {\n        r--;\n        if (r == 3)\n            break;\n    }",
        "for (;;) {\n        if (n) break;\n        n++;\n    }",
        "do {\n        n++;\n        if (n > 5) break;\n    } while (n < 9);",
        "if (r) break;", "if (r) continue;", "break;",
    ])


def variants(rng):
    local = rng.choice(["divisor", "m", "tmp"])
    stage = rng.choice(["", f"    {local} = {rng.choice(['0x51EB851F', '-1', '- 1', '0x21U', '100'])};\n"] * 2)
    stage2 = rng.choice(["", "    other = 7;\n"])
    if stage2 and stage and rng.random() < .3:
        stage = stage + "    k = 3;\n"
    decl = rng.choice(["", f"    int {local};\n", f"    s32 {local};\n"])
    label = rng.choice(["L", "loop_1", "top", "L", "default"])
    body = "".join(f"    {body_stmt(rng, local)}\n" for _ in range(rng.randint(1, 4)))
    cond = rng.choice(["(t & 0xFF) < 0x21U", "n < 4", f"r != {local}", "x"])
    shape = rng.choice(["plain", "guard", "guard", "guard_nobrace", "brace_goto", "else", "two", "if_after"])
    guard = rng.choice(["!(r & 0xFF)", "r", "!(a) && (b)", "!(a)", "! (a + b)", "c"])
    mid = "".join(f"        {body_stmt(rng, local)}\n" for _ in range(rng.randint(0, 2)))
    if shape == "plain":
        tail = f"    if ({cond})\n        goto {label};\n"
    elif shape == "brace_goto":
        tail = f"    if ({cond}) {{\n        goto {label};\n    }}\n"
    elif shape == "guard":
        tail = f"    if ({guard}) {{\n{mid}        if ({cond}) {{\n            goto {label};\n        }}\n    }}\n"
    elif shape == "guard_nobrace":
        tail = f"    if ({guard}) {{\n{mid}        if ({cond})\n            goto {label};\n    }}\n"
    elif shape == "else":
        tail = f"    if ({guard}) {{\n{mid}        if ({cond})\n            goto {label};\n    }} else {{\n        g(0);\n    }}\n"
    elif shape == "two":
        tail = f"    if ({cond})\n        goto {label};\n    if (n)\n        goto {label};\n"
    else:
        tail = f"    if ({cond})\n        goto {label};\n    r = {local} + 1;\n"
    use_after = rng.choice(["", "", f"    g({local});\n"])
    src = (f"void {NAME}(void) {{\n{decl}    int r;\n    int n;\n    int t;\n    int k;\n{stage2}{stage}{label}:\n{body}{tail}{use_after}}}\n")
    if rng.random() < .2:
        src = f"void {NAME}(void) {{\n    int r;\n{stage}    switch (r) {{\n    case 0:\n{label}:\n{body}{tail}    }}\n}}\n"
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"guarded_goto_loop.variants": variants}
