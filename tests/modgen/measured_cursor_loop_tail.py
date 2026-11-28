"""Generators for measured_cursor_loop_tail (tests/module_diff.py): the guarded cursor loop and its bottom-tested target rows."""


def edge_rows(rng):
    t, a, b, c = rng.choice(["$t0", "$v0"]), rng.choice(["$a0", "$s1"]), rng.choice(["$a1", "$s2"]), rng.choice(["$s0", "$v1", "$zero"])
    lines = [rng.choice(["nop", "addiu $sp, $sp, -8"]), f"and {t}, {a}, {b}", f"beql {t}, $zero, .L80001000", f"move {c}, $s3"]
    if rng.random() < .15:
        lines[2] = f"beq {t}, $zero, .L80001000"
    if rng.random() < .1:
        lines[1] = f"and {t},  {a}, {b}"
    if rng.random() < .1:
        lines[3] = f"move $s0, {rng.choice(['$zero', '$s4'])}"
    return lines


def current_rows(rng, off):
    reg = rng.choice(["$s0", "$s1", "$s3", "$t0"])
    lines = ["addiu $sp, $sp, -24", f"move $a0, {reg}", "jal callee", f"lw {reg}, {off}({reg})", f"bnez {reg}, .L80001000", f"move $a0, {reg}"]
    if rng.random() < .2:
        lines[2] = "jal other"
    return lines


def loop_source(rng, cur, nxt, node, null, indent):
    i1, i2 = indent, indent + "    "
    guard = rng.choice(["break;", "foo();\n" + i2 + "    break;", "if (x) {\n" + i2 + "        a = 1;\n" + i2 + "    }\n" + i2 + "    break;", "continue;", "goto done;\n" + i2 + "    break;"])
    stores = "\n".join(f"{i2}    {rng.choice([cur, nxt, node])}->{rng.choice(['a', 'b', 'c'])} = {rng.choice([cur, nxt, node])};" for _ in range(rng.choice([2, 3, 3, 3, 1, 7])))
    cmp = rng.choice(["", "", "", "", "(u8)"]) if False else ""
    return (f"{i1}if ({cur} != {null}) {{\n{i1}    for (;;) {{\n{i2}    {nxt} = {cur}->next;\n{i2}    if ({nxt} == {null}) {{\n{i2}        {guard}\n{i2}    }}\n"
            f"{i2}    if ((({cur} < {node}) & ({node} < {nxt})) != 1) {{\n{i2}        {cur} = {nxt};\n{i2}        continue;\n{i2}    }}\n{stores}\n{i2}    break;\n{i1}    }}\n{i1}}}")


def args(rng):
    cur, nxt, node = rng.sample(["p", "q", "n", "cur", "tmp"], 3)
    null = rng.choice(["NULL", "NULL", "0"])
    if rng.random() < .2:
        arg, current, cursor, callee = "arg0", "cur", "next", "callee"
        off = rng.choice(["0x10", "16", "0x10", "8"])
        sig = rng.choice(["void *arg0", "void *arg0", "int *arg0"])
        body = (f"    void *cur;\n    void *next;\n    next = arg0;\n    if (next != NULL) {{\n        if (cur) {{\n            cur = next;\n        }} else {{\n            cur = next;\n        }}\n"
                f"        do {{\n            next = *((void **)(((char *)next) + {off}));\n            callee(cur);\n            cur = next;\n        }} while (next != NULL);\n    }}\n")
        if rng.random() < .1:
            body = body.replace("callee(cur)", "other(cur)")
        src = f"void f({sig}) {{\n{body}}}\n"
        lines = current_rows(rng, rng.choice(["0x10", "16", "0x10"]))
        if rng.random() < .8:
            pass
    else:
        decls = "".join(f"    struct N *{v};\n" for v in (cur, nxt) if rng.random() < .92)
        if rng.random() < .1:
            decls += f"    struct N *{cur};\n"
        src = f"void f(struct N *{node}) {{\n{decls}    {cur} = {node};\n" + loop_source(rng, cur, nxt, node, null, "    ") + "\n}\n"
        if rng.random() < .1:
            src = src.replace("continue;\n    }", "continue;\n    }\n    x = 1;", 1)
        lines = edge_rows(rng)
    marks = [" "] * len(lines)
    if rng.random() < .8 and marks:
        marks[rng.randrange(len(marks))] = rng.choice(["*", "x"])
    rows = [[m, ln, ""] for m, ln in zip(marks, lines)]
    if rng.random() < .1:
        rows.append(["", "", ""])
    return [src, "f" if rng.random() < .95 else "zz", rows]


FUNCTIONS = {"measured_cursor_loop_tail.variants": args}
