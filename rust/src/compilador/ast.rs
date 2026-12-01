//! Árvore sintática abstrata (AST) da GALO.
//!
//! Cada nó guarda a posição (linha, coluna) do trecho de código que o originou. O analisador
//! semântico acrescenta anotações aos nós (campos em RefCell/Cell), consumidas depois pelo
//! gerador de bytecode.

use super::semantica::{CtxRef, EscopoRef, SymRef};
use super::tipos::TipoSet;
use num_bigint::BigInt;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
pub enum Res {
    Nada,
    Global(String),
    Local(SymRef),
    Free(usize),
    Erro,
}

#[derive(Clone, Debug)]
pub enum Lit {
    Nulo,
    Bool(bool),
    Int(BigInt),
    Dec(f64),
    Texto(String),
}

pub struct Nome {
    pub name: String,
    pub key: String,
    pub length: i64,
    pub res: RefCell<Res>,
    pub sym: RefCell<Option<SymRef>>,
    pub is_map_key: Cell<bool>,
}

pub struct Campo {
    pub obj: Box<Expr>,
    pub name: String,
    pub obj_static: RefCell<Option<TipoSet>>,
    pub member_sym: RefCell<Option<SymRef>>,
}

pub enum ParteExpr {
    Texto(String),
    Expr(Expr),
}

pub struct ArgNomeado {
    pub line: i64,
    pub col: i64,
    pub name: String,
    pub key: String,
    pub value: Expr,
}

pub struct TypeAnnot {
    pub line: i64,
    pub col: i64,
    pub names: Vec<String>,
    pub keys: Vec<String>,
}

pub struct Param {
    pub line: i64,
    pub col: i64,
    pub name: String,
    pub key: String,
    pub typ: Option<TypeAnnot>,
    pub default: Option<Expr>,
    pub sym: RefCell<Option<SymRef>>,
    pub spec: RefCell<Option<TipoSet>>,
}

pub struct VarDecl {
    pub line: i64,
    pub col: i64,
    pub name: String,
    pub key: String,
    pub sym: RefCell<Option<SymRef>>,
}

impl VarDecl {
    pub fn novo(line: i64, col: i64, name: &str, key: &str) -> VarDecl {
        VarDecl { line, col, name: name.into(), key: key.into(), sym: RefCell::new(None) }
    }
}

/// Função (declarada, anônima ou método).
pub struct Funcao {
    pub line: i64,
    pub col: i64,
    pub name: RefCell<String>,
    pub key: String,
    pub params: RefCell<Vec<Rc<Param>>>,
    pub ret: Option<TypeAnnot>,
    pub body: Block,
    pub name_line: i64,
    pub name_col: i64,
    pub anonima: bool,
    pub param_specs: RefCell<Vec<Option<TipoSet>>>,
    pub ret_spec: RefCell<Option<TipoSet>>,
    pub ctx: RefCell<Option<CtxRef>>,
    pub sym: RefCell<Option<SymRef>>,
}

pub enum ExprK {
    Literal(Lit),
    TextoInterpolado(Vec<ParteExpr>),
    Nome(Nome),
    ListaLit(Vec<Expr>),
    MapaLit(Vec<(Expr, Expr)>),
    Binario { op: String, left: Box<Expr>, right: Box<Expr> },
    Comparacao { ops: Vec<String>, operands: Vec<Expr>, op_positions: Vec<(i64, i64)> },
    Logico { op: String, left: Box<Expr>, right: Box<Expr> },
    /// `a ?? b`: o valor de `a`, ou `b` (avaliado só nesse caso) quando `a` é nulo.
    SeNulo { left: Box<Expr>, right: Box<Expr> },
    Unario { op: String, operand: Box<Expr> },
    Chamada { callee: Box<Expr>, args: Vec<Expr>, kwargs: Vec<ArgNomeado> },
    SeExpr { cond: Box<Expr>, then: Box<Expr>, otherwise: Box<Expr> },
    Indice { obj: Box<Expr>, index: Box<Expr> },
    Campo(Campo),
    FuncaoAnonima(Rc<Funcao>),
}

pub struct Expr {
    pub line: i64,
    pub col: i64,
    pub k: ExprK,
}

