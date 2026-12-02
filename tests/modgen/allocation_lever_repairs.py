"""Generators for allocation_lever_repairs (tests/module_diff.py): statement lists with commutative expressions, compound
assignments, independent neighbours, declaration orders and plain stores to record fields."""
OPERANDS = ["a", "b", "c", "x", "(a + b)", "(b * c)", "p->x", "arr[i]", "*q", "f(a)", "0x10", "3", "(s32)a", "-b", "a++", "(a & b)", "d.e"]
OPS = ["+", "*", "&", "|", "^", "-", "/", "&&", "||", "<<", "+"]
TYPES = ["s32", "int", "unsigned int", "u8", "f32", "struct Foo *", "const int", "register s32"]


def expr(rng):
    n = rng.choice([2, 2, 2, 3, 4])
    op = rng.choice(OPS)
    out = rng.choice(OPERANDS)
    for _ in range(n - 1):
        out += rng.choice([f" {op} ", f" {op} ", f" {rng.choice(OPS)} ", f"{op}"]) + rng.choice(OPERANDS)
    if rng.random() < .15:
        out = f"({out}) {rng.choice(OPS)} {rng.choice(OPERANDS)}"
    if rng.random() < .1:
        out = f"{rng.choice(OPERANDS)} {rng.choice(OPS)} ({out})"
    return out


def field(rng, base="p"):
    val = rng.choice(["0", "1", "0x10", "-1", "v", "4u", "g", "0xFFu", "v + 1", "010"])
    if rng.random() < .5:
        ty = rng.choice(["s32", "u16", "u8", "f32", "unsigned int", "s8", "float", "s64", "char"])
        off = rng.choice(["0x3C", "0x28", "0x24", "0x2A", "40", "0x2c", "0x38", "0X3c", "060"] + [hex(4 * rng.randint(0, 20)) for _ in range(4)])
        return f"((({ty} *) (((char *) {rng.choice([base, base, 'q'])}) + {off}))->{rng.choice(['v', 'w'])}) = {val};".replace("(((", "((", 1) if False else \
            f"(({ty} *) (((char *) {rng.choice([base, base, 'q'])}) + {off}))->{rng.choice(['v', 'w'])} = {val};"
    return f"{rng.choice([base, base, 'q'])}{rng.choice(['->', '.'])}{rng.choice(['a', 'b', 'c', 'a'])} = {val};"


def statement(rng):
    k = rng.random()
    if k < .3:
        return f"{rng.choice(['x', 'y', 'z', 'p->m', '*q', 'arr[i]'])} = {expr(rng)};"
    if k < .45:
        return f"{rng.choice(['x', 'y', 'z'])} {rng.choice(['+', '-', '*', '/', '&', '|', '^', '<<', '>>'])}= {expr(rng)};"
    if k < .65:
        return field(rng)
    if k < .75:
        return f"{rng.choice(['x', 'y'])} = {rng.choice(['f', 'g'])}({rng.choice(['a', 'x'])});"
    if k < .8:
        return rng.choice(["return x;", "if (a) b = 1;", "goto out;", "while (x) y++;", "case 1:", "else y = 2;"])
    if k < .9:
        return f"{rng.choice(TYPES)} {rng.choice(['x', 'y', 'z', 'w'])};"
    return f"{rng.choice(['x', 'y', 'z'])} = {rng.choice(['a', 'b', '1', 'y', 'z'])};"


def args(rng):
    name = rng.choice(["f"] * 14 + ["A::f"])
    lines = []
    for _ in range(rng.randint(1, 8)):
        s = statement(rng)
        if rng.random() < .2:
            lines.append(rng.choice(["", "    // c", "    /* c */", "    {", "    }"]))
        lines.append(rng.choice(["    ", "  ", "\t", "    "]) + s)
    src = rng.choice(["", "extern s32 gg;\n"]) + f"void {name}(s32 a, s32 b) {{\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("{", "", 1)
    if rng.random() < .05:
        src = src.replace(";", "; ", 1)
    return [src, name if rng.random() < .96 else "g"]


def stores(rng):
    """A record initializer: runs of plain stores to one record."""
    name = "f"
    lines = []
    for _ in range(rng.randint(2, 8)):
        lines.append("    " + (field(rng) if rng.random() < .9 else statement(rng)))
    src = f"void {name}(s32 a, s32 b) {{\n" + "\n".join(lines).replace("010", "1").replace("060", "0x30") + "\n}\n"
    return [src, name]


FUNCTIONS = {"allocation_lever_repairs.variants": args, "allocation_lever_repairs.field_store_swaps": stores}
