"""Generators for measured_memory_order (tests/module_diff.py): one scenario per repair (comma-load order, call/reset order,
word snapshot before a publish or link clears, scan sentinel, staged field masks, empty loop before publish, preheader global
stores, indexed base before stride), each with random single mutations of the source, rows and header.
`resolve` is a name -> address table on the wire; the WRAPPER hands its `.get` to the Python's `resolve` argument."""
import random


def R(mark, a, b=None):
    return (mark, a, a if b is None else b)


def pair(rng):
    x, y, base = rng.choice([("fa", "fb", "obj"), ("t0", "t1", "p")])
    offa, offb = rng.choice([("4", "8"), ("0x4", "0x8"), ("8", "0")])
    ra, rb = rng.choice([("$f0", "$f2"), ("$f4", "$f4")])
    cmp = rng.choice(["&&", "||", ";"])
    lead = "if (a)" if cmp != ";" else ""
    src = (f"s32 f(void *{base}, s32 a) {{\n    f32 {x}, {y};\n    s32 r;\n    r = 0;\n"
           f"    {cmp if cmp == ';' else 'r = a ' + cmp} ({x} = M2C_FIELD({base}, f32 *, {offb}), {y} = M2C_FIELD({base}, f32 *, {offa}), {x} < {y});\n"
           f"    return r;\n}}\n")
    if rng.random() < .1:
        src = src.replace("f32 " + x + ", " + y, "s32 " + x + ", " + y)
    first = f"lwc1 {ra}, {offa}($v0)"
    second = f"lwc1 {rb}, {offb}($v0)"
    rows = [R(" ", "lui $v0, 1"), ("o", first, second), ("o", second, first), R(" ", "jr $ra")]
    return src, "f", rows, {}, ""


def reset_call(rng):
    callee = rng.choice(["foo", "bar_1"])
    var = rng.choice(["i", "cnt"])
    sreg = rng.choice(["$s0", "$s1", "$s7"])
    decl = f"    s32 {var};\n" if rng.random() > .1 else ""
    gap = rng.choice(["\n    ", " ", "\n    /* c */ " if rng.random() < .1 else "\n    "])
    src = f"void f(s32 a) {{\n{decl}    a = 1;\n    {var} = 0;{gap}{callee}(a, 2);\n    use({var});\n}}\n"
    if rng.random() < .15:
        src = src.replace("void f(s32 a) {", "void f(s32 a) {\n#define Q 1")
    x = "lw $a0, 4($sp)" if rng.random() > .1 else f"lw {sreg}, 4($sp)"
    rows = [("o", "", f"move {sreg}, $zero"), ("o", x, ""), R(" ", f"jal {callee}"), ("o", "", x), ("o", f"move {sreg}, $zero", "")]
    return src, "f", rows, {}, rng.choice(["", "", "#define Z 2"])


def publish(rng):
    fn = rng.choice(["alloc", "make"])
    g = rng.choice(["gp", "gTable"])
    off = rng.choice(["8", "0x8"])
    mask = rng.choice(["0x10", "16"])
    dest = rng.choice(["0", "4"]) if rng.random() < .3 else "0"
    src = (f"extern void *{g};\nvoid f(void) {{\n    void *p;\n    p = {fn}(4);\n    M2C_FIELD(&{g}, void **, {dest}) = p;\n"
           f"    M2C_FIELD(p, s32 *, {off}) = (s32) (M2C_FIELD(p, s32 *, {off}) | {mask});\n}}\n")
    mo = rng.choice([off, "8", "12"] if rng.random() < .1 else [off])
    pre = [R(" ", f"jal {fn}"), R(" ", "nop"), ("o", f"lw $a0, {mo}($v0)", ""), R(" ", f"lui $a1, %hi({g})"),
           R(" ", f"sw $v0, %lo({g})($a1)"), ("o", "", f"lw $a0, {mo}($v0)"), R(" ", f"ori $a0, $a0, {mask if rng.random() > .1 else '3'}")]
    tail = [R(" ", f"sw $a0, {mo}($v0)")]
    if rng.random() < .3:
        tail = [R(" ", "lw $ra, 20($sp)")] + tail
    rows = pre + tail
    if rng.random() < .07:
        rows[3] = R(" ", f"lui $a0, %hi({g})")
    table = {g: 100 - int(dest), "gp": 100, "gTable": 100}
    if rng.random() < .2:
        table = {g: 100 - int(dest) + 4}
    if rng.random() < .15:
        table = None
    return src, "f", rows, table, ""