impl Expr {
    pub fn novo(line: i64, col: i64, k: ExprK) -> Expr {
        Expr { line, col, k }
    }
    /// `length` do nó (Nome tem comprimento; os demais, 1).
    pub fn length(&self) -> i64 {
        match &self.k {
            ExprK::Nome(n) => n.length,
            _ => 1,
        }
    }
}

pub struct Block {
    pub line: i64,
    pub col: i64,
    pub stmts: Vec<Stmt>,
    pub scope: RefCell<Option<EscopoRef>>,
}

impl Block {
    pub fn novo(line: i64, col: i64, stmts: Vec<Stmt>) -> Block {
        Block { line, col, stmts, scope: RefCell::new(None) }
    }
}

pub struct Defina {
    pub name: String,
    pub key: String,
    pub typ: Option<TypeAnnot>,
    pub value: Expr,
    pub constant: bool,
    pub name_line: i64,
    pub name_col: i64,
    pub sym: RefCell<Option<SymRef>>,
    pub spec: RefCell<Option<TipoSet>>,
}

pub struct DefRegistro {
    pub line: i64,
    pub col: i64,
    pub name: String,
    pub key: String,
    pub fields: Vec<Rc<Param>>,
    pub methods: Vec<Rc<Funcao>>,
    pub name_line: i64,
    pub name_col: i64,
    pub sym: RefCell<Option<SymRef>>,
    pub ctor_ctx: RefCell<Option<CtxRef>>,
    pub ctor_scope: RefCell<Option<EscopoRef>>,
}

pub struct Importe {
    pub path: String,
    pub alias: Option<VarDecl>,
    pub names: Vec<VarDecl>,
    pub processed: Cell<bool>,
    pub module_index: Cell<i64>,
}

pub struct Atribuicao {
    pub target: Expr,
    pub op: String,
    pub value: Expr,
    pub spec: RefCell<Option<TipoSet>>,
}

pub enum StmtK {
    Defina(Defina),
    DefFuncao(Rc<Funcao>),
    DefRegistro(Rc<DefRegistro>),
    Importe(Importe),
    Atribuicao(Atribuicao),
    Se { branches: Vec<(Expr, Block)>, else_block: Option<Block> },
    Enquanto { cond: Expr, body: Block },
    Repita { count: Expr, body: Block },
    ParaCada { var1: VarDecl, var2: Option<VarDecl>, iterable: Expr, body: Block },
    ParaIntervalo { var: VarDecl, start: Expr, end: Expr, step: Option<Expr>, body: Block },
    Tente { body: Block, err_var: Option<VarDecl>, handler: Block },
    Mostre(Vec<Expr>),
    Retorne(Option<Expr>),
    Pare,
    Continue,
    Lance(Expr),
    ExprStmt { expr: Expr, repl_print: Cell<bool> },
}

pub struct Stmt {
    pub line: i64,
    pub col: i64,
    pub k: StmtK,
}

pub struct Programa {
    pub line: i64,
    pub col: i64,
    pub name: Option<String>,
    pub body: Block,
    pub ctx: RefCell<Option<CtxRef>>,
    pub global_scope: RefCell<Option<EscopoRef>>,
}

// ---------------------------------------------------------------- dump (galo ast)

fn repr_str(s: &str) -> String {
    crate::stdlib::py_repr_str(s)
}

fn repr_lit(l: &Lit) -> String {
    match l {
        Lit::Nulo => "None".into(),
        Lit::Bool(true) => "True".into(),
        Lit::Bool(false) => "False".into(),
        Lit::Int(i) => i.to_string(),
        Lit::Dec(x) => crate::num::repr_decimal(*x),
        Lit::Texto(s) => repr_str(s),
    }
}

/// Um campo de um nó: valor simples (já em forma de repr) ou filhos.
enum Campo_ {
    Simples(String, String),
    Filho(String, Vec<Item>),
}

/// Item de uma lista de filhos: nó, texto (repr) ou tupla.
enum Item {
    No(Box<dyn Fn(usize) -> String>),
    Repr(String),
    Tupla(Vec<Item>),
}

fn no<F: Fn(usize) -> String + 'static>(f: F) -> Item {
    Item::No(Box::new(f))
}

