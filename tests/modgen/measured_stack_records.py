"""Generators for measured_stack_records (tests/module_diff.py): twelve instruction rows of a stack-record call (target with the payload store, candidate without) and the draft's C, with the mutations that make each check refuse."""
NAME = "func_80001234"


def args(rng):
    record = rng.choice([16, 16, 24, 8, 18])
    pad = rng.choice([8, 8, 16, 24, 4, 72])
    saved = record + 8 + pad
    frame = saved + 8
    if rng.random() < .1:
        frame += 8
    tag = rng.choice([1, -1, 5, 0x10, 22])
    delta = rng.choice([4, -4, 8, 0x20])
    store = rng.choice(["sw", "sw", "sh"])
    payload = record + 4 if rng.random() < .93 else record + 8
    spell = lambda n: rng.choice([str(n), hex(n)]) if n >= 0 else str(n)
    target = [f"addiu $sp, $sp, -{frame}", f"addiu $v0, $zero, {tag}", f"addiu $a0, $a0, {delta}", f"{store} $a1, {payload}($sp)",
              f"addiu $a1, $sp, {record}", "move $a2, $zero", f"sw $ra, {saved}($sp)", "jal callee", f"sh $v0, {record}($sp)",
              f"lw $ra, {saved}($sp)", "jr $ra", f"addiu $sp, $sp, {frame}"]
    ls, lf = saved - pad, frame - pad
    cand = [f"addiu $sp, $sp, -{lf}", target[1], target[2], "", target[4], target[5], f"sw $ra, {ls}($sp)", target[7], target[8],
            f"lw $ra, {ls}($sp)", "jr $ra", f"addiu $sp, $sp, {lf}"]
    if rng.random() < .1:
        cand[rng.randrange(12)] = "nop"
    if rng.random() < .1:
        target[3] = target[3].replace("$a1", "$a2")
    if rng.random() < .05:
        cand[3] = "nop"
    if rng.random() < .05:
        cand = cand[:11]
    cand = [c.replace(" ", rng.choice([" ", "  "]), 1) if rng.random() < .1 else c for c in cand]
    rows = [[rng.choice(["i", "r"]), left, right] for left, right in zip(target, cand + [""] * (12 - len(cand)))]
    rows = rows[:len(cand)] if len(cand) < 12 and rng.random() < .5 else rows
    tt, pt = rng.choice(["s16", "u16"]), rng.choice(["s32", "u32", "u16", "s16"])
    first, second, tv, pv = "arg0", "arg1", "tagv", "pay"
    if rng.random() < .05:
        second = "arg0"
    c_tag = tag if rng.random() < .93 else tag + 1
    c_delta = rng.choice([str(delta), str(delta)] + ([hex(delta)] if delta > 0 else []) + [str(delta + 4)])
    callee = "callee" if rng.random() < .93 else NAME
    p0 = rng.choice(["s32", "u32", "void *", "void*"])
    p1 = rng.choice(["s16", "u32", "s32", "u16"])
    body = (f"    {tt} {tv};\n    {pt} {pv};\n    {pv} = {second};\n    {tv} = {c_tag};\n    {callee}({first} + {c_delta}, &{tv}, 0);\n")
    if rng.random() < .05:
        body = body.replace(f"{pv} = ", "x = ")
    src = f"void {NAME}({p0} {first}, {p1} {second}) {{\n{body}}}\n"
    header = rng.choice(["", "", "extern void callee(s32 a, u16 *b, s32 c);", "int __repair_stack_record;"] if rng.random() < .97 else [""])
    if rng.random() < .03:
        src += "int __repair_stack_record;\n"
    return [src, NAME if rng.random() < .97 else "zz", header, rows]


FUNCTIONS = {"measured_stack_records.variants": args}