def link(rng):
    node, lst = rng.choice([("n", "l"), ("node", "head")])
    w, h1, h2, lk, tl = rng.choice([("0", "4", "6", "8", "4"), ("0x0", "0x4", "0x6", "0x8", "0x4")])
    src = (f"void f(void *{node}, void *{lst}) {{\n    M2C_FIELD({node}, s32 *, {w}) = 0;\n    M2C_FIELD({node}, s16 *, {h1}) = 0;\n"
           f"    M2C_FIELD({node}, s16 *, {h2}) = 0;\n    M2C_FIELD({node}, void **, {lk}) = (void *) M2C_FIELD({lst}, void **, {tl});\n"
           f"    M2C_FIELD({lst}, void **, {tl}) = {node};\n}}\n")
    ro = rng.choice(["4", "4", "8"])
    rows = [R(" ", f"sw $zero, {w}($a0)"), ("o", f"lw $v1, {ro}($a1)", ""), R(" ", f"sh $zero, {h1}($a0)"), R(" ", f"sh $zero, {h2}($a0)"),
            ("o", "", f"lw $v1, {ro}($a1)"), R(" ", f"sw $v1, {lk}($a0)"), R(" ", "jr $ra"), R(" ", f"sw $a0, {tl}($a1)")]
    return src, "f", rows, {}, ""


def sentinel(rng):
    p = rng.choice(["p", "cur"])
    x = rng.choice(["x", "v"])
    off = rng.choice(["8", "0x8"])
    cond = rng.choice([f"{x}", f"M2C_FIELD({p}, s32 *, {off})"])
    body = f"        {x} = M2C_FIELD({p}, s32 *, {off});\n" if cond == x else "        step();\n"
    decl = f"    void *{p};\n    s32 {x};\n" if rng.random() > .1 else f"    s32 {x};\n"
    src = f"void f(void *a) {{\n{decl}    {p} = a;\n    do {{\n{body}    }} while ({cond} != -1);\n}}\n"
    rows = [("o", "", "move $s1, $s0"), R(" ", "addiu $t0, $zero, -1"), ("o", "move $s1, $s0", ""), R(" ", "nop"),
            R(" ", f"lw $v0, {off if rng.random() > .1 else '12'}($s1)"), R(" ", "bne $v0, $t0, 100")]
    if rng.random() < .06:
        rows[1] = R(" ", "addiu $s1, $zero, -1")
    return src, "f", rows, {}, rng.choice(["", "", "int __repair_scan_sentinel;"])


def masks(rng):
    off = rng.choice(["8", "0x8"])
    mask = rng.choice(["8", "0x8"])
    macro = rng.choice(["M2C_FIELD", "FIELD"])
    typ = "s32 *" if macro == "M2C_FIELD" else "s32"
    var = rng.choice(["v", "w"])
    decl_t = rng.choice(["s32"] * 9 + ["u32"])
    src = f"void f(void *p) {{\n    {decl_t} {var};\n    use(1);\n    {var} = {macro}(p, {typ}, {off}) & ~{mask};\n    use({var});\n}}\n"
    hdr = ("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr)+(offset)))\n"
           "#define FIELD(p, T, o) (*(T*)((u8*)(p)+(o)))\n")
    r = rng.random()
    if r < .1:
        hdr = hdr.replace("s8", "u8")
    elif r < .15:
        hdr += "#define FIELD 3\n"
    k = rng.choice(["9", "9", "0x9", "5"])
    rows = [("o", "", "move $a0, $zero"), R(" ", f"lw $v0, {off}($s0)"), ("o", "move $a0, $zero", ""),
            R(" ", f"addiu $v1, $zero, -{k}"), R(" ", "and $v0, $v0, $v1")]
    if rng.random() < .1:
        rows[4] = R(" ", "and $v0, $v1, $v0")
    return src, "f", rows, {}, hdr


def empty_loop(rng):
    b = rng.choice(["10", "0xa"])
    i0 = rng.choice([3, 3, 3, 5])
    fn = "alloc"
    g = "gp"
    src = (f"extern void *{g};\nvoid f(void) {{\n    s32 i;\n    void *p;\n    i = {i0 + 1};\n    do {{\n        i += 1;\n    }} while ((u32) (i & 0xFF) < {b}U);\n"
           f"    p = {fn}(4);\n    M2C_FIELD(&{g}, void **, 0) = p;\n    M2C_FIELD(p, s32 *, 8) = (s32) (M2C_FIELD(p, s32 *, 8) | 0x10);\n}}\n")
    rows = [("i", f"addiu $v1, $zero, {i0}", f"addiu $v1, $zero, {i0 + 1}"), R(" ", "addiu $v1, $v1, 1"), R(" ", "andi $v0, $v1, 0xff"),
            R(" ", f"sltiu $v0, $v0, {b}"), R(" ", "bnez $v0, 100"), R(" ", "addiu $v1, $v1, 1"), R(" ", "nop"), R(" ", f"jal {fn}"),
            R(" ", "nop"), ("o", "lw $a0, 8($v0)", ""), R(" ", f"lui $a1, %hi({g})"), R(" ", f"sw $v0, %lo({g})($a1)"), ("o", "", "lw $a0, 8($v0)"),
            R(" ", "ori $a0, $a0, 0x10"), R(" ", "sw $a0, 8($v0)")]
    if rng.random() < .08:
        rows[4] = R(" ", "beqz $v0, 100")
    return src, "f", rows, {"gp": 100}, ""


