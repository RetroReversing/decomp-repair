"""Generators for shared_operand_stage (tests/module_diff.py): record builders with `V = (*(T *)((char *)P + K)) OP rest;` arms."""

TYPES = ["u16", "u16", "u8", "s16", "unsigned short", "unsigned  char", "u32", "s32", "f32", "float", "foo_t", "unsigned int", "u64", "int"]
OPS = ["*", "<<", ">>", "+", "-", "|", "&", "^", "/"]
LHS = ["bytes", "flags", "n", "rec", "x"]


def stmt(rng, ty):
    ptr = rng.choice(["rec", "rec", "p", "q"])
    off = rng.choice(["0x40", "0x48", "8", "0X1f", "64", "0x40"])
    cast = rng.choice(["(*((%s *) (((char *) %s) + %s)))", "(*((%s *)(((char *)%s)+%s)))", "(*(%s *)((char *)%s + %s))"])
    load = cast % (ty, ptr, off)
    lhs = rng.choice(LHS)
    rest = rng.choice(["6", "3", "(a + 1)", "wide", "4 | x", "y;z", "q * 2"])
    pre = rng.choice(["    ", "        ", "\t", "\n    "])
    return f"{pre}{lhs} = {load} {rng.choice(OPS)} {rest};"


def source(rng, name):
    kinds = [rng.choice(TYPES[:7] if rng.random() < .8 else TYPES) for _ in range(rng.randint(1, 2))]
    lines = [stmt(rng, rng.choice(kinds)) for _ in range(rng.randint(2, 8))]
    if rng.random() < .1:
        lines.append("    s32 __repair_stage_u16;")
    if rng.random() < .1:
        lines.append("    // " + stmt(rng, "u16").strip())
    if rng.random() < .1:
        lines.insert(0, "#if 1") if rng.random() < .3 else None
    brace = rng.choice([" {", "\n{"])
    return f"void {name}(void *rec, s32 wide){brace}\n    s32 n;\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    name = rng.choice(["build", "build", "other"])
    return [source(rng, "build"), name]


FUNCTIONS = {"shared_operand_stage.variants": args}
