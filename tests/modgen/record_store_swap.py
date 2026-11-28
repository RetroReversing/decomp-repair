"""Generator for record_store_swap.variants (tests/module_diff.py): runs of M2C_FIELD stores."""
from . import jcommon

TYPES = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "int", "char", "s32 *", "u16 *", "s32", "u32", "s16"] + ["Foo"] * (1)
OFFS = ["0", "4", "8", "0xC", "0x10", "2", "6", "1", "0x0", "12", "0x14", "0x18", "0x1C", "20"]


def field(rng, base):
    return f"M2C_FIELD({base}, {rng.choice(TYPES)} *, {rng.choice(OFFS)})"


def value(rng):
    return rng.choice([lambda: field(rng, rng.choice(["owner", "child", "p"])), lambda: str(rng.randint(0, 9)), lambda: "temp_v0",
                       lambda: f"{field(rng, rng.choice(['owner', 'child']))} + 1", lambda: field(rng, "owner"), lambda: field(rng, "owner"),
                       lambda: "func_80001000(1)" if rng.random() < .3 else "5", lambda: "x++" if rng.random() < .3 else "6",
                       lambda: rng.choice(["a == b", "(a = 3)", "a <= b", "a != b"])])()


def case(rng):
    lines = ["void f(void) {"]
    for _ in range(rng.randint(2, 6)):
        base = "child" if rng.random() < .93 else rng.choice(["owner", "other"])
        sp = rng.choice(["    ", "    ", "\t", ""])
        eq = rng.choice([" = ", " = ", " = ", " = ", "=", " == " if rng.random() < .2 else " = "])
        tail = rng.choice([";", ";", "; ", ";  /* c */", ";\n    x = 1;"])
        lines.append(f"{sp}{field(rng, base)}{eq}{value(rng)}{tail}")
    if rng.random() < .03:
        lines.insert(rng.randint(1, len(lines) - 1), "    M2C_FIELD(child, s32 *, 010) = 1;")
    lines.append("}")
    return ["\n".join(lines) + "\n", rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"record_store_swap.variants": case}
