"""Generators for word_low_byte_read (tests/module_diff.py)."""
from . import common

NAMES = ["f", "update_label", "func_80010000"]


def source(rng, name):
    if rng.random() < 0.05:
        return common.c_text(rng, 18)
    decl_ty = rng.choice(["s32", "u32", "int", "u8"])
    dims = rng.choice(["[]", "[16]", "[4][4]", "[N]"])
    decls = f"extern {decl_ty} words{dims};\nextern u32 table[8];\n"
    kind, off = rng.choice([("u8", "3"), ("u8", "0x3"), ("s8", "3"), ("s8", "0x3"),
                            ("u16", "2"), ("u16", "0x2"), ("s16", "2"), ("s16", "0x2"),
                            ("u8", "0"), ("u8", "1")])
    idx = rng.choice(["i", "i + 1", "i +\n        /* é */ 1", "p->slot"])
    arr_name = rng.choice(["words", "words", "table", "other"])
    inner = f"&{arr_name}[{idx}]"
    if rng.random() < 0.3:
        inner = f"({inner})"
    if rng.random() < 0.25:
        inner = f"( /* comment */ {inner} )"
    if rng.random() < 0.12:
        inner = f"(&words[0]) + (0)"
    second = ""
    if rng.random() < 0.35:
        second = "\n    *q = M2C_FIELD(&table[j], u16 *, 0x2);"
    unclosed = "\n    *q = M2C_FIELD(&words[i], u8 *, 3;" if rng.random() < 0.05 else ""
    return (f"{decls}void {name}(u8 *p, u16 *q, s32 i, s32 j) {{\n"
            f"    /* é */\n"
            f"    *p = M2C_FIELD({inner}, {kind} *, {off});{second}{unclosed}\n}}\n")


def asm_text(rng):
    choice = rng.random()
    if choice < 0.08:
        return None
    if choice < 0.15:
        return ""
    if choice < 0.25:
        return "lbu $v0, 0x0($v0)\nlh $v1, 1($a0)\n"
    lines = []
    for insn, off in [("lbu", "0x3"), ("lbu", "3"), ("lb", "0x3"), ("lhu", "2"), ("lhu", "0x2"), ("lh", "0x2")]:
        if rng.random() < 0.5:
            lines.append(f"{insn} $v0, {off}($s0)")
    return "\n".join(lines) + "\n" if lines else "lbu $v0, 3($v0)\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "absent"
    a = [source(rng, fn), name, asm_text(rng)]
    if rng.random() < 0.7:
        a.append(rng.choice(["mips", "mips", "mips", "mipsel", "ppc", None]))
    return a


FUNCTIONS = {"word_low_byte_read.variants": args}
