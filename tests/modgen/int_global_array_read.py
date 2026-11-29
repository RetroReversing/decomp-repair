"""Generators for int_global_array_read (tests/module_diff.py): globals read in a function plus assembly with the early `lui`, the
held or built address and the repeated loads of tests/test_int_global_array_read.py."""
from . import common

TYPES = ["s32", "u8", "u16", "s16", "void *", "char", "int", "unsigned short", "f32", "u32 *", "Rec *"]


def asm_for(rng, sym):
    shape = rng.choice(["early", "early", "adjacent", "built", "held", "reload", "at", "gp", "heldbad"])
    r = rng.choice(["$v0", "$v1", "$s3", "$a0"])
    pre = ["glabel f", "/* 0 80000000 27BDFFE8 */  addiu $sp, $sp, -0x18"]
    if shape == "early":
        body = [f"lui {r}, %hi({sym})", "sw $ra, 0x14($sp)", "lw $v1, 0x8C($s0)", f"lw {r}, %lo({sym})({r})"]
    elif shape == "adjacent":
        body = [f"lui {r}, %hi({sym})", f"lw {r}, %lo({sym})({r})"]
    elif shape == "built":
        body = [f"lui {r}, %hi({sym})", f"addiu {r}, {r}, %lo({sym})", f"lw $v0, 0x20({r})", f"lw $v1, 0x1C({r})"]
        if rng.random() < .3:
            body.append(f"lw $a0, %lo({sym})({r})")
    elif shape == "held":
        body = [f"lui $v0, %hi({sym})", f"lbu $a0, %lo({sym})($v0)", "jal put", "nop", f"lui {r}, %hi({sym})", f"addiu {r}, {r}, %lo({sym})", f"lbu $a0, 0({r})", f"lbu $a1, ({r})"]
    elif shape == "heldbad":
        body = [f"lui {r}, %hi({sym})", f"addiu {r}, {r}, %lo({sym})", f"move {r}, $zero", f"lbu $a0, 0({r})"]
    elif shape == "reload":
        body = [f"lui $v1, %hi({sym})", f"lw $a0, %lo({sym})($v1)", "sw $a0, 0($s0)", f"lw $a1, %lo({sym})($v1)", f"lw $a2, %lo({sym})($v1)"]
    elif shape == "at":
        body = [f"lui $at, %hi({sym})", f"lw $v0, %lo({sym})($at)", "nop", "nop"]
    else:
        body = [f"lui $v0, %hi({sym})", "nop", f"lw $a1, %gp_rel({sym})($gp)", f"lw $a0, %lo({sym})($v0)"]
    lines = pre + [f"/* {i * 4:X} 8000 00 */  {l}" if rng.random() < .5 else l for i, l in enumerate(body)]
    return "\n".join(lines) + "\n"


def args(rng):
    syms = [rng.choice(["D_800B9EA4", "D_A", "D_80000010"]), "D_800B9EB0"]
    n = rng.choice([1, 1, 2])
    decls = [f"extern {rng.choice(TYPES)} {syms[i]};" for i in range(n)]
    uses = []
    for i in range(n):
        s = syms[i]
        for _ in range(rng.randint(1, 3)):
            uses.append(rng.choice([f"(x + {s})", f"{s}", f"(*(s32 *)((s8 *)({s}) + {rng.choice(['0x20', '0x1C'])}))", f"{s}->unk75", f"M2C_FIELD({s}, u16 *, 2)", f"&{s}", f"{s} = 1",
                                    f"({s}++)", f"{s}.x", f"{s}[1]", f"foo({s})", f"(char *)&{s}"]) if rng.random() < .2 else f"({rng.choice(['x + ', ''])}{s})")
    lines = [f"    y = {u};" for u in uses]
    src = "\n".join(decls) + "\n\nvoid f(void *arg0) {\n    s32 x;\n    s32 y;\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src += f"void other(void) {{ {syms[0]} = 0; }}\n"
    asm = asm_for(rng, syms[0])
    if n == 2 and rng.random() < .6:
        asm += asm_for(rng, syms[1])
    if rng.random() < .05:
        asm = ""
    header = rng.choice(["", "", "", "", f"extern s32 {syms[0]};"])
    return [src, rng.choice(["f"] * 14 + ["g"]), header, asm]


def sym_asm(rng):
    sym = rng.choice(["D_A", "D_800B9EA4"])
    return [sym, asm_for(rng, sym)]


FUNCTIONS = {"int_global_array_read.variants": args, "int_global_array_read.early_address": sym_asm,
             "int_global_array_read.address_taken": sym_asm, "int_global_array_read.held_address": sym_asm,
             "int_global_array_read.reloaded": sym_asm}
