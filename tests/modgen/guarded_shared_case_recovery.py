"""Generators for guarded_shared_case_recovery (tests/module_diff.py): a switch with a guarded `if/else` case and the target's dispatch."""


def source(rng, G):
    ind = "    "
    other = [v for v in (1, 2, 5, 9, 0x10) if v != G][:rng.randint(1, 3)]
    guard = rng.choice(["x != 0", "flag != 0", "a != 0"])
    arm = f"{ind}case {G}:\n{ind}    if ({guard}) {{\n{ind}        a = 1;\n{ind}    }} else {{\n{ind}        foo(b);\n{ind}    }}\n{ind}    break;\n"
    if rng.random() < .1:
        arm = arm.replace("    break;", "    return;")
    if rng.random() < .08:
        arm = arm.replace("foo(b);", "goto out;")
    rest = "".join(f"{ind}case {v}:\n{ind}    a = {v};\n{ind}    break;\n" for v in other)
    if rng.random() < .1:
        rest += f"{ind}case 0{rng.choice([7, 8])}:\n{ind}    break;\n"
    return f"void f(s32 sel, s32 flag) {{\n{ind}s32 a;\n{ind}switch (sel) {{\n{arm}{rest}{ind}}}\n}}\n", other


def args(rng):
    G = rng.choice([3, 4, 0x20])
    src, other = source(rng, G)
    S = rng.choice([0x30, 0x31, other[0]])
    sel = rng.choice(["$a0", "$a0", "$a1"])
    num = lambda v: hex(v) if rng.random() < .5 else str(v)
    pad = rng.choice(["nop", "addiu $v1, $v1, 1"])
    asm = f"glabel f\n/* 0 */ addiu $v0, $zero, {num(G)}\nbeq {sel}, $v0, .L1\nori $v0, $zero, {num(S)}\nbeq {sel if rng.random() < .93 else '$a2'}, $v0, .L2\n.L1:\nbeqz $a1, .L2\n{pad}\n.L2:\nlui $a0, 1\njal foo\nnop\nendlabel f\n"
    if rng.random() < .1:
        asm = asm.replace(".L2:\nlui", ".L2:\nnop\nnop\nlui")
    if rng.random() < .03:
        asm = asm.replace(f"{num(S)}", "09", 1)
    return [src, rng.choice(["f"] * 9 + ["g"]), asm if rng.random() < .95 else ""]


FUNCTIONS = {"guarded_shared_case_recovery.variants": args}