def preheader(rng):
    clr, ptr, addr = rng.choice([("clr", "ptr", "addr"), ("gA", "gB", "gC")])
    cur, cnt = rng.choice([("cur", "cnt"), ("q", "k")])
    src = (f"extern s32 {clr};\nextern s32 *{ptr};\nextern s32 *{addr};\nvoid f(void) {{\n    s32 *{cur};\n    s32 {cnt};\n    go();\n"
           f"    {ptr} = &{addr};\n    {cur} = &{addr};\n    {cnt} = 0;\n    {clr} = 0;\n    do {{\n        {cnt} += 1;\n    }} while ({cnt} < 3);\n}}\n")
    areg = rng.choice(["$a0", "$a1"])
    rows = [("o", f"lui $at, %hi({clr})", f"lui $at, %hi({ptr})"), ("o", f"sw $zero, %lo({clr})($at)", f"sw {areg}, %lo({ptr})($at)"),
            ("o", f"lui $at, %hi({ptr})", f"lui $at, %hi({clr})"), ("o", f"sw {areg}, %lo({ptr})($at)", f"sw $zero, %lo({clr})($at)")]
    if rng.random() < .1:
        rows[0] = ("o", f"lui $at, %hi({ptr})", f"lui $at, %hi({ptr})")
    return src, "f", rows, {}, rng.choice(["", "", "int volatile q;"])


def indexed(rng):
    tab = rng.choice(["tab", "gTab"])
    st, cn, cu = rng.choice([("st", "cnt", "cur"), ("s", "c", "u")])
    sreg = rng.choice(["$s0", "$s3"])
    src = (f"extern void *{tab};\nvoid f(void) {{\n    s32 {st};\n    s32 {cn};\n    s32 *{cu};\nL1:\n    {st} = ({cn} & 0xFFFF) * 40;\n"
           f"    {cu} = {st} + M2C_FIELD({tab}, s32 *, 0);\n    use({cu});\n}}\n")
    rows = [("o", f"lui $v0, %hi({tab})", f"lui $a0, %hi({tab})"), ("o", f"lw $v0, %lo({tab})($v0)", f"lw $a0, %lo({tab})($a0)"),
            R(" ", f"andi $v1, {sreg}, 0xffff"), ("o", "", "sll $v0, $v1, 2"), ("r", "lw $a0, ($v0)", "lw $a0, ($a0)"),
            ("o", "sll $v0, $v1, 2", ""), R(" ", "addu $v0, $v0, $v1"), R(" ", "sll $s1, $v0, 3"), R(" ", "addu $v1, $s1, $a0")]
    if rng.random() < .1:
        rows[8] = R(" ", "addu $v1, $s2, $a0")
    return src, "f", rows, {}, rng.choice(["", "", f"#define {st} 1"])


SCENARIOS = [pair, reset_call, publish, link, sentinel, masks, empty_loop, preheader, indexed]
SWAPS = [("0x10", "0x11"), ("void *", "int "), ("= 0;", "= 1;"), ("s32 ", "u32 "), ("M2C_FIELD", "M2C_FELD"), ("do {", "while (1) {"),
         ("volatile", "int"), ("f32", "s32"), (" -1", " -2"), ("40", "41"), ("\n", "\n\n"), ("(", "((")]


def build(rng, scenario=None):
    src, name, rows, table, header = (scenario or rng.choice(SCENARIOS))(rng)
    if rng.random() < .25:
        old, new = rng.choice(SWAPS)
        src = src.replace(old, new, 1)
    if rng.random() < .12:
        i = rng.randrange(len(rows))
        m, a, b = rows[i]
        rows[i] = (m, a.replace("$", "$$", 1) if rng.random() < .5 else a + "x", b)
    if rng.random() < .05:
        name = "nope"
    return src, name, rows, table, header


def variants(rng):
    src, name, rows, table, header = build(rng)
    return [src, name, rows, table, header]


def staged(rng):
    src, name, rows, table, header = build(rng, masks if rng.random() < .85 else None)
    return [src, name, rows, header]


def python(source, name, rows, table, header):
    from decomprepair.measured_memory_order import variants as v
    return v(source, name, rows, resolve=None if table is None else table.get, header=header)


def python_masks(source, name, rows, header):
    from decomprepair.measured_memory_order import staged_field_masks as v
    return v(source, name, rows, header)


WRAPPERS = {"measured_memory_order.variants": python, "measured_memory_order.staged_field_masks": python_masks}
FUNCTIONS = {"measured_memory_order.variants": variants, "measured_memory_order.staged_field_masks": staged}
