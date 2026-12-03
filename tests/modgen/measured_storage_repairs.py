"""Generators for measured_storage_repairs: the five storage hypotheses on C shaped like the module's own tests, edited."""
from decomprepair import measured_storage_repairs as m
from . import common

HEADER = "#define M2C_FIELD(obj, typ, off) (*(typ)(((s8 *)(obj) + (off))))"


def fill(rng, text, edits):
    return common.mutate(rng, text, edits, rounds=(0, 0, 1, 1, 2))


def name_of(rng):
    return rng.choice(["f"] * 12 + ["g"])


def delayed_pointer(rng):
    store = rng.choice(["M2C_FIELD(obj,s8*,0x12) = 0;", "obj->x = 0;", "*(s32 *)obj = 0;", "M2C_FIELD(obj, s16 *, 4) = NULL;", "obj->x = 3;",
                        "*(s32 *)(obj + 4) = f(1);", "M2C_FIELD(obj,s8*,0x12) = 0;", "obj->p = 0;"])
    use = rng.choice(["use(x,p);", "use(x);", "use(x,p);"])
    src = (f"void f(int i, void *obj) {{ void **p; char *base; void *x; base = table; p = (i*{rng.choice(['4', '4', '8', '0x4'])}) + base; "
           f"{store} x = *p; {use} }}")
    src = fill(rng, src, [("void **p", "void *p"), ("char *base", "int *base"), ("char *base", "u8 *base"), ("x = *p", "base = *p"), ("x = *p", "p = *p"),
                          ("int i", "int j"), ("(i*", "(((i*"), ("= (i*4) + base", "= i*4 + base"), ("base = table;", "base = table; goto z;"),
                          ("obj->x = 0;", "obj->x++ = 0;"), ("obj->x", "obj->p"), ("void *x;", "void *x; int i2;"),
                          ("{ void **p;", "{ int k; void **p;"), ("p = (i", "p == (i"), ("= *p;", "= * p;"), ("x = *p;", "x = *p; k = 1;")])
    if rng.random() < .3:
        src = src.replace("i*4", "i*3")
    return [src, name_of(rng), rng.choice([HEADER, HEADER, HEADER.replace("*(typ)", "fn(typ)"), "", HEADER.replace("off)))", "off))")]),
            rng.choice([[4], [4, 8], [], [3]])]


def guarded(rng):
    sym = rng.choice(["flag", "gFlag", "key"])
    ty = rng.choice(["s32", "u8", "unsigned int", "u16", "s16", "s32", "u32", "float"])
    cond = rng.choice([f"{sym} < 3", f"{sym} == 0", f"{sym} != 2", f"(s32){sym} >= 1", f"x == {sym}"] * 3 + [f"x == {sym} || {sym} > 1", f"g({sym}) < 3", f"{sym}++ < 1", f"{sym} && x"])
    body = rng.choice([f"{sym} = 1;", f"{sym} = x + 1;", f"{sym} = 7;"] * 3 + [f"{sym} = {sym} + 1;", f"{sym} = g(x);", f"{sym} += 2;", f"y = 1;"])
    tail = rng.choice(["", "", " else { y = 0; }", " y = 2;"])
    pre = rng.choice(["", "", "  x = 1;\n", "  g(x);\n"])
    decl = f"extern {ty} {sym};\n"
    src = f"{decl}void f(int x, int y) {{\n{pre}  if ({cond}) {{ {body} }}{tail}\n  h(x);\n}}\n"
    src = fill(rng, src, [(f"extern {ty} {sym};", f"extern {ty} {sym}, other;"), ("{ ", "{"), (f"#", "##"), (f"extern", "static"),
                          ("h(x);", "if (a) { h(x); }"), (decl, decl + f"#define {sym} 3\n")])
    hdr = rng.choice(["", "", "", f"extern {ty} {sym};\n", "extern s32 q;"])
    if hdr and rng.random() < .5:
        src = src.replace(decl, "")
    syms = rng.choice([[sym]] * 6 + [[sym, "other"], [sym, sym], ["q"], []])
    return [src, name_of(rng), hdr, syms]


