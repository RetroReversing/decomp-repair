"""Generators for draft_call_recovery (tests/module_diff.py): the cases of the sibling modules it dispatches to (the IDO and KMC
draft repairs, their own generators), plus labelled direct and indirect calls and the forwarded `memcpy` copy of
tests/test_draft_call_recovery.py. `resolve` is a symbol table and a flag (WRAPPERS: `table.get`)."""
from decomprepair import draft_call_recovery as module

from . import common
from . import (heap_span_drafts, ido_buffer_drafts, ido_cursor_drafts, ido_indirect_event, ido_mapped_poll, ido_matrix_copy, ido_packed_stack_word,
               ido_stack_iterators, ido_strided_cursor, ido_switch_reply, ido_typed_loops, kmc_buffer_drafts, kmc_cartridge_io)

IDO = [ido_buffer_drafts.args, ido_cursor_drafts.args, ido_indirect_event.rewrite, ido_mapped_poll.case, ido_matrix_copy.rewrite, ido_packed_stack_word.rewrite,
       ido_stack_iterators.case, ido_strided_cursor.args, ido_switch_reply.case, ido_typed_loops.args]
KMC = [heap_span_drafts.rewrite_args, kmc_buffer_drafts.make, kmc_cartridge_io.case]


def annotated(rows, start=0x80000000):
    return "\n".join(f"/* {i*4:06X} {start + i*4:08X} 00000000 */ {op}" for i, op in enumerate(rows))


def listing(rng, rows, words):
    return "\n".join(f"/* {i*4:06X} {0x80000000 + i*4:08X} {words[i]:08X} */ {op}" for i, op in enumerate(rows))


def rename_case(rng):
    """Direct `jal .L...` calls and `lui/lw/jalr` pointer slots, with the words that prove them (and some that do not)."""
    rows, words, src_lines, decls = [], [], [], []
    labels = []
    for _ in range(rng.randint(1, 3)):
        target = rng.choice([0x80001000, 0x80002000, 0x80000004, 0x80002FF0, 0x80003000])
        labels.append(target)
        if rng.random() < .5:
            word = 0x0C000000 | ((target & 0x0FFFFFFF) >> 2)
            if rng.random() < .15:
                word ^= rng.choice([0x08000000, 1, 0x100])
            rows += [f"jal .L{target:08X}", "nop"]
            words += [word, 0]
            decls.append(f"M2C_UNK .L{target:08X}(int); /* extern */")
            src_lines.append(f"    .L{target:08X}(value);")
        else:
            reg = rng.choice(["$t9", "$t9", "$t0"])
            hi = 0x3C000000 | (25 << 16) | (((target + 0x8000) >> 16) & 0xFFFF)
            lo = 0x8C000000 | (25 << 21) | (25 << 16) | (target & 0xFFFF)
            if rng.random() < .15:
                lo = (lo & ~0xFFFF) | ((lo + 4) & 0xFFFF)
            rows += [f"lui {reg}, %hi(.L{target:08X})", f"lw {reg}, %lo(.L{target:08X})({reg})"]
            words += [hi, lo]
            for _ in range(rng.randint(0, 2)):
                rows.append(rng.choice(["addiu $sp, $sp, -24", "ori $a0, $a0, 3", "addiu $t9, $sp, -24", "sw $a1, 4($sp)", "lui $a2, 1"]))
                words.append(0)
            rows += [f"jalr {reg}", "nop"]
            words += [0x0320F809 if rng.random() < .85 else 0x0300F809, 0]
            decls.append(f"extern M2C_UNK (*.L{target:08X})(s32 *);")
            src_lines.append(f"    .L{target:08X}(arg);")
    asm = listing(rng, rows, words)
    if rng.random() < .1:
        asm += f"\n.L{rng.choice(labels):08X}:\n"
    if rng.random() < .05:
        asm = "\n".join(r.split("*/ ")[-1] for r in asm.splitlines())
    src = "\n".join(decls) + "\nvoid f(s32 *arg, int value) {\n" + "\n".join(src_lines) + "\n}\n"
    src = common.mutate(rng, src, [("M2C_UNK .L", "int .L"), ("(int); /* extern */", "(int);"), ("extern", "static"), ("void f", "int g")], rounds=(0, 0, 0, 1))
    header = rng.choice(["", "", "", f"int func_{rng.choice(labels):08X}(int);", "extern int x;"])
    return [src, rng.choice(["f"] * 25 + ["g"]), asm, header]