fn render(nome: &str, campos: Vec<Campo_>, indent: usize) -> String {
    let pad = "  ".repeat(indent);
    let mut simples = Vec::new();
    let mut filhos = Vec::new();
    for c in campos {
        match c {
            Campo_::Simples(n, v) => simples.push(format!("{}={}", n, v)),
            Campo_::Filho(n, itens) => filhos.push((n, itens)),
        }
    }
    let mut out = format!("{}{}({})", pad, nome, simples.join(", "));
    for (n, itens) in filhos {
        out.push_str(&format!("\n{}  {}:", pad, n));
        for item in itens {
            match item {
                Item::Tupla(xs) => {
                    let partes: Vec<String> = xs.into_iter().map(|x| render_item(x, indent + 2)).collect();
                    out.push('\n');
                    out.push_str(&partes.join("\n"));
                }
                outro => {
                    out.push('\n');
                    out.push_str(&render_item(outro, indent + 2));
                }
            }
        }
    }
    out
}

fn render_item(item: Item, indent: usize) -> String {
    match item {
        Item::No(f) => f(indent),
        Item::Repr(s) => format!("{}{}", "  ".repeat(indent), s),
        Item::Tupla(xs) => xs.into_iter().map(|x| render_item(x, indent)).collect::<Vec<_>>().join("\n"),
    }
}

/// Campo que é uma lista: vazio vira "nome=[]", senão filhos.
fn lista(nome: &str, itens: Vec<Item>) -> Campo_ {
    if itens.is_empty() {
        Campo_::Simples(nome.into(), "[]".into())
    } else {
        Campo_::Filho(nome.into(), itens)
    }
}

fn opcional(nome: &str, item: Option<Item>) -> Campo_ {
    match item {
        None => Campo_::Simples(nome.into(), "None".into()),
        Some(i) => Campo_::Filho(nome.into(), vec![i]),
    }
}

// Os nós são convertidos em textos ao serem empilhados (os fechamentos capturam o texto
// renderizado de cada filho em cada recuo necessário). Para simplificar, renderizamos
// recursivamente com o recuo correto diretamente.

pub fn dump_programa(p: &Programa) -> String {
    let body = dump_block(&p.body, 2);
    let nome = match &p.name {
        None => "None".to_string(),
        Some(n) => repr_str(n),
    };
    format!("Programa(name={})\n  body:\n{}", nome, body)
}

fn item_texto(s: String) -> Item {
    // texto já renderizado com o recuo correto
    Item::No(Box::new(move |_| s.clone()))
}

fn dump_block(b: &Block, indent: usize) -> String {
    let itens: Vec<Item> = b.stmts.iter().map(|s| item_texto(dump_stmt(s, indent + 2))).collect();
    render("Block", vec![lista("stmts", itens)], indent)
}

fn dump_type(t: &Option<TypeAnnot>, indent: usize) -> Option<Item> {
    t.as_ref().map(|t| {
        let names: Vec<Item> = t.names.iter().map(|n| Item::Repr(repr_str(n))).collect();
        item_texto(render("TypeAnnot", vec![lista("names", names)], indent + 2))
    })
}

fn dump_param(p: &Param, indent: usize) -> String {
    let mut campos = vec![Campo_::Simples("name".into(), repr_str(&p.name)), opcional("type", dump_type(&p.typ, indent))];
    if let Some(d) = &p.default {
        campos.push(Campo_::Filho("default".into(), vec![item_texto(dump_expr(d, indent + 2))]));
    }
    render("Param", campos, indent)
}

fn dump_var(v: &VarDecl, indent: usize) -> String {
    render("VarDecl", vec![Campo_::Simples("name".into(), repr_str(&v.name))], indent)
}

fn dump_opt_var(nome: &str, v: &Option<VarDecl>, indent: usize) -> Campo_ {
    opcional(nome, v.as_ref().map(|v| item_texto(dump_var(v, indent + 2))))
}

fn dump_funcao_campos(f: &Funcao, indent: usize) -> (Campo_, Campo_, Campo_) {
    let params: Vec<Item> = f.params.borrow().iter().map(|p| item_texto(dump_param(p, indent + 2))).collect();
    (
        lista("params", params),
        opcional("ret", dump_type(&f.ret, indent)),
        Campo_::Filho("body".into(), vec![item_texto(dump_block(&f.body, indent + 2))]),
    )
}

