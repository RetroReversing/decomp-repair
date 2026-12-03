"""Generators for dropped_address_argument (tests/module_diff.py): callers whose calls lost a trailing symbol address, with the
target's `jal` runs (a `lui`/`addiu` pair, a saved-register copy, loads and stores around the call) and the file's prototypes."""
from .common import mutate

CALLEES = ["wrap", "relocate", "load_bank", "wrap2"]
SYMS = ["D_A", "D_B", "D_C", "gTable", "sName"]


def args(rng):
    callees = rng.sample(CALLEES, rng.randint(1, 3))
    protos = []
    for c in callees:
        if rng.random() < .8:
            protos.append(rng.choice([f"void {c}(s32); /* matched callee */", f"void {c}(s32, s32);", f"s32 {c}(void *);", f"extern void {c}();",
                                       f"void {c}(s32);"]))
    syms = rng.sample(SYMS, 3)
    externs = []
    for s_ in syms:
        if rng.random() < .35:
            externs.append(rng.choice([f"extern s32 {s_};", f"extern u8 {s_}[];", f"extern struct Foo {s_};"]))
    calls_src = []
    asm = ["glabel load"]
    saved = {}
    if rng.random() < .6:
        s_ = rng.choice(syms)
        asm += [f"lui $s0, %hi({s_})", f"addiu $s0, $s0, %lo({s_})"]
        saved["$s0"] = s_
    for _ in range(rng.randint(2, 6)):
        c = rng.choice(callees)
        nargs = rng.randint(0, 3)
        arg_text = ", ".join(rng.choice(["x", "M2C_FIELD(&gSlots, s32 *, 0x10)", "f(1, 2)", "y + 1", "arg0"]) for _ in range(nargs))
        calls_src.append(f"    {c}({arg_text});")
        kind = rng.random()
        for i in range(nargs):
            asm.append(rng.choice([f"lw $a{i}, 0x{rng.randrange(0, 64, 4):x}($s1)", f"move $a{i}, $s1", f"addiu $a{i}, $zero, 1"]))
        reg = f"$a{nargs}"
        if kind < .45:
            s_ = rng.choice(syms)
            asm.insert(len(asm) - nargs, f"lui {reg}, %hi({s_})")
            asm += ["jal " + c, f"addiu {reg}, {reg}, %lo({s_})"]
        elif kind < .7 and saved:
            asm += ["jal " + c, rng.choice([f"addu {reg}, $s0, $zero", f"move {reg}, $s0", f"or {reg}, $s0, $zero", f"move {reg}, $s0, $zero"])]
        elif kind < .85:
            asm += ["jal " + c, "nop"]
        else:
            asm += [f"lui {reg}, %hi({rng.choice(syms)})", "jal " + c, "nop"]
        if rng.random() < .15:
            asm.append(rng.choice(["lw $s0, 4($sp)", "addiu $s0, $zero, 3", "sw $a1, 0($sp)", "nop"]))
    src = "\n".join(protos + externs + ["", "void load(void) {"] + calls_src + ["}", ""])
    if rng.random() < .1:
        src = src.replace("load(void)", "load(void)\n", 1)
    asm_text = "\n".join(("  " + l if rng.random() < .5 else l) for l in asm) + "\n"
    if rng.random() < .1:
        asm_text = asm_text.replace("jal ", "jal  ", 1)
    arch = rng.choice([None, None, "mips", "mips", "mips", "arm"])
    return [src, rng.choice(["load"] * 12 + ["other"]), rng.choice([asm_text] * 12 + [None, ""]), arch, rng.choice(["", "", "extern u8 D_A[];\n", "extern s32 gTable;\n"])]


FUNCTIONS = {"dropped_address_argument.variants": args}
