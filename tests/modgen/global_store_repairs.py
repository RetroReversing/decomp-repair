"""Generators for global_store_repairs (tests/module_diff.py): scalar global address pairs, split mask stores, byte-global updates."""
NAME = "f"

TYPES = ["signed char", "int", "short", "u8", "s32", "unsigned short"]


def variants(rng):
    t = rng.choice(TYPES)
    parts = []
    if rng.random() < .8:
        g = rng.choice(["state", "g_val", "cnt"])
        ext_t = t if rng.random() < .85 else rng.choice(TYPES)
        ext = f"{'volatile ' if rng.random() < .05 else ''}{ext_t}"
        parts.append(f"extern {ext} {g};")
        args = rng.choice(["x, value", "value", "value, 3", "x, -2, value", "value, value", "x, y", "other(), value", "x,value", "", "x, 0x10"])
        stmt = f"value = {g}; {g} = call({args});"
        if rng.random() < .1:
            stmt = f"value = {g}; x = 1; {g} = call({args});"
        if rng.random() < .1:
            stmt = f"value = {g}; {g} = call({args}) ;"
        pre = rng.choice(["", "x = 2; ", "if (x) {} ", ""])
        tail = rng.choice(["return 0;", "return 0;", "return value;", "p = &value;"])
        parts.append(f"int call(int,int); int f(int x){{ {t} value; {pre}{stmt}{tail}}}")
    else:
        lhs = rng.choice(["*(int *)(p+244)", "*(s32 *)(p + 8)", "p->a->b", "*(int *)((u8 *)p + 0x10)", "*(unsigned int *)(p+4)", "*(int *)(p+++244)", "q->r", "*(u32 *)(p+1)"])
        again = lhs if rng.random() < .9 else lhs.replace("p", "q")
        if rng.random() < .15:
            again = again.replace(" ", "")
        m1, m2 = rng.choice(["0xFFEFFFFF", "0xFF", "0x0Fu", "0x7"]), rng.choice(["0xFFFF7FFF", "0xF0U", "3"])
        pre = rng.choice(["", "x = 1; ", "", "if (x) {} "])
        body = f"{lhs}=({again}&{m1})&{m2};" if rng.random() < .8 else f"{lhs} = ({again} & {m1}) & {m2};"
        vol = "volatile " if rng.random() < .05 else ""
        parts.append(f"void f(char *p){{ {pre}{body.replace('int *', vol + 'int *', 1) if vol else body} }}")
    src = " ".join(parts)
    if rng.random() < .3:
        src = src.replace("; ", ";\n")
    header = rng.choice(["", "", "extern int hdr;", "extern signed char state;"])
    return [src, NAME, header]


def scoped(rng):
    sym = rng.choice(["counter", "D_800B84B8", "cnt"])
    ty = rng.choice(["u8", "unsigned char", "unsigned  char", "s8", "int"])
    step = rng.choice(["1", "1", "0x10", "255", "3", "-1", "0"])
    op = rng.choice(["+", "-"])
    amount = rng.choice([f"{op}{step}" if op == "-" else step, step, "-" + step.lstrip("-"), "1", "-1", "0x10", "-0x10"])
    amount = amount.replace("--", "-")
    b, v = rng.choice([("$v0", "$v1"), ("$a0", "$a1"), ("$v0", "$v0")])
    off = rng.choice(["0", "0x0", ""])
    asm = (f"lui {b}, %hi({sym})\n/* c */ addiu {b}, {b}, %lo({sym})\nlbu {v}, {off}({b})\naddiu {v}, {v}, {amount}\nsb {v}, {off}({b})\n")
    if rng.random() < .1:
        asm = asm.replace("lbu", "lhu")
    if rng.random() < .1:
        asm = asm.replace("\n", "\r\n")
    if rng.random() < .1:
        asm = "  " + asm.replace("\n", "   \n  ")
    asm = ("nop\n" if rng.random() < .3 else "") + asm
    update = rng.choice([f"{sym} {op}= {step};", f"{sym}{op}={step};", f"{sym} {op}= 1;", f"{sym} {op}= 0x10;", f"{sym} += {step};"])
    decl = rng.choice([f"extern {ty} {sym};", f"extern {ty} {sym};", f"extern u8 {sym};", f"extern unsigned char {sym};", ""])
    shadow = rng.choice(["", "", "", f"int {sym};"])
    macro = rng.choice(["", "", "", "", f"#define {sym} other\n"])
    pre = rng.choice(["", "x = 1; ", "if (x) {} "])
    header = rng.choice(["", "", f"extern u8 {sym};"])
    src = f"{macro}{decl}\nvoid f(int x)\n{{ {shadow} {pre}{update} {update.replace('x','x')} }}"
    return [src, NAME, asm, header]


FUNCTIONS = {"global_store_repairs.variants": variants, "global_store_repairs.scoped_byte_updates": scoped}
