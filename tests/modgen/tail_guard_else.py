"""Generators for tail_guard_else (tests/module_diff.py): a guard `if (c) { A; return; } REST` in the function's last block."""


def args(rng):
    cond = rng.choice(["D_B != 0", "D_B", "!D_B", "x == 1", "a && b", "p->f < 3", "(x)"])
    rest = [rng.choice(["D_B = 1;", "h(2);", "y = 3;", "D_B = 2;", "if (z) { w(); }"] * 4 + ["goto out;", "out:", "return 1;"]) for _ in range(rng.randint(1, 3))]
    arm = [rng.choice(["D_B = 0;", "k();", "m = 1;", "D_B = 4;"] * 6 + ["return;"]) for _ in range(rng.choice([1, 1, 2]))]
    kind = rng.choice(["void", "void", "void", "int"])
    ret = "" if kind == "void" else " 0"
    top = rng.choice(["if (var_a0 != 0) {", "if (var_a0) {", "else {", "while (q) {", "{", "if (q) {", "else if (r) {", "if (var_a0 != 0) {", "if (var_a0) {"])
    ind = "    "
    lines = [f"{kind} f(void *arg0) {{", "    s32 var_a0;", "    var_a0 = g();"]
    pre = "" if top != "else {" and top != "else if (r) {" else None
    if pre is None:
        lines += ["    if (var_a0 > 1) {", "        w();", "    } " + top]
    else:
        lines += ["    " + top]
    lines += ["        h(0x1B);", f"        if ({cond}) {{"] + ["            " + a for a in arm] + [f"            return{ret};", "        }"]
    lines += ["        " + r for r in rest]
    k = rng.random()
    if k < .15:
        lines += ["    } else {", "        h(3);", "    }"]
    elif k < .25:
        lines += ["    }", f"    return{ret};"]
    elif k < .32:
        lines += ["    }", "    h(5);"]
    else:
        lines += ["    }"]
    if rng.random() < .15:
        lines.insert(len(lines) - 1, "    } else if (var_b) {\n        n();")
    lines += ["}"]
    src = "\n".join(lines) + "\n"
    if rng.random() < .15:
        src = src.replace("    ", "\t")
    return [src, rng.choice(["f"] * 30 + ["g"])]


FUNCTIONS = {"tail_guard_else.variants": args}
