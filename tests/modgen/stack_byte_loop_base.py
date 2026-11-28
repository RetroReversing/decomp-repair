"""Generators for stack_byte_loop_base: a guarded in-place byte copy loop over a stack array, and the target's listing."""
NAMES = ["f", "func_80001234"]
ASM = ["addiu $a2, $sp, %(off)s", "beqz $a1, .L80001000", "sb $a1, %(off)s($sp)", "nop", ".L80001010:", "addu $a3, $a2, $v0",
       "lbu $t0, %(z)s($a3)", "addiu $a0, $a0, %(one)s", "addiu $v0, $v0, 1", "addiu $t0, $t0, -%(one)s", "sb $t0, %(z)s($a3)",
       "lbu $t1, %(z)s($a0)", "%(mv)s $t2, $a2%(zero)s", "addu $t2, $t2, $v0", "bnez $t1, .L80001010", "sb $t1, %(z)s($t2)"]


def asm(rng):
    sub = dict(off=rng.choice(["0x10", "16", "0x18"]), z=rng.choice(["0", "0x0", ""]), one=rng.choice(["1", "0x1"]),
               mv=rng.choice(["move", "addu", "or"]), zero="")
    if sub["mv"] != "move":
        sub["zero"] = rng.choice([", $zero", ""])
    rows = [r % sub for r in ASM]
    if rng.random() < .15:
        rows[rng.randrange(len(rows))] = "nop"
    if rng.random() < .1:
        rows[2] = rows[2].replace("$a1", "$a2")
    out = []
    for i, r in enumerate(rows):
        out.append(("/* %X 80001000 24020001 */ " % (i * 4) if rng.random() < .5 else "") + rng.choice(["", "  ", "\t"]) + r.replace(" ", rng.choice([" ", " ", "  "]), 1))
    text = rng.choice(["\n", "\r\n"]).join(out) + rng.choice(["\n", ""])
    return text


def source(rng, name):
    v = dict(arr=rng.choice(["buf", "arr"]), t=rng.choice(["u8", "unsigned char", "s8", "u16"]), n=rng.choice(["8", "0x10", "0"]),
             cl=rng.choice(["buf", "(buf)"]), pre=rng.choice(["    s32 idx;\n", "    s32 idx = 0;\n", ""]))
    cl = v["cl"] if v["cl"] != "(buf)" else "(%s)" % v["arr"]
    if v["cl"] == "buf":
        cl = v["arr"]
    body = (f"    {v['t']} {v['arr']}[{v['n']}];\n    u8 *addr;\n    u8 val;\n    u8 nxt;\n    u8 *inp;\n{v['pre']}"
            f"    s32 head;\n    idx = 1;\n    {v['arr']}[0] = head;\n    if (head != 0) {{\n        inp = s;\n        do {{\n"
            f"            addr = &{cl}[idx];\n            val = *addr;\n            inp += 1;\n            idx += 1;\n"
            f"            *addr = val - 1;\n            nxt = *inp;\n            {cl}[idx] = nxt;\n        }} while (nxt != 0);\n    }}\n")
    if rng.random() < .1:
        body = body.replace("head;\n    idx", "head;\n    foo();\n    idx", 1)
    if rng.random() < .1:
        body = body.replace("    idx = 1;\n    ", "    idx = 1;\n    ", 1).replace("\n    s32 head;", "\n    s32 head; /* c */")
    return "void %s(char *s) {\n%s}\n" % (name, body)


def args(rng):
    name = rng.choice(NAMES)
    a = asm(rng) if rng.random() > .1 else "no stack"
    return [source(rng, name), name if rng.random() < .96 else "zz", rng.choice(["mips"] * 15 + ["arm", None]), a, rng.choice(["", "extern int __repair_byte_buffer;\n"])]


FUNCTIONS = {"stack_byte_loop_base.variants": args}
