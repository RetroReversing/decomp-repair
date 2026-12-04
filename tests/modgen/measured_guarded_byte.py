"""Generators for measured_guarded_byte (tests/module_diff.py): the bounded-cursor byte check asm rows and a u32 draft."""


def variants(rng):
    callee = rng.choice(["func_80001000", "advance"])
    marker = rng.choice(["127", "100", "7", "0", "3", "255"])
    left = [f"jal {callee}", "move $s1, $a2", "move $a0, $v0", "sltu $v0, $a0, $s0", "bnez $v0, 16", f"addiu $v0, $zero, {marker}",
            "sb $zero, ($s1)", "j .L80001234", "move $a0, $s0", "lb $v1, ($a0)", "bne $v1, $v0, 12", "addiu $v0, $zero, 1"]
    if rng.random() < .06:
        left[rng.randrange(12)] = "nop"
    rows = [[" ", l, l] for l in left]
    if rng.random() < .93:
        rows[9] = ["r", "lb $v1, ($a0)", "lw $v1, ($a0)"]
    cur, end, flag, arg = rng.choice([("cur", "limit", "out", "arg0"), ("p", "e", "f", "a")] * 5 + [("p", "p", "f", "a")])
    dm = marker if rng.random() < .93 else "9"
    dc = callee if rng.random() < .95 else "other"
    deref = f"*(s32 *){cur}" if rng.random() < .95 else f"*(u8 *){cur}"
    body = (f"    u32 {cur};\n    {cur} = {dc}();\n    if ({cur} >= {end}) {{\n        *{flag} = 0;\n        {cur} = {end};\n"
            f"    }} else if ({deref} == {dm}) {{\n        *{flag} = 0;\n    }} else {{\n        *{flag} = 1;\n    }}\n    return {cur};\n")
    sig = f"u32 fn(s32 {arg}, u32 {end}, s8 *{flag})" if rng.random() < .95 else f"u32 fn(s32 {arg}, u32 {end}, s16 *{flag})"
    decl = f"u32 {callee}();\n" if rng.random() < .93 else ""
    hdr = rng.choice([""] * 8 + [f"#define {cur} 1", f"u32 {callee}();"])
    src = f"{decl}{sig}\n{{\n{body}}}" + rng.choice(["", "", "\n"])
    return [src, "fn" if rng.random() < .96 else "nope", hdr, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_guarded_byte.variants": variants}
