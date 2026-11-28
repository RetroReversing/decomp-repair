"""Generators for measured_ring_global_capture.variants: a guarded ring update, the target's and draft's assembly rows."""
import random

from . import common

RINGS = ["gRing", "D_80012340", "sRing"]
FILLER = ["nop", "addiu $v0, $v0, 1", "lw $t0, 0x4($a0)", "sw $t1, 0xC($a2)", "jr $ra", "move $v0, $zero", "sll $t0, $t0, 2"]


def target_lines(rng, ring):
    lines = [f"lui $a1, %hi({ring})", f"lw $a1, %lo({ring})($a1)", "addiu $sp, $sp, -24", rng.choice(["beqz $a1, .L80001000", "beqz $a1, .Lx"]),
             "sw $ra, 16($sp)", rng.choice(["lw $a0, 8($a1)", "lw $a0, 0x8($a1)"]), rng.choice(["lw $v1, 16($a1)", "lw $v1, 0x10($a1)"]),
             "slt $v0, $a0, $v1"]
    if rng.random() < .02:
        lines[1] = f"lw $a1, %lo({ring}x)($a1)"
    if rng.random() < .02:
        lines[2] = "addiu $sp, $sp, -32"
    rest = [rng.choice(FILLER) for _ in range(rng.randint(28, 50))]
    for need in ["sw $a0, ($v1)", "sw $v0, 8($a1)", "lw $v1, ($a1)"]:
        if rng.random() < .985:
            rest.insert(rng.randint(0, len(rest)), need.replace("8(", "0x8(") if "8(" in need and rng.random() < .3 else need)
    if rng.random() < .04:
        rest.insert(rng.randint(0, len(rest)), f"lui $a2, %hi({ring})")
    return lines + rest


def candidate_lines(rng, ring):
    rest = [rng.choice(FILLER) for _ in range(rng.randint(34, 56))]
    rest.append(f"lui $a0, %hi({ring})")
    if rng.random() < .93:
        rest.append(f"lui $a1, %hi({ring})")
    if rng.random() < .05:
        rest.append(f"lui $a3, %hi({ring})")
    if rng.random() < .93:
        rest.insert(rng.randint(0, len(rest)), rng.choice(["sw $v0, 8($a0)", "sw $v0, 0x8($a0)"]))
    rng.shuffle(rest)
    return rest


def rows(rng, ring):
    t = target_lines(rng, ring)
    c = candidate_lines(rng, ring)
    n = max(len(t), len(c))
    if rng.random() < .05:
        n = rng.choice([30, 34, 66, 70])
    out = []
    for k in range(n):
        left = t[k] if k < len(t) else ""
        right = c[k] if k < len(c) else ""
        if k >= 8 and rng.random() < .03:
            left = ""
        out.append([rng.choice(["i", "r", ""]), "  " + left if rng.random() < .1 else left, right])
    # the target's witness lines must stay adjacent (empty left rows would be skipped): keep order
    return out[:max(n, 0)]


def source(rng, ring, name):
    uses = rng.choice([4, 6, 6, 7, 9, 8, 7])
    stmts = []
    for k in range(uses - 1):
        stmts.append(rng.choice([f"    {ring}->x = {k};", f"    foo({ring});", f"    y = {ring}->count + {k};"]).replace("->", "->") if False else f"    foo({ring}, {k});")
    if rng.random() < .07:
        stmts.append(f"    {ring} = 0;")
    if rng.random() < .05:
        stmts.append(f"    p = &{ring};")
    if rng.random() < .04:
        stmts.append("    // note")
    if rng.random() < .04:
        stmts.append(f"    {ring} == 1;")
    decls = "".join(f"    s32 {v};\n" for v in rng.sample(["a", "b", "c"], rng.choice([1, 1, 1, 2, 2, 3, 0]))) if rng.random() < .93 else "    u8 q;\n"
    guard = rng.choice([f"if ({ring} != NULL)", f"if ( {ring}!=NULL )", f"if ({ring} == NULL)"] if rng.random() < .1 else [f"if ({ring} != NULL)"])
    sig = rng.choice(["void %s(void)"] * 18 + ["int %s(void)", "void %s(int a)"]) % name
    ext = rng.choice([f"extern void *{ring};"] * 12 + [f"extern void * {ring} ;", f"extern u8 *{ring};"])
    if rng.random() < .05:
        ext = ""
    extra = rng.choice(["", "", "", "#define FOO 1\n", "volatile int zz;\n"]) if rng.random() < .1 else ""
    return f"{ext}\n{extra}{sig} {{\n{decls}    {guard} {{\n" + "\n".join(stmts) + "\n    }\n}\n"


def variants(rng):
    ring = rng.choice(RINGS)
    name = rng.choice(["f", "func_80001000"])
    src = source(rng, ring, name)
    header = rng.choice(["", "", "", "extern int z;", f"#define {ring} 1", "#define __repair_ring 1"]) if rng.random() < .15 else ""
    return [src, name if rng.random() < .97 else "zz", header, rows(rng, ring) if rng.random() < .97 else rows(rng, ring)[:3]]


FUNCTIONS = {"measured_ring_global_capture.variants": variants}
