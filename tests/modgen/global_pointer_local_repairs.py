"""Generators for global_pointer_local_repairs (tests/module_diff.py): a tested global pointer used several times (with calls, stores and
`switch` blocks), linked insert / list transfer assembly with their drafts, and the diff rows of the scoped field read and the table
compare pointer, each seeded from the module's own tests and perturbed so firing and refusing branches both occur."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate

GLOBALS = ["D_800BD554", "gActor", "state", "pool", "g_ptr", "D_80107EA8"]
CALLEES = ["g", "h", "k", "func_80001000", "consume"]


def variants_args(rng):
    g = rng.choice(GLOBALS)
    other = rng.choice([x for x in GLOBALS if x != g])
    test = rng.choice([f"if ({g} != NULL) {{"] * 3 + [f"if (({g}) != NULL) {{", f"if ({g} != 0) {{"] + ([f"if ({g} == 0) {{"] if rng.random() < .15 else []))
    inner = []
    for _ in range(rng.randint(1, 4)):
        inner.append(rng.choice([f"M2C_FIELD({g}, s32 *, 0x10) = (s32) ((M2C_FIELD({g}, s32 *, 0x10) & ~0xFF) | 1);", f"*(s32 *)((char *){g} + 0x60) |= mode;",
                                 f"f({g});", f"{rng.choice(CALLEES)}(&{other}, {g});", f"*out = {g};", f"*out = {g} + 1;", f"*(s32 *)((char *){g} + 4) = 2;", f"f({g}, mode);", f"k();" if rng.random() < .2 else f"f({g});", f"{g} = NULL;" if rng.random() < .3 else f"*out = {g};", f"switch (*(u16 *)((char *){g} + 0x78)) {{ case 3: *out = 1; break; }}",
                                 f"h(&{g});", "x = 1;"]))
    pre = rng.choice(["", "", f"    {g} = NULL;\n", f"    g(&{other});\n", f"    if (mode) {{\n        {g} = {other};\n    }}\n"])
    post = rng.choice(["", f"    h(&{other}, {g});\n", f"    k();\n    h({g});\n"])
    decls = rng.choice(["", "", "", "    void *tmp;\n    s32 x;\n", f"    void *{g};\n"] if rng.random() < .5 else [""])
    body = "\n".join("        " + s for s in inner)
    src = f"extern void *{g};\nvoid f(void *a, s32 *out, s32 mode) {{\n{decls}{pre}    {test}\n{body}\n    }}\n{post}}}\n"
    if rng.random() < .1:
        src = src.replace("    if", "    if (mode)\n    if", 1)
    return [mutate(rng, src, [("NULL", "0"), ("0x10", "16"), ("void", "int"), (g, other)], rounds=(0, 0, 0, 0, 0, 1)), rng.choice(["f"] * 19 + ["z"])]


LINKED_ASM = """lui $v1, %hi(pool)
lw $v1, %lo(pool)($v1)
lw $v0, 0x18($v1)
sw $v0, ($a0)
jr $ra
sw $a0, 0x18($v1)
"""
TRANSFER_ASM = """
addiu $sp, $sp, -32
sw $s1, 20($sp)
move $s1, $a0
sw $ra, 24($sp)
sw $s0, 16($sp)
lw $s0, 12($s1)
beqz $s0, .Lexit
nop
.Lloop:
jal unlink
move $a0, $s0
move $a0, $s0
jal link
addiu $a1, $s1, 4
lw $s0, 12($s1)
bnez $s0, .Lloop
nop
.Lexit:
lw $ra, 24($sp)
lw $s1, 20($sp)
lw $s0, 16($sp)
jr $ra
addiu $sp, $sp, 32
"""
ASM_EDITS = [("0x18", "24"), ("0x18", "0x1C"), ("sw $v0, ($a0)", "sw $v0, 0($a0)"), ("sw $v0, ($a0)", "sw $v0, 0x0($a0)"), ("$v1", "$v0"), ("jr $ra", "jr $t0"),
             ("12", "0xC"), ("12", "16"), ("move $a0, $s0", "move $a0, $v0"), ("addiu $a1, $s1, 4", "addiu $a1, $s1, 0x8"), ("nop", "sll $zero, $zero, 0"),
             ("glabel f\n", ""), (".Lexit", ".Lloop"), ("pool", "other"), ("%hi", "%lo"), ("-32", "-0x20"), ("addu $a0, $s0, $zero", "move $a0, $s0"), ("sw ", "sh ")]


def linked_asm(rng):
    asm = LINKED_ASM
    if rng.random() < .3:
        asm = "glabel f\n" + asm + "endlabel f\n"
    if rng.random() < .1:
        asm = asm.replace("\n", " /* x */\n")
    return mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 0, 0, 1))


def transfer_asm(rng):
    asm = TRANSFER_ASM
    if rng.random() < .15:
        asm = asm.replace("move $a0, $s0", "addu $a0, $s0, $zero", 1)
    return mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 0, 0, 1))


def linked_args(rng):
    asm = linked_asm(rng)
    arg, ptr = rng.choice(["node"] * 5 + ["item", "pool"]), rng.choice(["pool"] * 9 + ["other"])
    off = rng.choice(["24", "0x18"] * 4 + ["20"])
    sig = rng.choice([f"void f(M2C_UNK *{arg})"] * 4 + [f"void f(M2C_UNK * {arg})", f"void f(void *{arg})"])
    if rng.random() < .5:
        body = f"M2C_FIELD({ptr}, M2C_UNK **, {off}) = {arg}; *{arg} = M2C_FIELD({ptr}, M2C_UNK **, {off});"
    else:
        body = f"*{arg} = M2C_FIELD({ptr}, M2C_UNK **, {off}); M2C_FIELD({ptr}, M2C_UNK **, {off}) = {arg};"
    if rng.random() < .5:
        body = body.replace("; ", ";\n    ")
    src = f"extern void *{ptr};\n{sig} {{\n    {body}\n}}\n"
    header = rng.choice(["", "", "", "int __repair_link_base;"])
    return [src, "f" if rng.random() < .95 else "g", asm, header]


def transfer_args(rng):
    asm = transfer_asm(rng)
    a = rng.choice(["lists", "arg0"])
    head = rng.choice(["0xC", "12"] * 4 + ["0x10"])
    dest = rng.choice(["4"] * 6 + ["8"])
    un, li = rng.choice(["unlink"] * 9 + ["f2"]), rng.choice(["link"] * 9 + ["f3"])
    sig = rng.choice([f"void f(void *{a})"] * 4 + [f"void f(void * {a})", f"void f(int {a})"])
    body = f"if (M2C_FIELD({a}, s32 *, {head}) != 0) {{ do {{ {un}(M2C_FIELD({a}, s32 *, {head})); {li}(M2C_FIELD({a}, s32 *, {head}), {a} + {dest}); }} while (M2C_FIELD({a}, s32 *, {head}) != 0); }}"
    if rng.random() < .5:
        body = body.replace("; ", ";\n        ").replace("{ ", "{\n    ")
    src = f"{sig} {{\n    {body}\n}}\n"
    header = rng.choice(["", "", "", "int __repair_transfer_node;"])
    return [src, "f" if rng.random() < .95 else "g", asm, header]


def apply_args(rng):
    return [rng.choice([linked_asm, transfer_asm])(rng)]


def scoped_args(rng):
    sym, local = rng.sample(["state", "gptr", "pool"], 2)[0], rng.choice(["local", "p", "cursor"])
    off = rng.choice(["8", "0x8", "16"])
    cast = rng.choice(["s32", "u32", "int"])
    extern = rng.choice([f"extern void *{sym};"] * 8 + [f"extern int {sym};", ""])
    decl = rng.choice([f"    void *{local};\n"] * 8 + [""])
    mid = rng.choice(["    consume(field);\n"] * 4 + [f"    consume({local});\n", f"    if (enabled)\n        consume(field);\n", "    goto done;\n"])
    first = rng.choice([f"    field = (*({cast} *)((char *)({sym}) + {off}));\n"] * 6 + [f"    if (enabled)\n    field = (*({cast} *)((char *)({sym}) + {off}));\n"])
    src = f"{extern}\nvoid f(int enabled) {{\n{decl}    int field;\n{first}{mid}    {local} = {sym};\n    consume({local});\n}}\n"
    a, b = rng.sample(["$a1", "$v1", "$a2"], 2)
    reg = lambda r: r
    n = str(int(off, 0)) if rng.random() < .9 else "12"
    rows = [(" ", f"lui {a}, %hi({sym})", f"lui {b}, %hi({sym})"), (" ", f"lw {a}, %lo({sym})({a})", f"lw {b}, %lo({sym})({b})")]
    if rng.random() < .9:
        rows.append(("<", "addiu $a0, $zero, 4", ""))
    rows.append((" ", f"lw $v1, {n}({a})", f"lw $v1, {n}({b})"))
    if rng.random() < .2:
        rows.insert(rng.randrange(len(rows)), (" ", "nop", "nop"))
    if rng.random() < .15:
        rows = rows[:2] + rows[-1:]
    if rng.random() < .1:
        rows[0] = (" ", rows[0][1], rows[0][1])
    if rng.random() < .1:
        rows = [(t, x.replace("%lo", "%hi"), y) for t, x, y in rows]
    return [src, "f" if rng.random() < .95 else "g", rows]


TABLE_SOURCE = """extern s32 table;
void f(int which, int row, int column) {
    s32 *entry;
    s32 previous;
    switch (which) {
    case 1:
        entry = &table;
        use(*entry);
        break;
    case 2:
        if (column) {
            previous = row;
            entry = &table;
            entry += row;
            entry += column;
            previous = column;
            if ((*entry) == previous) {
                done();
            }
        }
        break;
    }
}"""
TABLE_EDITS = [("done();", "done(entry);"), ("previous = row;", "if (row)"), ("switch (which)", "while (row) switch (which)"), ("            previous = row;\n", ""),
               ("table", "tbl"), ("s32 *entry;", "s32 entry;"), ("(*entry) ==", "(*entry) !="), ("entry += row;", "entry += column;"), ("&table", "table"),
               ("#define x 1\n", ""), ("extern", "static")]


def table_args(rng):
    src = mutate(rng, TABLE_SOURCE, TABLE_EDITS, rounds=(0, 0, 0, 1, 2))
    if rng.random() < .1:
        src = "#define entry other\n" + src
    a, b = rng.sample(["$a0", "$a1", "$v0", "$t0"], 2)
    sym = rng.choice(["table", "table", "tbl"])
    rows = [("r", f"lui {a}, %hi({sym})", f"lui {b}, %hi({sym})"), ("r", f"addiu {a}, {a}, %lo({sym})", f"addiu {b}, {b}, %lo({sym})")]
    if rng.random() < .15:
        rows = rows[:1]
    if rng.random() < .1:
        rows.insert(0, (" ", "nop", "nop"))
    header = rng.choice(["", "", "", "#define entry x\n", "int __repair_table_compare;"])
    return [src, "f" if rng.random() < .95 else "g", rows, header]


FUNCTIONS = {
    "global_pointer_local_repairs.variants": variants_args,
    "global_pointer_local_repairs.rewrite_linked_insert": linked_args,
    "global_pointer_local_repairs.rewrite_list_transfer": transfer_args,
    "global_pointer_local_repairs.linked_insert_applies": apply_args,
    "global_pointer_local_repairs.list_transfer_applies": apply_args,
    "global_pointer_local_repairs.scoped_field_reads": lambda rng: scoped_args(rng),
    "global_pointer_local_repairs.measured_table_compare_pointer": table_args,
}
