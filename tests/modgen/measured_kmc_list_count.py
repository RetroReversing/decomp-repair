"""Generators for measured_kmc_list_count (tests/module_diff.py): the test's list walk with the evidence rows varied."""
import random


def source(rng):
    cur = rng.choice(["node", "p", "cur"])
    head = rng.choice(["head", "h", "list"])
    off = rng.choice(["4", "0x8", "12", "0", "8U"])
    vol = "volatile " if rng.random() < .05 else ""
    body = f"    {vol}void *{cur};\n    {cur} = *{head};\n    if ({cur} != NULL) {{\n        do {{\n            {cur} = M2C_FIELD({cur}, void **, {off});\n        }} while ({cur} != NULL);\n    }}\n"
    if rng.random() < .1:
        body = body.replace("do {\n", "do {\n            call();\n")
    if rng.random() < .1:
        body = body.replace("void *" + cur, "void *" + cur + "; int __repair_count", 1)
    if rng.random() < .1:
        body = body.replace(f"{cur} = M2C_FIELD", f"{cur}  =  M2C_FIELD")
    sig = rng.choice([f"void f(void **{head})", f"void f(void ** {head})", f"int f(void **{head})", f"void f(void *{head})", f"void f(void **q)"])
    pre = rng.choice(["", "", "", "void f(void **);\n", "static int z;\n"])
    return pre + sig + " {\n" + body + ("}\n" if rng.random() < .1 else "}")


ROWS = [("|", "move $v0, $zero", "nop"), ("|", "addiu $v0, $v0, 1", "nop")]


def variants(rng):
    rows = [list(r) for r in ROWS]
    r = rng.random()
    if r < .1:
        rows = rows[:1]
    elif r < .2:
        rows[0][1] = "move   $v0,  $zero"
    elif r < .3:
        rows[1][1] = "addiu $v0, $v0, 0x1"
    elif r < .35:
        rows[1][0] = " "
    if rng.random() < .3:
        rows.insert(rng.randint(0, len(rows)), [" ", "nop", "nop"])
    header = rng.choice(["", "", "", "void f(void **);", "int __repair_count;", "/* x */"])
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), header, [tuple(x) for x in rows]]


FUNCTIONS = {"measured_kmc_list_count.variants": variants}