fn filho(nome: &str, e: &Expr, indent: usize) -> Campo_ {
    Campo_::Filho(nome.into(), vec![item_texto(dump_expr(e, indent + 2))])
}

fn exprs(es: &[Expr], indent: usize) -> Vec<Item> {
    es.iter().map(|e| item_texto(dump_expr(e, indent + 2))).collect()
}

pub fn dump_expr(e: &Expr, indent: usize) -> String {
    match &e.k {
        ExprK::Literal(l) => render("Literal", vec![Campo_::Simples("value".into(), repr_lit(l))], indent),
        ExprK::TextoInterpolado(parts) => {
            let itens: Vec<Item> = parts
                .iter()
                .map(|p| match p {
                    ParteExpr::Texto(s) => Item::Repr(repr_str(s)),
                    ParteExpr::Expr(x) => item_texto(dump_expr(x, indent + 2)),
                })
                .collect();
            render("TextoInterpolado", vec![lista("parts", itens)], indent)
        }
        ExprK::Nome(n) => render("Nome", vec![Campo_::Simples("name".into(), repr_str(&n.name))], indent),
        ExprK::ListaLit(es) => render("ListaLit", vec![lista("elements", exprs(es, indent))], indent),
        ExprK::MapaLit(pares) => {
            let itens: Vec<Item> = pares
                .iter()
                .map(|(k, v)| Item::Tupla(vec![item_texto(dump_expr(k, indent + 2)), item_texto(dump_expr(v, indent + 2))]))
                .collect();
            render("MapaLit", vec![lista("pairs", itens)], indent)
        }
        ExprK::Binario { op, left, right } => render(
            "Binario",
            vec![Campo_::Simples("op".into(), repr_str(op)), filho("left", left, indent), filho("right", right, indent)],
            indent,
        ),
        ExprK::Comparacao { ops, operands, .. } => render(
            "Comparacao",
            vec![lista("ops", ops.iter().map(|o| Item::Repr(repr_str(o))).collect()), lista("operands", exprs(operands, indent))],
            indent,
        ),
        ExprK::Logico { op, left, right } => render(
            "Logico",
            vec![Campo_::Simples("op".into(), repr_str(op)), filho("left", left, indent), filho("right", right, indent)],
            indent,
        ),
        ExprK::SeNulo { left, right } => render("SeNulo", vec![filho("left", left, indent), filho("right", right, indent)], indent),
        ExprK::Unario { op, operand } => {
            render("Unario", vec![Campo_::Simples("op".into(), repr_str(op)), filho("operand", operand, indent)], indent)
        }
        ExprK::Chamada { callee, args, kwargs } => {
            let mut campos = vec![filho("callee", callee, indent), lista("args", exprs(args, indent))];
            if !kwargs.is_empty() {
                let itens: Vec<Item> = kwargs
                    .iter()
                    .map(|k| {
                        item_texto(render(
                            "ArgNomeado",
                            vec![Campo_::Simples("name".into(), repr_str(&k.name)), filho("value", &k.value, indent + 2)],
                            indent + 2,
                        ))
                    })
                    .collect();
                campos.push(Campo_::Filho("kwargs".into(), itens));
            }
            render("Chamada", campos, indent)
        }
        ExprK::SeExpr { cond, then, otherwise } => render(
            "SeExpr",
            vec![filho("cond", cond, indent), filho("then", then, indent), filho("otherwise", otherwise, indent)],
            indent,
        ),
        ExprK::Indice { obj, index } => render("Indice", vec![filho("obj", obj, indent), filho("index", index, indent)], indent),
        ExprK::Campo(c) => render("Campo", vec![filho("obj", &c.obj, indent), Campo_::Simples("name".into(), repr_str(&c.name))], indent),
        ExprK::FuncaoAnonima(f) => {
            let (p, r, b) = dump_funcao_campos(f, indent);
            render("FuncaoAnonima", vec![p, r, b, Campo_::Simples("name".into(), repr_str(&f.name.borrow()))], indent)
        }
    }
}

fn bloco(nome: &str, b: &Block, indent: usize) -> Campo_ {
    Campo_::Filho(nome.into(), vec![item_texto(dump_block(b, indent + 2))])
}

