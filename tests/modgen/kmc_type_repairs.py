"""Generators for kmc_type_repairs (tests/module_diff.py): KMC instruction-diff rows and the sources they point at."""
from .common import mutate


def row(rng, kind):
    """One (marker, target, candidate) row; `kind` picks a family's changed instruction."""
    m = rng.choice(["|", "r", "i", ">"])
    if kind == "mov":
        return [m, "mov.s $f12, $f14", "cvt.d.s $f12, $f14"]
    if kind == "saved":
        reg = rng.choice(["$s0", "$s1", "$s7", "$t0"])
        return [m, f"subu $a1, {reg}, $a1", rng.choice(["subu $a1, $a0, $a1", "subu $a1, $a2, $a1", "subu $a1, $a0, $a1"])]
    if kind == "jal":
        return [" ", f"jal {rng.choice(['probe', 'other'])}", f"jal {rng.choice(['probe', 'other'])}"]
    return [rng.choice([" ", m]), rng.choice(["nop", "addu $v0, $v0, $a0", "lw $v0, 0($a0)", "sw $v1, 4($sp)"]), rng.choice(["nop", "addu $v0, $a0, $v0"])]


def rows(rng):
    out = [row(rng, rng.choice(["x", "x", "mov", "saved", "jal"])) for _ in range(rng.randint(0, 3))]
    if rng.random() < .4:
        out.append(row(rng, "mov"))
        out.append(row(rng, "jal"))
    if rng.random() < .4:
        reg = rng.choice(["$v0", "$v1", "$t0"])
        test_reg = rng.choice(["$a0", "$v1"])
        first = [rng.choice(["|", "r"]), rng.choice([f"beqz {test_reg}, 0x20", f"bnezl {test_reg}, 0x20", f"bne {test_reg}, $zero, 8", "b 0x8"]),
                 f"sltu {reg}, $zero, {test_reg}"]
        inc = rng.choice(["1", "0x1", "2"])
        add = rng.choice([f"addu {reg}, {reg}, {reg}", f"addu {reg}, {reg}, {test_reg}"])
        second = [" ", f"addiu {reg}, {reg}, {inc}", add]
        out += [first, second]
    return out


def counter_rows(rng):
    reg = rng.choice(["$v0", "$v1", "$t0"])
    test_reg = rng.choice(["$a0", "$v1"])
    first = [rng.choice(["|", "r"]), rng.choice([f"beqz {test_reg}, 0x20", f"bnezl {test_reg}, 0x20", f"bne {test_reg}, $zero, 8", "b 0x8"]),
             f"sltu {reg}, $zero, {test_reg}"]
    inc = rng.choice(["1", "1", "0x1", "2"])
    add = rng.choice([f"addu {reg}, {reg}, {reg}", f"addu {reg}, {reg}, {test_reg}", f"addu {reg}, {reg}, {reg}"])
    return [first, [" ", f"addiu {reg}, {reg}, {inc}", add]]


