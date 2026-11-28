"""Generators for condition_last_read_assign (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80007000", "hit_search"]
PERTURB = [None] * 10 + [
    "single_cond", "multi_and", "dot_member", "top_or", "top_ternary", "top_comma",
    "nested_or", "after_use", "later_cond_use", "prefix_trap", "index_trap", "member_trap",
    "ptr_decl", "comma_decl", "undeclared", "addr_taken", "unbraced", "missing_rparen",
    "missing_rbrace", "no_first_assign", "many", "missing", "comment",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    read = "item->sub.kind" if p == "dot_member" else ("item /* c */ ->kind" if p == "comment" else "item->kind")
    cond_rhs = f"({read} != 7 || item->count < 2)"
    if p == "later_cond_use":
        cond_rhs = f"({read} != 7 || item->count < kind)"
    elif p == "prefix_trap":
        cond_rhs = "(item->kind_extra != 7)"
    elif p == "index_trap":
        cond_rhs = "(item->kind[0] != 7)"
    elif p == "member_trap":
        cond_rhs = "(item->kind->x != 7)"
    elif p == "nested_or":
        cond_rhs = f"((item->flag || ready) && {read} != 7)"

    if p == "single_cond":
        cond = f"{read} != 7"
    elif p == "multi_and":
        cond = f"kind > 0 && ready && (({read}) != 7)"
    elif p == "top_or":
        cond = f"kind > 0 && {read} != 7 || ready"
    elif p == "top_ternary":
        cond = f"ready ? {read} : 0"
    elif p == "top_comma":
        cond = f"ready, {read}"
    else:
        cond = f"kind > 0 && {cond_rhs}"

    if p == "missing_rparen":
        return f"void {name}(Item *item) {{\n    int kind;\n    if ({cond} {{\n        kind = {read};\n    }}\n}}\n"
    if p == "missing_rbrace":
        return f"void {name}(Item *item) {{\n    int kind;\n    if ({cond}) {{\n        kind = {read};\n}}\n"

    decl = "    int kind;\n"
    if p == "ptr_decl":
        decl = "    int *kind;\n"
    elif p == "comma_decl":
        decl = "    int a, kind;\n"
    elif p == "undeclared":
        decl = ""
    elif p == "addr_taken":
        decl = "    int kind;\n    take(&kind);\n"

    first_stmt = "other = item->kind;" if p == "no_first_assign" else f"kind = {read};"
    body = "use(kind);" if p == "unbraced" else f"{{\n        {first_stmt}\n        g(kind);\n    }}"
    after = "\n    h(kind);" if p == "after_use" else ""
    if p == "many":
        ifs = "\n".join(f"    if (ready && {read} != 7) {{\n        kind = {read};\n        g(kind);\n    }}" for _ in range(8))
    else:
        ifs = f"    if ({cond}) {body}{after}\n"

    return f"void {name}(Item *item, int ready) {{\n{decl}    kind = {read};\n{ifs}}}\n"


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"condition_last_read_assign.variants": args}