pub fn dump_stmt(s: &Stmt, indent: usize) -> String {
    match &s.k {
        StmtK::Defina(d) => render(
            "Defina",
            vec![
                Campo_::Simples("name".into(), repr_str(&d.name)),
                opcional("type", dump_type(&d.typ, indent)),
                filho("value", &d.value, indent),
                Campo_::Simples("constant".into(), if d.constant { "True".into() } else { "False".into() }),
            ],
            indent,
        ),
        StmtK::DefFuncao(f) => {
            let (p, r, b) = dump_funcao_campos(f, indent);
            render("DefFuncao", vec![Campo_::Simples("name".into(), repr_str(&f.name.borrow())), p, r, b], indent)
        }
        StmtK::DefRegistro(r) => {
            let fields: Vec<Item> = r.fields.iter().map(|p| item_texto(dump_param(p, indent + 2))).collect();
            let methods: Vec<Item> = r
                .methods
                .iter()
                .map(|m| {
                    let (p, rr, b) = dump_funcao_campos(m, indent + 2);
                    item_texto(render("DefFuncao", vec![Campo_::Simples("name".into(), repr_str(&m.name.borrow())), p, rr, b], indent + 2))
                })
                .collect();
            render("DefRegistro", vec![Campo_::Simples("name".into(), repr_str(&r.name)), lista("fields", fields), lista("methods", methods)], indent)
        }
        StmtK::Importe(i) => render(
            "Importe",
            vec![
                Campo_::Simples("path".into(), repr_str(&i.path)),
                dump_opt_var("alias", &i.alias, indent),
                lista("names", i.names.iter().map(|v| item_texto(dump_var(v, indent + 2))).collect()),
            ],
            indent,
        ),
        StmtK::Atribuicao(a) => render(
            "Atribuicao",
            vec![filho("target", &a.target, indent), Campo_::Simples("op".into(), repr_str(&a.op)), filho("value", &a.value, indent)],
            indent,
        ),
        StmtK::Se { branches, else_block } => {
            let itens: Vec<Item> = branches
                .iter()
                .map(|(c, b)| Item::Tupla(vec![item_texto(dump_expr(c, indent + 2)), item_texto(dump_block(b, indent + 2))]))
                .collect();
            render("Se", vec![lista("branches", itens), opcional("else_block", else_block.as_ref().map(|b| item_texto(dump_block(b, indent + 2))))], indent)
        }
        StmtK::Enquanto { cond, body } => render("Enquanto", vec![filho("cond", cond, indent), bloco("body", body, indent)], indent),
        StmtK::Repita { count, body } => render("Repita", vec![filho("count", count, indent), bloco("body", body, indent)], indent),
        StmtK::ParaCada { var1, var2, iterable, body } => render(
            "ParaCada",
            vec![
                Campo_::Filho("var1".into(), vec![item_texto(dump_var(var1, indent + 2))]),
                dump_opt_var("var2", var2, indent),
                filho("iterable", iterable, indent),
                bloco("body", body, indent),
            ],
            indent,
        ),
        StmtK::ParaIntervalo { var, start, end, step, body } => render(
            "ParaIntervalo",
            vec![
                Campo_::Filho("var".into(), vec![item_texto(dump_var(var, indent + 2))]),
                filho("start", start, indent),
                filho("end", end, indent),
                opcional("step", step.as_ref().map(|x| item_texto(dump_expr(x, indent + 2)))),
                bloco("body", body, indent),
            ],
            indent,
        ),
        StmtK::Tente { body, err_var, handler } => render(
            "Tente",
            vec![bloco("body", body, indent), dump_opt_var("err_var", err_var, indent), bloco("handler", handler, indent)],
            indent,
        ),
        StmtK::Mostre(vs) => render("Mostre", vec![lista("values", exprs(vs, indent))], indent),
        StmtK::Retorne(v) => render("Retorne", vec![opcional("value", v.as_ref().map(|x| item_texto(dump_expr(x, indent + 2))))], indent),
        StmtK::Pare => render("Pare", vec![], indent),
        StmtK::Continue => render("Continue", vec![], indent),
        StmtK::Lance(v) => render("Lance", vec![filho("value", v, indent)], indent),
        StmtK::ExprStmt { expr, .. } => render("ExprStmt", vec![filho("expr", expr, indent)], indent),
    }
}

#[allow(dead_code)]
fn _usar() -> Item {
    no(|_| String::new())
}
