import copy

import pytest
from pycparser import c_ast, c_parser

from decomprepair.permuter_gen import protect_local_decls


class Rejected(Exception):
    pass


def parse(src):
    ast = c_parser.CParser().parse(src)
    return ast, ast.ext[0]


def test_rejects_newly_added_volatile_local_qualifier():
    ast, fn = parse('int f(int a) { int x; x = a + 1; return x; }')

    def add_volatile(fn_node, ast_node, *_):
        new_fn = copy.deepcopy(fn_node)
        decl = new_fn.body.block_items[0]
        decl.quals.append('volatile')
        decl.type.quals.append('volatile')
        ast_node.ext[0] = new_fn

    with pytest.raises(Rejected):
        protect_local_decls(add_volatile, Rejected)(fn, ast, None, None, None)


def test_preserves_preexisting_volatile_local():
    ast, fn = parse('int f(int a) { volatile int x; x = a; return x; }')
    protect_local_decls(lambda *_: None, Rejected)(fn, ast, None, None, None)


def test_rejects_new_uninitialized_inner_shadow_of_outer_or_param():
    ast, fn = parse('int f(int a) { int f4; f4 = 0; if (a) { f4 = 1; } return f4; }')

    def inject_uninit_shadow(fn_node, ast_node, *_):
        new_fn = copy.deepcopy(fn_node)
        if_stmt = new_fn.body.block_items[2]
        shadow = c_ast.Decl(
            name='f4', quals=[], align=[], storage=[], funcspec=[],
            type=c_ast.TypeDecl(declname='f4', quals=[], align=[], type=c_ast.IdentifierType(['int'])),
            init=None, bitsize=None,
        )
        if_stmt.iftrue.block_items.insert(0, shadow)
        ast_node.ext[0] = new_fn

    with pytest.raises(Rejected):
        protect_local_decls(inject_uninit_shadow, Rejected)(fn, ast, None, None, None)


def test_allows_fresh_inner_local_or_initialized_shadow():
    ast, fn = parse('int f(int a) { int f4; f4 = 0; if (a) { f4 = 1; } return f4; }')

    def add_fresh_and_init_shadow(fn_node, ast_node, *_):
        new_fn = copy.deepcopy(fn_node)
        if_stmt = new_fn.body.block_items[2]
        fresh = c_ast.Decl(
            name='new_temp', quals=[], align=[], storage=[], funcspec=[],
            type=c_ast.TypeDecl(declname='new_temp', quals=[], align=[], type=c_ast.IdentifierType(['int'])),
            init=None, bitsize=None,
        )
        init_shadow = c_ast.Decl(
            name='f4', quals=[], align=[], storage=[], funcspec=[],
            type=c_ast.TypeDecl(declname='f4', quals=[], align=[], type=c_ast.IdentifierType(['int'])),
            init=c_ast.Constant('int', '0'), bitsize=None,
        )
        if_stmt.iftrue.block_items.insert(0, fresh)
        if_stmt.iftrue.block_items.insert(1, init_shadow)
        ast_node.ext[0] = new_fn

    protect_local_decls(add_fresh_and_init_shadow, Rejected)(fn, ast, None, None, None)
