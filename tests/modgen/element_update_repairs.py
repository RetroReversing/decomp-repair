"""Generators for element_update_repairs (tests/module_diff.py): `p = &table[r][c]; *p += 1;` and the inline reader helper."""


def source(rng):
    ptr = rng.choice(["p", "q", "elem"])
    helper = rng.choice([
        "static inline u8 field(void *o) { return ((Field_u8 *) (((char *) o) + 0x34))->v; }\n",
        "inline static s32 field(Obj *o) { return o->x + 1; }\n",
        "static inline unsigned int field(int o) { return o << 2; }\n",
        "static inline u8 field(void *o) { return field(o); }\n",
        "",
    ])
    lv = rng.choice(["table[row][col]", "table[row][field(o)]", "t->a[i]", "((u8 *) buf)[i]", f"{ptr}[0]", "arr[g(i)]", "arr[sizeof(int)]"])
    op = rng.choice(["+", "-", "|", "<<", "&", "^", ">>", "*"])
    val = rng.choice(["1", "x + 1", "(u8) y", "field(o)"])
    decl = rng.choice([f"    s32 *{ptr};\n", f"    s32 *{ptr};\n", f"    u8 *{ptr};\n", ""])
    stmt = f"    {ptr} = &{lv};\n    *{ptr} {op}= {val};\n"
    extra = rng.choice(["", "", f"    use({ptr});\n", f"    {ptr} = 0;\n"])
    call = rng.choice(["    r = table[row][field(o)];\n", "    r = field(o) + field(o2);\n", "    r = field(1);\n", "    r = field(o);\n", ""])
    body = decl + stmt * rng.choice([1, 1, 2]) + extra + call
    if rng.random() < .05:
        body += "    asm(\"nop\");\n"
    return helper + "void f(void *o, void *o2) {\n" + body + "}" + rng.choice(["", "\n"])


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"element_update_repairs.variants": variants}
