"""Generators for integer_abi.scalar (tests/module_diff.py): type spellings against a header of typedefs and defines."""
from . import common

BASE = ["char", "unsigned char", "signed char", "short", "unsigned short", "int", "unsigned", "unsigned int", "long", "unsigned long", "long long",
        "unsigned long long", "signed", "short int", "long int", "float", "double", "void", "const int", "volatile u8", "char *"]
ALIASES = ["u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "f32", "Foo", "Handle", "uintptr", "A", "B", "C", "myint"]
ARCHS = ["mips", "ppc", "x86", "arm", "thumb", "mips", "mips", "amd64", None, "", "MIPS"]


def header(rng):
    lines = []
    for _ in range(rng.randint(0, 8)):
        a = rng.choice(ALIASES)
        r = rng.random()
        if r < .55:
            lines.append(f"typedef {rng.choice(BASE + ALIASES)} {a};")
        elif r < .65:
            lines.append(f"#define {a} {rng.choice(BASE)}")
        elif r < .72:
            lines.append(f"typedef void (*{a})(int);")
        elif r < .78:
            lines.append(f"typedef char {a}[4];")
        elif r < .84:
            lines.append(f"typedef struct {{ int x; }} {a};")
        elif r < .9:
            lines.append(f"// typedef int {a};")
        elif r < .94:
            lines.append(f"  #  define  {a}  int")
        else:
            lines.append(common.c_text(rng, 5))
    return "\n".join(lines) + rng.choice(["", "\n"])


def scalar(rng):
    spelling = rng.choice(BASE + ALIASES + ALIASES + ["  unsigned   int ", "", "unsigned  char", "const u8", "short  unsigned", "Foo *", "int unsigned"])
    return [spelling, header(rng), rng.choice(ARCHS), rng.choice([(), (), (), ("A",), ("B", "C"), tuple("ABCDEFGHI")])]


FUNCTIONS = {"integer_abi.scalar": scalar}