COPY = """addiu $sp, $sp, -32
sw $s1, 20($sp)
move $s1, $a0
sw $s0, 16($sp)
sw $ra, 24($sp)
jal memcpy
move $s0, $a2
addu $v0, $s1, $s0
lw $ra, 24($sp)
lw $s1, 20($sp)
lw $s0, 16($sp)
jr $ra
addiu $sp, $sp, 32"""
COPY_SRC = """{decl}s32 f(s32 {base}, s32 {size}) {{
    memcpy();
    return {base} + {size};
}}
"""


def memcpy_case(rng):
    asm = annotated(common.mutate(rng, COPY, [("$s0, $a2", "$s0, $a1"), ("addu $v0", "subu $v0"), ("move $s1, $a0", "addu $s1, $a0, $zero"), ("-32", "-40"), ("20($sp)", "16($sp)"), ("$s1", "$s2"), ("move $s0, $a2", "addu $s0, $a2, $zero")], rounds=(0, 0, 0, 1, 1)).splitlines())
    base, size = rng.choice([("dest", "size"), ("a", "b"), ("dest", "dest"), ("arg1", "n")])
    decl = rng.choice(["M2C_UNK memcpy(); /* extern */\n", "M2C_UNK memcpy(); /* extern */\n", "s32 memcpy();\n", "", "void *memcpy(void *d, const void *s, size_t n);\n"])
    src = COPY_SRC.format(decl=decl, base=base, size=size)
    src = common.mutate(rng, src, [("return dest + size", "return size"), ("memcpy();\n    return", "memcpy();\n    memcpy();\n    return"), ("s32 f", "u32 f")], rounds=(0, 0, 0, 1))
    header = rng.choice(["", "", "void *memcpy(void *d, const void *s, size_t n);", "#define memcpy tiny_copy", "extern int arg1;", "void *memcpy(void *, const void *, u32);"])
    return [src, rng.choice(["f"] * 25 + ["g"]), asm if rng.random() < .96 else "", header]


def toolchain_case(rng):
    k = rng.random()
    tc = rng.choice(["ido-7.1", "ido-7.1", "gcc-2.7.2-kmc", "gcc-2.7.2-kmc", "gcc-2.7.2", ""])
    if k < .2:
        a = rename_case(rng)
    elif k < .35:
        a = memcpy_case(rng)
        tc = rng.choice([tc, "gcc-2.7.2-kmc", "gcc-2.7.2-kmc"])
    else:
        pool = KMC if (tc == "gcc-2.7.2-kmc") == (rng.random() < .93) else IDO
        a = pool[rng.randrange(len(pool))](rng)
    a = list(a)
    table, flag = (a[4], a[5]) if len(a) >= 6 and isinstance(a[4], dict) else ({}, rng.random() < .5)
    return [a[0], a[1], a[2], a[3], tc, table, flag]


def stack_case(rng):
    return list(rng.choice([ido_switch_reply.case, ido_stack_iterators.case])(rng))[:4]


def py_variants(source, name, asm, header, toolchain, table, flag):
    return module.variants(source, name, asm, header, toolchain, resolve=table.get if flag else None)


def py_baseline(source, name, asm, header, toolchain, table, flag):
    return module.baseline_variants(source, name, asm, header, toolchain, resolve=table.get if flag else None)


FUNCTIONS = {"draft_call_recovery.variants": toolchain_case, "draft_call_recovery.baseline_variants": toolchain_case,
             "draft_call_recovery.stack_variants": stack_case, "draft_call_recovery.rename_local_calls": rename_case}
WRAPPERS = {"draft_call_recovery.variants": py_variants, "draft_call_recovery.baseline_variants": py_baseline}
