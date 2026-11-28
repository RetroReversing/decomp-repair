"""Generators for target_stack_triple_record (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_8000B000", "voice"]


def _unicode_dec(n):
    return "".join("٠١٢٣٤٥٦٧٨٩"[int(d)] for d in str(n))


def _fmt_off(rng, n):
    r = rng.random()
    if r < 0.45:
        return f"0x{n:X}"
    if r < 0.85:
        return str(n)
    return _unicode_dec(n)


def _asm(rng, bases, mode):
    lines = []
    for base in bases:
        off0 = _fmt_off(rng, base)
        off2 = _fmt_off(rng, base + 2)
        off4 = _fmt_off(rng, base + 4)
        lines.append(f"    sh   $t0, /* é */ {off0}($sp)")
        if mode != "missing_store":
            lines.append(f"    sh   $t1, {off2}($sp)")
        lines.append(f"    sb   $zero, {off4}($sp)")
        lines.append(f"    addiu $a1, $sp, {off0}")
        if mode != "no_jal":
            lines.append("    jal  voice_init")
        lines.append("    nop")
    if mode == "dup_base":
        lines.append("    addiu $a1, $sp, 0x10")
        lines.append("    jal  voice_init")
    if mode == "octal_off":
        bad = rng.choice(["010", "0٢", "٠٢"])
        lines.append(f"    sh   $t0, {bad}($sp)")
    if mode == "octal_addr":
        lines.append("    addiu $a1, $sp, 010")
    if mode == "huge_off":
        lines.append("    sh   $t0, 99999999999999999999999999999999999999999($sp)")
        lines.append("    addiu $a1, $sp, 0x123456789abcdef0123456789abcdef0123")
    if mode == "too_many_digits":
        lines.append("    sh   $t0, " + ("9" * 4305) + "($sp)")
    return "\n".join(lines)


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20), ""
    if rng.random() < 0.14:
        bases = [0x10, 0x20, 0x30, 0x40, 0x50]
        decls = []
        uses = []
        for b in bases:
            n0, n2, n4 = f"sp{b:X}", f"sp{b + 2:X}", f"sp{b + 4:X}"
            decls.append(f"    s16 {n0};\n    s16 {n2};\n    s8 {n4};")
            uses.append(
                f"    {n0} = 1;\n    {n2} = 2;\n    {n4} = 0;\n    voice_init(arg, &{n0});"
            )
        src = (
            "/* é */\n"
            f"void {name}(int arg) {{\n"
            + "\n".join(decls)
            + "\n"
            + "\n".join(uses)
            + "\n}\n"
        )
        return src, _asm(rng, bases, "ok")

    base = rng.choice([0x10, 0x14, 0x18, 0x20, 8, 18, 132])
    n0, n2, n4 = f"sp{base:X}", f"sp{base + 2:X}", f"sp{base + 4:X}"
    mode = rng.choice(["ok"] * 8 + [
        "missing_store", "no_jal", "dup_base", "octal_off", "octal_addr",
        "huge_off", "too_many_digits", "volatile_body", "dup_decl", "missing_decl",
        "unclosed", "diff_scopes", "ref_outside_scope", "two_addr", "addr_second",
        "read_first", "nonzero_third", "no_third_write", "existing_triple",
    ])
    if mode == "diff_scopes":
        body = (
            f"    s16 {n0};\n"
            f"    {{\n        s16 {n2};\n        s8 {n4};\n"
            f"        {n0} = 1;\n        {n2} = 2;\n        {n4} = 0;\n        voice_init(arg, &{n0});\n    }}\n"
        )
    elif mode == "ref_outside_scope":
        body = (
            f"    if (arg) {{\n        s16 {n0};\n        s16 {n2};\n        s8 {n4};\n"
            f"        {n0} = 1;\n        {n2} = 2;\n        {n4} = 0;\n        voice_init(arg, &{n0});\n    }}\n"
            f"    use({n0});\n"
        )
    else:
        d_extra = f"    s16 {n0};\n" if mode == "dup_decl" else ""
        d_n4 = "" if mode == "missing_decl" else f"    s8 {n4};\n"
        vol = "    volatile s16 v = 0;\n" if mode == "volatile_body" else ""
        triple = "    int __repair_triple = 0;\n" if mode == "existing_triple" else ""
        addr2 = f"    use(&{n0}, &{n2});\n" if mode == "addr_second" else ""
        two_a = f"    voice_init(arg, &{n0});\n" if mode == "two_addr" else ""
        read1 = f"    use({n0});\n" if mode == "read_first" else ""
        w3 = (
            ""
            if mode == "no_third_write"
            else (f"    {n4} = 1;\n" if mode == "nonzero_third" else f"    {n4} = 0;\n")
        )
        body = (
            f"    s16 {n0};\n{d_extra}    s16 {n2};\n{d_n4}{vol}{triple}"
            f"    {n0} = 1;\n    {n2} = 2;\n{w3}"
            f"    voice_init(arg, &{n0});\n{two_a}{addr2}{read1}"
        )
    end = "" if mode == "unclosed" else "}\n"
    src = f"/* é */\nvoid {name}(int arg) {{\n{body}{end}"
    return src, _asm(rng, [base], mode)


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    src, asm = source(rng, fn)
    if rng.random() < 0.08:
        asm = None
    elif rng.random() < 0.06:
        asm = ""
    a = [src, name, asm]
    if rng.random() < 0.7:
        hdr = rng.choice([
            "", "", "", "", "",
            "/* é */",
            None,
            "int x = __LINE__;",
            "int x = __COUNTER__;",
            "#define s16 int",
            "#undef first",
            "#define sp10 x",
            "typedef volatile s16 vs16;",
            "int __repair_triple;",
        ])
        a.append(hdr)
    return a


FUNCTIONS = {"target_stack_triple_record.variants": args}
