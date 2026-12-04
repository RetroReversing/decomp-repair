"""Generators for measured_kmc_event_record (tests/module_diff.py): the event-post asm rows and a draft with three stack locals."""


def variants(rng):
    code = rng.choice(["1", "0x10", "7"])
    queue = rng.choice(["24", "8", "40"])
    post = rng.choice(["func_80001000", "post_event"])
    left = ["addiu $sp, $sp, -40", f"addiu $v0, $zero, {code}".replace("0x10", "16"), f"addiu $a0, $a0, {queue}",
            "sb $a1, 20($sp)", "addiu $a1, $sp, 16", "sb $a2, 21($sp)", "move $a2, $zero", "sw $ra, 32($sp)",
            f"jal {post}", "sh $v0, 16($sp)", "lw $ra, 32($sp)", "jr $ra", "addiu $sp, $sp, 40"]
    if rng.random() < .08:
        left[rng.randrange(13)] = "nop"
    rows = [[" ", l, l] for l in left]
    if rng.random() < .93:
        rows[3] = ["r", left[3], ""]
        rows[5] = ["r", left[5], ""] if rng.random() < .93 else [" ", left[5], left[5]]
    ev, f1, f2 = rng.choice([("e", "a", "b"), ("ev", "first", "second"), ("e", "e", "b")])
    a1, a2, q = rng.choice([("x", "y", "q"), ("arg1", "arg2", "queue")])
    dcode = code if rng.random() < .92 else "2"
    dq = queue if rng.random() < .92 else "5"
    dcall = post if rng.random() < .95 else "other"
    body = (f"    s16 {ev}; s8 {f1}; s8 {f2};\n    {f1} = {a1}; {f2} = {a2}; {ev} = {dcode};\n"
            f"    {dcall}({q} + {dq}, &{ev}, 0);\n")
    vol = rng.choice([""] * 9 + ["    int __repair_event;\n"])
    sigs = f"void fn(s32 {q}, s8 {a1}, s8 {a2})" if rng.random() < .93 else f"void fn(s32 {q}, s8 {a2}, s8 {a1})"
    src = f"{sigs}\n{{\n{vol}{body}}}" + rng.choice(["", "", "\n"])
    return [src, "fn" if rng.random() < .96 else "nope", "", [tuple(r) for r in rows]]


FUNCTIONS = {"measured_kmc_event_record.variants": variants}
