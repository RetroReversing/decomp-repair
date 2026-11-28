"""Generators for measured_control_flow (tests/module_diff.py): the two shapes of the module's tests, mutated."""
from . import common


def flag_source(rng):
    res = rng.choice(["result", "flag", "r"])
    typ = rng.choice(["int", "int", "int", "s32", "u32", "int", "s32", "short", "static int"])
    label = rng.choice(["out", "done"])
    zero = rng.choice(["0"] * 8 + ["1"])
    goto = rng.choice([f"goto {label};"] * 9 + ["break;"])
    merge = rng.choice([f"{res} = work;"] * 8 + [f"{res} = 1 + work;", f"{res} = work2;"])
    test = rng.choice([f"if ({res} == 0) finish(p);"] * 8 + [f"if ({res} != 0) finish(p);", f"if ({res}) finish(p);", f"if ({res}   ==   0 ) finish(p);"])
    lab = f"{label}:" if rng.random() < .93 else "other:"
    chk = rng.choice(["check(p)"] * 8 + [f"check(&{res})", f"check({res})"])
    pre = rng.choice([""] * 9 + ["#define %s 1\n" % res])
    return (f"{pre}\nvoid f(void *p) {{\n    {typ} {res};\n    int work = 0;\n    if (p) {{\n        if ({chk}) {{ {res} = {zero}; {goto} }}\n        work = 1;\n    }}\n"
            f"    {merge}\n{lab}\n    {test}\n}}\n")


def count_source(rng):
    cnt = rng.choice(["count", "n"])
    res = rng.choice(["result", "out"])
    cur = rng.choice(["cursor", "c"])
    loop = rng.choice([f"value = M2C_FIELD({cur}, u16 *, 8);\n            {cur} = M2C_FIELD({cur}, void **, 0);\n            {cnt} += value == kind;"] * 8
                      + [f"{cnt} += value == kind;\n            {cnt} += 1;", f"value = 1;\n            {cnt} += value == kind;"])
    init = rng.choice([f"{cnt} = 0;"] * 8 + [f"{cnt} = 1;", ""])
    copy = rng.choice([f"{res} = {cnt};"] * 8 + [f"{res} = {cnt} + 1;"])
    ret = rng.choice([f"return {res};"] * 9 + ["return 0;"])
    decl = rng.choice([f"    s32 {res};\n"] * 8 + [""])
    src = (f"s32 f(void *head, s32 kind) {{\n    s32 {cnt};\n{decl}    void *{cur};\n    u16 value;\n    {init}\n    {cur} = head;\n    {res} = 0;\n    if ({cur} != NULL) {{\n        do {{\n"
           f"            {loop}\n        }} while ({cur} != NULL);\n        {copy}\n    }}\n    {ret}\n}}")
    if rng.random() < .1:
        src = src.replace("value =", "goto x; value =", 1)
    return src


def variants(rng):
    src = flag_source(rng) if rng.random() < .5 else count_source(rng)
    if rng.random() < .3:
        # put the opposite family's rows on the other source half the time
        pass
    kind = rng.random()
    if kind < .45:
        reg = rng.choice(["$v0", "$v0", "$v1"])
        src_reg = rng.choice(["$a1", "$a0", "$a3"])
        rows = [(" ", "bne $v1, $v0, out", "bne $v1, $v0, out"), ("r", f"move {reg}, {src_reg}", f"move {reg}, $zero")]
        if rng.random() < .1:
            rows[1] = ("r", rows[1][1], f"move {reg}, $a1")
        if rng.random() < .1:
            rows[0] = ("r", rows[0][1], rows[0][2])
        if rng.random() < .1:
            rows = rows[1:]
        if rng.random() < .1:
            rows[0] = (" ", "beq $v1, $v0, out", "beq $v1, $v0, out")
    elif kind < .9:
        rows = [(" ", "beqz $v1, 60", "beqz $v1, 60"), ("r", "move $v0, $a1", "move $v0, $zero"), (" ", "lhu $v0, 8($v1)", "lhu $v0, 8($v1)")]
        if rng.random() < .1:
            rows[1] = ("r", "move $v0, $a1", "move $v0, $a2")
        if rng.random() < .1:
            rows[2] = (" ", "lhu $v0, 8($v1)", "lbu $v0, 8($v1)")
        if rng.random() < .1:
            rows = rows[:2]
        if rng.random() < .05:
            rows[0] = (" ", "bnez $v1, 60", "bnez $v1, 60")
    else:
        rows = [(rng.choice([" ", "r"]), rng.choice(["nop", "move $v0, $a1", "bne $v1, $v0, out"]), rng.choice(["nop", "move $v0, $zero"])) for _ in range(rng.randint(0, 4))]
    name = "f" if rng.random() < .95 else "g"
    return [src, name, rows]


FUNCTIONS = {"measured_control_flow.variants": variants}
