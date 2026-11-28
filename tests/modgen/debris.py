"""Generators for debris.clean (tests/module_diff.py): saved C holding each kind of permuter debris and repair scaffolding."""
from decomprepair import debris

from . import common


def piece(rng, k):
    n = rng.randint(1, 3)
    kind = rng.randrange(22)
    lit = rng.choice(["0x10", "0x1F", "8", "010", "0", "0xDA380003", "0x8000", "0xFFFF", "4294967296", "0x7FFFFFFF", "0x80000000"])
    ty = rng.choice(["unsigned short", "short", "u16", "s16", "u8", "unsigned char", "s8", "int", "u32", "unsigned"])
    var = rng.choice(["v", "flags", "arg0", "p"])
    if kind == 0:
        return f"    {rng.choice(['register ', 'register', ''])}D_80102ED4 = 0;"
    if kind == 1:
        return f"    (*(s32 *)((char *)(({ty}){var}) + 0xFC)) = 1;"
    if kind == 2:
        return f"    (*(s32 *)((({ty}){rng.choice(['char', 'short', 'u8', 'f32', 'void'])} *)(D_80109698) + 0x100)) = 2;"
    if kind == 3:
        return f"    x = ({ty}){lit}{rng.choice(['', 'u', 'U', ' '])};"
    if kind == 4:
        return f"    x = ({rng.choice(['unsigned short', 'short'])}){var} {rng.choice(['|', '&', '+', '<<', '==', '<=', '>', '<<=', '>>', '!='])} {rng.choice(['1', 'y', '0x20'])};"
    if kind == 5:
        return f"    x = (int){lit}{rng.choice(['', 'u', ')', '.5'])};"
    if kind == 6:
        return f"    q = (char *)({rng.choice(['b', 'a + 1', 'f(x)'])}); q += (s32)({rng.choice(['4', 'k'])});"
    if kind == 7:
        body = rng.choice(["v = g();", "if (g()) break;", "while (g()) { break; }", "s32 t = 1;", "int a;", "continue;", "struct S *p = 0;"])
        return f"    {rng.choice(['/*__repair_loop_weight*/', ''])}do {{\n    {body}}} while ({rng.choice(['0', '0', '1'])});"
    if kind == 8:
        lab = rng.choice(["__repair_rows", "__repair_rows", "other"])
        cond = rng.choice(["*p == 0xE", "0", "n < 3", " 0 "])
        body = rng.choice(["p += 3;\n        n += 1;", "if (x) break;", "for (;;) { break; }"])
        extra = rng.choice(["", "", "    goto __repair_rows;\n"])
        return f"    n = 1;\n    {lab}: {{\n        {body}\n    }}\nif ({cond}) goto {lab};\n{extra}"
    if kind == 9:
        t = rng.choice(["", "unsigned "])
        nm = rng.choice(["__repair_literal", "__repair_literal2"])
        decl = f"{t}int {nm};"
        again = rng.choice(["", f"    {nm} = g();", f"    {nm}++;"])
        use = rng.choice([f"    r = D[i * {nm}];", f"    r = {nm} + 1;", ""])
        return f"{decl}\n\n    {nm} = {rng.choice(['0x10', '0x80000000', '5U', '010', '0'])};\n{again}\n{use}"
    if kind == 10:
        nm = rng.choice(["__repair_addr", "__repair_value3", "__repair_result_x"])
        decl = f"{rng.choice(['char *', 'u8 ', 'unsigned int ', 's32 '])}{nm};"
        expr = rng.choice(["(char *)((i * 0x28) + p)", "g(1)", "a + b", "*p", "x = 3", "(a)"])
        between = rng.choice(["", "    *p = 0;", "    h();", "    a = 2;", "    if (z) {", "    return;", "    a++;"])
        use = rng.choice([f"    if (*(s32 *)({nm}) == 3) y = 1;", f"    y = {nm} + {nm};", f"    y = ({nm} = {rng.choice(['a + b', 'g()'])}) + 1;", f"    y = {nm};"])
        return f"{decl}\n\n    {nm} = {expr};\n{between}\n{use}"
    if kind == 11:
        side = rng.choice(["pointer", "value"])
        return ("    union { void * pointer; s32 value; } __repair_phase_storage;\n"
                f"    __repair_phase_storage.{side} = (i * 2) + t;\n    y = __repair_phase_storage.value + *(u8 *)((char *)(__repair_phase_storage.pointer) + 1);")
    if kind == 12:
        t2 = rng.choice(["s32", "u8", "s32"])
        return f"    s32 {var}2;\n    {{ {t2} __repair_value; __repair_value = {rng.choice(['g()', 'a * 8'])}; {var}2 = __repair_value; }}"
    if kind == 13:
        return "    /* __repair_marker */ y = 1; /*__repair_other*/"
    if kind in (14, 15):
        v = rng.choice(["p", "q"])
        decl = rng.choice([f"    s32 {v};", f"    unsigned char *{v};", f"    s32 {v}, w;", f"    g(&{v});\n    s32 {v};", f"    s32 {v};\n    {v} = 0;"])
        first = rng.choice([f"    t = *(f32 *)((char *)({v}) + 0x7C);", f"    t = {v};", "    t = 5;", f"    {v} = 1;"])
        second = rng.choice([f"    {v} = D[i];", f"    {v} = 3;", f"    u = D[i];"])
        return f"{decl}\n{first}\n{second}\n"
    return rng.choice([common.c_text(rng, 6), f"    s32 {var};", f"    {var} = ({ty}){var};", "    return;"])


def top(rng):
    out = []
    if rng.random() < .25:
        out.append(f"void *__repair_cached_pointer = {rng.choice(['D_800CA31C', 'D'])};")
    if rng.random() < .25:
        params = rng.choice(["s32 a, s32 b", "s32 a", "int *a, s32 b", ""])
        out.append(f"static __inline__ int __repair_inline{rng.choice(['', '2'])}({params}) {{ return {rng.choice(['a < b', 'a < a + b', 'a'])}; }}")
    return "\n".join(out)


def cases(rng):
    pieces = [piece(rng, k) for k in range(rng.randint(1, 5))]
    prelude = top(rng)
    calls = ""
    if "__repair_inline" in prelude:
        calls = "    " + rng.choice(["h(__repair_inline(var_a1, 3));", "h(__repair_inline(g(), 3));", "h(__repair_inline(1));", "h(__repair_inline2(a, 2)); h(__repair_inline(a, 2));"])
    if "__repair_cached" in prelude:
        calls += "\n    " + rng.choice(["g(*(s32 *)((char *)(__repair_cached_pointer) + 4));", "D = 0; g(__repair_cached_pointer);"])
    src = prelude + "\nvoid f(void) {\n" + "\n".join(pieces) + "\n" + calls + "\n}\n"
    if rng.random() < .02:
        return [None, rng.choice([0, 1])]
    if rng.random() < .02:
        return ["", 1]
    return [src, rng.choice([1, 1, 0])]


def run(source, unwrap):
    return debris.clean(source, unwrap_do_zero=bool(unwrap))


FUNCTIONS = {"debris.clean": cases}
WRAPPERS = {"debris.clean": run}