def post_copy(rng):
    p = rng.choice(["p", "ptr"])
    words = [rng.choice(["0", "4", "8"]) if False else None]
    start = rng.choice([0, 0, 0x10, 4])
    lines = [f"*({rng.choice(['u32', 's32', 'int', 'volatile u32'])} *)({p} + {start + 4 * k}) = a{k};" for k in range(rng.choice([2, 3, 3, 3, 4]))]
    stores = []
    for k in range(rng.choice([1, 1, 2, 3, 4])):
        off = start + rng.choice([12, 16, 20, 24, 28, 8]) + 4 * k
        stores.append(f"*({rng.choice(['f32', 'f32', 'f32', 'float', 'f64'])} *)({p} + {off:#x}) = v{k};")
        if rng.random() < .85:
            stores.append(rng.choice([f"*(s32 *)({p} + {off + 4}) = 0;", f"*({p}) = 1;", f"*(u8 *)({p} + 3) = z;", "g();"]))
    src = "void f(char *%s, float v) {\n  %s\n}\n" % (p, "\n  ".join(lines + stores))
    src = fill(rng, src, [("(p + ", "(q + "), ("(ptr + ", "(q + "), ("goto", "goto"), (" = a", " == a"), ("float *", "float*")])
    offs = [rng.choice([12, 16, 20, 24, 0x14, 0x18, 28]) + start for _ in range(rng.randint(0, 4))]
    return [src, name_of(rng), "", offs]


def stack_record(rng):
    n = rng.choice([2, 2, 3, 4])
    base = rng.choice([0x10, 0x10, 0x20, 0x18])
    decls, slots, moved = [], [], []
    off = base
    for k in range(n):
        ty = rng.choice(["int", "float", "s32", "u8", "s16", "double"])
        cnt = rng.choice([3, 3, 1, 4, 2, 200])
        w = m.WIDTH[ty]
        gap = rng.choice([0, 0, 0, 4, 8, 40])
        off += gap
        off -= off % w
        decls.append((ty, off, cnt))
        slots.append(off)
        moved.append(off + rng.choice([0, 0, w]))
        off += w * cnt
    order = decls[:]
    if rng.random() < .4:
        rng.shuffle(order)
    text = " ".join(f"{ty} sp{o:X}[{c}];" for ty, o, c in order)
    uses = ", ".join(f"sp{o:X}" for _, o, _ in decls)
    src = f"void f(void) {{ {text} sp{base:X}[0]=1; use({uses}); }}"
    src = fill(rng, src, [("void f(void) {", "void f(void) { int k;"), ("use(", "g(1); use("), ("sp10", "sp11"), ("{ ", "{ sp99 = 1; "), ("use(", "int sp10; use("),
                          (" sp10[0]=1;", " sp10[0]=1; return;"), (";", ";\n#define sp10 3\n")])
    if rng.random() < .1:
        src = src.replace("use(", "{ use(").replace(");", "); }")
    sl = set(slots) if rng.random() < .8 else set(slots[:-1])
    mv = set(moved) if rng.random() < .85 else set(moved[:1])
    return [src, name_of(rng), rng.choice(["", "#define sp10 1\n"]), sorted(sl), sorted(mv)]


def strided(rng):
    stride = rng.choice([12, 12, 8, 16, 6, 5])
    ta, tb = rng.choice([("u32", "u16"), ("s32", "s8"), ("u8", "u16"), ("double", "f32")])
    expr = rng.choice([f"i*{stride}", f"(i*{stride})", f"off", f"off", f"i * 0x{stride:x}", f"i*{stride + 1}"])
    pre = rng.choice([f"off=i*{stride};", f"off=i*{stride};", f"off=j*{stride};", f"off=i*{stride + 4};", f"off=i;"])
    body = f"int v; v=*({ta} *)(a + {expr}); return v+*({tb} *)(b + {expr});"
    src = f"extern char a[]; extern char b[]; int f(int i, int j) {{ int off; {pre} {body} }}"
    src = fill(rng, src, [("return v+", "++off; return v+"), ("return v+", "off = 3; return v+"), ("int off;", "int off, k;"), ("extern char a[];", "extern int a[];"),
                          ("extern char b[];", "extern u8 b[];"), ("v; v=", "v; x: v="), ("v; v=", "v; { v="), ("int off;", "short off;"),
                          ("int i, int j", "int i, int *j"), ("int f(", "int f(int zz, ")])
    sizes = {"a": m.WIDTH[ta], "b": m.WIDTH[tb]}
    if rng.random() < .15:
        sizes["a"] = 1
    views = [(stride, sizes)]
    if rng.random() < .3:
        views.append((rng.choice([4, 8, 16]), {"a": 4, "b": 2}))
    return [src, name_of(rng), rng.choice(["", ""]), views, rng.choice([1, 2, 2, 2, 0])]


def _strided(source, name, header, views, minimum_symbols):
    return m.strided_fields(source, name, header, views, minimum_symbols=minimum_symbols)


FUNCTIONS = {
    "measured_storage_repairs.delayed_pointer": delayed_pointer,
    "measured_storage_repairs.guarded_global_address": guarded,
    "measured_storage_repairs.post_copy_store": post_copy,
    "measured_storage_repairs.stack_array_record": stack_record,
    "measured_storage_repairs.strided_fields": strided,
}
WRAPPERS = {"measured_storage_repairs.strided_fields": _strided}
