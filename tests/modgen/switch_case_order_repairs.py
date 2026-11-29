"""Generators for switch_case_order_repairs: switches whose arms each end in break or return, with stacked labels, local labels and asm."""
from decomprepair import switch_case_order_repairs as _m

VALUES = ["0", "1", "16", "17", "0x10", "2u", "5L", "-1", "010", "'a'", "3", "1 + 2", "0b11", "7", "A", "0x7FFFFFFF"]
EXITS = ["break;", "break;", "return;", "return x;", "goto done;", "x = 1;", "g(); break;"]


def args(rng):
    n = rng.randint(2, 5)
    values = rng.sample(VALUES[:8] + VALUES[8:], n) if rng.random() < .5 else rng.sample(["0", "1", "2", "3", "4", "16", "17", "5"], n)
    arms = []
    for k, v in enumerate(values):
        label = f"case {v}:" if rng.random() < .9 else "default:"
        if rng.random() < .15:
            label = f"case {k + 20}:\n    " + label
        body = f"        h({k});\n        " + rng.choice(EXITS)
        if rng.random() < .1:
            body = f"        h({k});\n    local{k}:\n        g();\n        " + rng.choice(["break;", "return;"])
        if rng.random() < .05:
            body = body.replace("g()", f"goto local{(k + 1) % n}")
        arms.append(f"    {label}\n{body}")
    if rng.random() < .08:
        arms[0] = arms[0].replace("break;", "")
    pre = rng.choice(["", "", "    x = (s32)lbu(p) + 1;\n", "    sel = (*p + 3);\n", "    sel = foo(p, 4);\n"])
    sel = "sel" if "sel" in pre else "x"
    src = "void f(int x, int sel, char *p) {\n" + pre + f"  switch ({sel}) {{\n" + "\n".join(arms) + "\n  }\n}\n"
    if rng.random() < .1:
        src = src.replace("switch (", "goto *p; switch (", 1)
    if rng.random() < .1:
        src = src.replace("  switch", "  if (x) { switch", 1).replace("\n  }\n}\n", "\n  } }\n}\n")
    asm = ""
    if rng.random() < .4:
        base = "/* 1 80000000 00000000 */ "
        lo, hi = rng.choice([("1", "2"), ("1", "3"), ("2", "3")])
        off = rng.choice(["3", "0x3", "1"])
        asm = "\n".join(base + t for t in [
            f"lb $v0, {off}($a0)", f"addiu $v1, $zero, {lo}", f"beq $v0, $v1, .L1", f"slti $at, $v0, {int(hi) + 0}", "bnez $at, .L2",
            f"addiu $a1, $zero, {hi}", "beq $v0, $a1, .L3"]) + "\n"
        if rng.random() < .3:
            asm = asm.replace("slti $at, $v0, " + hi, "slti $at, $v0, 077")
        if rng.random() < .3:
            asm = asm.replace("$v0, $a1", "$v1, $a1")
    return [src, "f" if rng.random() < .97 else "g", asm]


FUNCTIONS = {"switch_case_order_repairs.variants": args}
