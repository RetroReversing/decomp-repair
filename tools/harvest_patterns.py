"""Collect every literal regex the library compiles (first argument of re.compile/search/match/sub/... and friends),
with its flags, so rust/ can be checked against Python's `re` on the library's own patterns.
Writes tools/patterns.tsv: flags<TAB>pattern-as-hex-code-points. Run: python tools/harvest_patterns.py"""
import ast
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FUNCS = {"compile", "search", "match", "fullmatch", "sub", "subn", "split", "findall", "finditer"}
FLAGS = {"I": re.I, "IGNORECASE": re.I, "S": re.S, "DOTALL": re.S, "M": re.M, "MULTILINE": re.M, "X": re.X, "VERBOSE": re.X,
         "A": re.A, "ASCII": re.A, "U": re.U}


def flag_value(node):
    if node is None:
        return 0
    if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id == "re":
        return FLAGS.get(node.attr, None)
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.BitOr):
        a, b = flag_value(node.left), flag_value(node.right)
        return None if a is None or b is None else a | b
    if isinstance(node, ast.Constant) and isinstance(node.value, int):
        return node.value
    return None


def main():
    seen = {}
    for path in sorted((ROOT / "src").rglob("*.py")):
        tree = ast.parse(path.read_text())
        for node in ast.walk(tree):
            if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
                    and isinstance(node.func.value, ast.Name) and node.func.value.id == "re"
                    and node.func.attr in FUNCS and node.args):
                continue
            pat = node.args[0]
            if not (isinstance(pat, ast.Constant) and isinstance(pat.value, str)):
                continue
            flag_node = None
            if node.func.attr == "compile" and len(node.args) > 1:
                flag_node = node.args[1]
            for kw in node.keywords:
                if kw.arg == "flags":
                    flag_node = kw.value
            if node.func.attr in ("search", "match", "fullmatch", "findall", "finditer") and len(node.args) > 2:
                flag_node = node.args[2]
            flags = flag_value(flag_node)
            if flags is None:
                continue
            try:
                re.compile(pat.value, flags)
            except re.error:
                continue
            seen[(flags, pat.value)] = True
    out = ROOT / "tools" / "patterns.tsv"
    with out.open("w") as f:
        for flags, pattern in seen:
            f.write(f"{int(flags)}\t{'.'.join(f'{ord(c):x}' for c in pattern) or '-'}\n")
    print(len(seen), "distinct patterns ->", out)


main()