def case(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    kind = rng.choice(["counter", "float", "widen", "staged", "random"])
    extra = rows(rng) if rng.random() < .5 else []
    if kind == "counter":
        n = rng.choice(["n", "i"])
        masks = " ".join(f"use(({n} & {rng.choice(['0xff', '255', '0xFF', '0x7f'])}));" for _ in range(rng.randint(1, 3)))
        src = f"void {name}(s32 y) {{ s32 {n}; {n} = {rng.choice(['0', '1'])}; {n}++; {masks} use(y); }}\n"
        if rng.random() < .3:
            src = src.replace("; use(y)", "; use(y, n)")
        return src, name, "", (extra if rng.random() < .3 else []) + (counter_rows(rng) if rng.random() < .95 else [])
    if kind == "float":
        ent = rng.choice(["a", "e"])
        pre = rng.choice(["f32 probe();\n", "float probe();\n", "f32 probe();\n", "f32 probe( );\n", ""])
        sig = rng.choice([f"f32 {name}(s32 {ent}, f32 b)", f"void {name}(int {ent}, float b)", f"void {name}(s32 {ent}, f32 b, int z)"])
        calls = rng.choice([f"probe({ent}) + probe(b)", f"probe(b) + probe({ent}) + probe(b)", f"probe({ent})", f"probe(b) + probe({ent}) + probe(c)"])
        src = f"{pre}{sig} {{ return {calls}; }}\n"
        rr = [[rng.choice(["|", "r"]), "mov.s $f12, $f14", "cvt.d.s $f12, $f14"], [" ", rng.choice(["jal probe", "jal probe", "jal other"]), "jal probe"]]
        if rng.random() < .5:
            rr.reverse()
        return src, name, rng.choice(["", "", "", "extern int q;\n", "f32 probe();\n"]), extra + rr
    if kind == "widen":
        t = rng.choice(["s16", "s8"])
        v = rng.choice([5, 7, 40000, 0, 8, 100, 200, 0x10, 127])
        init = rng.choice([f" = {v}"] * 6 + ["", " = 08", f" = -{v}"])
        asg = rng.choice([f"x = {v};", "x = y;", "x += 1;", "x = 3; x = 0x10;", "x++;", "p = &x;"])
        src = f"void {name}(s32 y, s32 *p) {{ {t} x{init}; {asg} use(x - y, x); }}\n"
        saved = [rng.choice(["|", "r"]), f"subu $a1, {rng.choice(['$s0', '$s3'])}, $a1", "subu $a1, $a0, $a1"]
        return src, name, rng.choice(["", "", "", "#define x 3\n", "#define use(a, b) f(a)\n"]), extra + [saved]
    if kind == "staged":
        decl_order = rng.choice([0, 0, 1])
        off_decl = "s32 off = *(u16 *)(base + 2);"
        tmp = rng.choice(["tmp", "t"])
        tail = rng.choice([f"{tmp} = 1;", f"{tmp} = 1 + {tmp};", f"if (y) {{ {tmp} = 2; }}", f"{tmp} = 4; use(p, {tmp});"])
        top = f"u8 *p; s32 {tmp}; {off_decl}" if decl_order == 0 else f"{off_decl} s32 {tmp}; u8 *p;"
        wid = rng.choice(["", "s16 x = 5; ", "s16 x; x = 7; "])
        src = f"void {name}(u8 *base, s32 y) {{ {wid}{top} do {{ p = base + (off << 3); }} while (0); {tail} use(p, y); {'use(x - y, x);' if wid else ''} }}\n"
        saved = [rng.choice(["|", "r"]), f"subu $a1, {rng.choice(['$s0', '$s3'])}, $a1", "subu $a1, $a0, $a1"]
        src = src.replace("s16 x", "s16 x")
        return src, name, rng.choice(["", "", "", f"#define {tmp} 3\n", "#define y 1\n"]), extra + [saved]
    src = rng.choice([f"void {name}(void) {{ s16 x; x = 1; volatile int z; }}\n", f"f32 {name}(int a, float b) {{ return b; }}\n"])
    return src, name, "", extra


def args(rng):
    src, name, header, rr = case(rng)
    src = mutate(rng, src, [("s32 off", "s32 off, q"), ("(off << 3)", "(off << 2)"), ("do {", "do {"), ("probe(", "probe ("), ("u16", "u8"),
                            ("0xff", "0xfe"), ("n++", "n += 1"), ("n = ", "n = 3 + ")])
    return [src, name, header, rr]


def staged(rng):
    src, name, header, _ = case(rng)
    return [src, name, header]


def rows_only(rng):
    return [rows(rng)]


FUNCTIONS = {
    "kmc_type_repairs.variants": args,
    "kmc_type_repairs.staged_address_order": staged,
    "kmc_type_repairs.counter_gap": rows_only,
    "kmc_type_repairs.saved_for_argument": rows_only,
}
