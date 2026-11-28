"""Generators for volatile_read_subset_unpin (tests/module_diff.py): a function with a volatile byte cursor read in loops."""
from . import common


def source(rng, name):
    ptr = rng.choice(["q", "p"])
    decl = rng.choice([f"const volatile u8 *{ptr};", f"volatile u8 *{ptr};", f"u8 *{ptr};", f"const u8 *{ptr};", f"volatile s16 *{ptr};",
                       f"unsigned char volatile *{ptr};", f"volatile const unsigned  int *{ptr};", f"const volatile char * {ptr} ;"])
    idx = lambda: rng.choice(["i * 6 + 1", "i * 6", "i * 6 + 0x3", "0", "1", "i", "i * 2 + 2", "i<<1|1", "i + 07" if rng.random() < .02 else "i + 3", "k + 1 ", "0x10", "3 "])
    read = lambda: rng.choice([f"v = ({ptr}[{idx()}] << 8) + {ptr}[{idx()}];", f"v = {ptr}[{idx()}];", f"{ptr}[{idx()}] = 0;", f"{ptr}[{idx()}] += 1;",
                               f"{ptr}[{idx()}]++;", f"w = {ptr}[{idx()}] == {ptr}[{idx()}];", f"u = x{ptr}[{idx()}];", f"u = s.{ptr}[{idx()}];",
                               f"u = {ptr}[a[1]];"])
    def block():
        return "".join(f"        {read()}\n" for _ in range(rng.randint(1, 3)))
    loops = "".join(f"    for (i = 0; i < n; i++) {{\n{block()}    }}\n" for _ in range(rng.randint(1, 3)))
    nested = rng.choice(["", "", f"    if (a) {{\n{block()}        if (b) {{\n{block()}        }}\n    }}\n"])
    return f"void {name}(void) {{\n    {decl}\n    s32 i;\n{loops}{nested}}}\n"


def args(rng):
    name = rng.choice(["f", "func_80001000"])
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"volatile_read_subset_unpin.variants": args}
