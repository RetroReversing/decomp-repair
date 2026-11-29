"""Shared pieces for the generators in this folder: random C-like text and the argument spellings of rust/src/modules/fmt.rs."""
import random

C_POOL = list("abcxyz_ABC019 \t\n(){}[];,=+-*/&|<>!.:#$%^~?'\"\\@")
C_WORDS = ["if", "else", "while", "for", "return", "int", "f32", "u32", "s32", "void", "struct", "const", "unsigned", "sizeof",
           "do", "switch", "case", "break", "NULL", "0x10", "1", "0", "func_80001000", "D_80002000", "temp_v0", "arg0", "var_a1", "sp10"]


def c_text(rng, tokens=12):
    """Loosely C-shaped text from words, punctuation and spacing."""
    out = []
    for _ in range(rng.randint(0, tokens)):
        out.append(rng.choice(C_WORDS) if rng.random() < .6 else rng.choice(C_POOL))
        out.append(rng.choice([" ", "", "\n", "  "]))
    return "".join(out)


def mutate(rng, src, edits, rounds=(0, 0, 1, 1, 2)):
    """`src` with a few of the (old, new) string replacements applied (each once), so a repair's templates fire most of the time."""
    for _ in range(rng.choice(rounds)):
        old, new = rng.choice(edits)
        src = src.replace(old, new, 1)
    return src


def test_constants(module):
    """The string constants of tests/test_<module>.py as a dict (the sources the module's own tests use), without importing it."""
    import ast
    from pathlib import Path
    tree = ast.parse((Path(__file__).resolve().parent.parent / f"test_{module}.py").read_text())
    out = {}
    for node in tree.body:
        if isinstance(node, ast.Assign) and isinstance(node.value, ast.Constant) and isinstance(node.value.value, str):
            for t in node.targets:
                if isinstance(t, ast.Name):
                    out[t.id] = node.value.value
    return out
