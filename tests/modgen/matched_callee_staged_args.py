"""Generators for matched_callee_staged_args: a handler calling `outer((u8 *)p + 4, first(a, b), second(c, d));` with its prototypes,
the target's jal sequence, and a matched s32 callee; each piece is dropped or spoiled now and then."""
from . import common

PROTO_FIRST = ["s16 first_fn(s32 a, s32 b);", "s32 first_fn(s32 a, s32 b);", "  s16  first_fn(void *p);", ""]
OUTER = ["void outer_fn(void *, s16, s32);", "void outer_fn(void *, s32, s32);", "void outer_fn(void*,s16,s32);", ""]
ARG0 = ["(u8 *)p + 4", "(u8*) p+4", "(u8 *)arg0 + 4", "p + 4", "(u8 *)p + 8"]
FIRST = ["first_fn(a, b)", "first_fn( a , b )", "first_fn(a)", "first_fn(a, 1)", "other(a, b)"]
SECOND = ["second_fn(c, d)", "second_fn(c++, d)", "second_fn(x = c)", "second_fn(vol(c))", "second_fn()", "second_fn(c, d) + 1", "second_fn(c == d)"]
CALLEES = ["s32 first_fn(s32 a, s32 b) {\n    return a;\n}\n", "s16 first_fn(s32 a, s32 b) { return a; }", "", "s32 first_fn(void) {"]


def asm(rng, good=False):
    if good:
        return rng.choice(["jal first_fn\nnop\njal second_fn\nnop\naddu $s0, $v0, $zero\nsll $a1, $s0, 0x10\nsra $a1, $a1, 0x10",
                           "/* 1 */ jal first_fn\n  JAL   second_fn\n  ADDU $s1,$v0,$zero\nnop\nsll $a2, $s1, 16\nsra $a2, $a2, 16\n"])
    lines = []
    if rng.random() < .9:
        lines += ["jal first_fn", "nop"]
    lines += ["jal second_fn" if rng.random() < .9 else "jal other", "nop"]
    if rng.random() < .9:
        lines.append(rng.choice(["addu $s0, $v0, $zero", "ADDU $s1,$v0,$zero", "move $s0, $v0"]))
    if rng.random() < .9:
        lines.append(rng.choice(["sll $a1, $s0, 0x10", "sll $a1,$s0,16", "sll $a2, $s0, 16", "sll $a1, $s1, 16"]))
    if rng.random() < .9:
        lines.append(rng.choice(["sra $a1, $a1, 0x10", "sra $a1,$a1,16", "sra $a2, $a2, 16"]))
    lines = [rng.choice(["", "  ", "/* 123 */ "]) + x for x in lines]
    return "\n".join(lines) + rng.choice(["", "\n"])


def args(rng):
    name = rng.choice(["handler", "handler", "handler", "func_80001"])
    if rng.random() < .6:
        pre = "s16 first_fn(s32 a, s32 b);\nvoid outer_fn(void *, s16, s32);"
        call = f"    outer_fn((u8 *)p + 4, first_fn(a, b), second_fn({rng.choice(['c, d', 'c', 'f(c), 2'])}));"
        source = f"{pre}\nvoid handler(void *p, s32 a) {{\n    {rng.choice(['', 'x = 1;'])}\n{call}\n}}\n"
        return [source, "handler", asm(rng, True), "s32 first_fn(s32 a, s32 b) { return a; }", ""]
    pre = "\n".join(x for x in [rng.choice(PROTO_FIRST), rng.choice(OUTER)] if x)
    call = f"    outer_fn({rng.choice(ARG0)}, {rng.choice(FIRST)}, {rng.choice(SECOND)});"
    if rng.random() < .1:
        call = call.replace(");", ")")
    extra = rng.choice(["", "    volume = 1;", "    " + common.c_text(rng, 3)])
    source = f"{pre}\nvoid handler(void *p, s32 a) {{\n{extra}\n{call}\n}}\n"
    if rng.random() < .05:
        source += "#define s16 short\n"
    return [source, name, asm(rng), rng.choice(CALLEES), rng.choice(["", "", "#define u8 x\n"])]


FUNCTIONS = {"matched_callee_staged_args.variants": args}
