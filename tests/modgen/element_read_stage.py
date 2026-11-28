"""Generators for element_read_stage (tests/module_diff.py): a table element read in an `if` after a run of plain stores."""
from . import common


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    table = rng.choice(["Table", "D_80002000", "tbl"])
    index = rng.choice(["slot", "3", "0x10", "idx"])
    kind = rng.choice(["s32", "u8", "unsigned short", "struct Foo", "s16", "u32", "volatile s32"])
    decl = rng.choice([f"extern {kind} {table}[8];", f"static {kind} {table}[] = {{0}};", f"{kind} {table}[4];", f"extern {kind} {table}[];"])
    good = lambda: f"{rng.choice(['D_A', 'D_B', 'a', 'b'])} = {rng.choice(['0', '1', '-1', 'c', '~2'])};"
    bad = lambda: rng.choice([f"{rng.choice(['D_A', 'a'])} = {index};", f"{table} = 1;", f"{index} = 2;", "g();", "x += 1;", f"b = {table};"])
    stores = "".join((good() if rng.random() < .88 else bad()) + rng.choice(["\n", " "]) for _ in range(rng.randint(0, 4)))
    cond = rng.choice([f"{table}[{index}]", f"!{table}[{index}]", f"{table}[{index}] != 0", f"{table}[{index}] == 0", f"! {table}[ {index} ]", f"{table}[{index}] > 1"])
    inner = rng.choice(["h();", "return 1;", f"{index} = 1;"])
    block = f"{stores}if ({cond}) {{ {inner} }}\n"
    wrap = rng.choice([f"    {{\n{block}    }}\n", f"    do {{\n{block}    }} while (0);\n", f"    do {{\n{block}    }} while (0);\n", f"    do {{\n{block}    }} while (1);\n", block, f"    do {{\n{block}    }} while (0)\n", f"    {{ L: {block} }}\n"])
    vol = rng.choice(["", "", "", f"volatile s32 {index};\n"])
    src = f"{decl}\n{vol}void {name}(s32 slot, s32 idx) {{\n{wrap}}}\n"
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"element_read_stage.variants": args}
