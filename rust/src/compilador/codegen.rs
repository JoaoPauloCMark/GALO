//! Geração de bytecode a partir da AST anotada pelo analisador semântico.

use super::ast::*;
use super::semantica::{new_slot, CtxRef, SymRef};
use super::tipos::{spec_tuple, TipoSet};
use crate::bytecode::{op, CallInfo, Codigo, Const, Programa as Modulo, RecordInfo, TypeCheck};
use crate::valores::{Spec, Texto, Valor};
use num_bigint::BigInt;
use std::collections::HashMap;
use std::rc::Rc;

fn spec_de(t: &Option<TipoSet>) -> Option<Spec> {
    spec_tuple(t).map(Spec::novo)
}

#[derive(Hash, PartialEq, Eq)]
enum ChaveConst {
    Nulo,
    Bool(bool),
    Int(BigInt),
    Float(String),
    Str(String),
}

struct LoopInfo {
    continue_target: usize,
    try_depth: usize,
    breaks: Vec<usize>,
}

struct FunctionBuilder {
    ctx: CtxRef,
    co: Codigo,
    const_index: HashMap<ChaveConst, usize>,
    name_index: HashMap<String, usize>,
    loops: Vec<LoopInfo>,
    try_depth: usize,
    pos: (i64, i64),
}

impl FunctionBuilder {
    fn novo(ctx: CtxRef, name: &str, filename: &str) -> FunctionBuilder {
        FunctionBuilder {
            ctx,
            co: Codigo::novo(name, filename),
            const_index: HashMap::new(),
            name_index: HashMap::new(),
            loops: Vec::new(),
            try_depth: 0,
            pos: (1, 1),
        }
    }

    fn emit(&mut self, o: u32, arg: usize, node: Option<(i64, i64)>) -> usize {
        let at = self.co.code.len();
        self.co.code.push(o);
        self.co.code.push(arg as u32);
        let (l, c) = node.unwrap_or(self.pos);
        self.co.positions.push((l as u32, c as u32));
        at
    }

    fn here(&self) -> usize {
        self.co.code.len()
    }

    fn patch(&mut self, at: usize, target: Option<usize>) {
        let t = target.unwrap_or(self.here());
        self.co.code[at + 1] = t as u32;
    }

    fn const_valor(&mut self, v: Valor, chave: ChaveConst) -> usize {
        if let Some(&i) = self.const_index.get(&chave) {
            return i;
        }
        let i = self.co.consts.len();
        self.co.consts.push(Const::V(v));
        self.const_index.insert(chave, i);
        i
    }

    fn const_lit(&mut self, l: &Lit) -> usize {
        match l {
            Lit::Nulo => self.const_valor(Valor::Nulo, ChaveConst::Nulo),
            Lit::Bool(b) => self.const_valor(Valor::Bool(*b), ChaveConst::Bool(*b)),
            Lit::Int(i) => self.const_valor(Valor::de_bigint(i.clone()), ChaveConst::Int(i.clone())),
            Lit::Dec(x) => self.const_valor(Valor::Dec(*x), ChaveConst::Float(crate::num::repr_decimal(*x))),
            Lit::Texto(s) => self.const_valor(Valor::Texto(Texto::de(s)), ChaveConst::Str(s.clone())),
        }
    }

    fn const_nulo(&mut self) -> usize {
        self.const_lit(&Lit::Nulo)
    }

    fn const_texto(&mut self, s: &str) -> usize {
        self.const_lit(&Lit::Texto(s.to_string()))
    }

    /// Objetos (código, verificações, registros, chamadas) nunca são compartilhados.
    fn const_obj(&mut self, c: Const) -> usize {
        let i = self.co.consts.len();
        self.co.consts.push(c);
        i
    }

    fn name(&mut self, text: &str) -> usize {
        if let Some(&i) = self.name_index.get(text) {
            return i;
        }
        let i = self.co.names.len();
        self.co.names.push(text.to_string());
        self.name_index.insert(text.to_string(), i);
        i
    }

    fn temp(&mut self) -> usize {
        new_slot(&self.ctx, "<temporária>")
    }

    fn finish(mut self) -> Codigo {
        let c = self.ctx.borrow();
        self.co.nlocals = c.nlocals;
        self.co.local_names = c.local_names.clone();
        self.co
    }
}

pub struct CodeGen {
    filename: String,
    repl: bool,
    pilha: Vec<FunctionBuilder>,
}

fn pos_de(l: i64, c: i64) -> Option<(i64, i64)> {
    Some((l, c))
}

impl CodeGen {
    pub fn novo(filename: &str, repl: bool) -> CodeGen {
        CodeGen { filename: filename.to_string(), repl, pilha: Vec::new() }
    }

    fn fb(&mut self) -> &mut FunctionBuilder {
        self.pilha.last_mut().unwrap()
    }

    pub fn compile_program(&mut self, prog: &Programa) -> Modulo {
        let ctx = prog.ctx.borrow().clone().unwrap();
        let fb = FunctionBuilder::novo(ctx, "<programa>", &self.filename);
        self.pilha.push(fb);
        if self.repl {
            for st in &prog.body.stmts {
                if let StmtK::ExprStmt { repl_print, .. } = &st.k {
                    repl_print.set(true);
                }
            }
        }
        self.block(&prog.body, None);
        let c = self.fb().const_nulo();
        self.fb().emit(op::CONST, c, None);
        self.fb().emit(op::RETURN, 1, None);
        let fb = self.pilha.pop().unwrap();
        Modulo {
            code: Rc::new(fb.finish()),
            program_name: prog.name.clone(),
            source_name: self.filename.clone(),
            galo_version: crate::bytecode::VERSAO_GALO.to_string(),
            modules: Vec::new(),
        }
    }

    fn compile_function(&mut self, node: &Funcao, name: &str) -> Codigo {
        let ctx = node.ctx.borrow().clone().unwrap();
        let mut fb = FunctionBuilder::novo(ctx.clone(), name, &self.filename);
        fb.pos = (node.line, node.col);
        let params = node.params.borrow().clone();
        let specs = node.param_specs.borrow().clone();
        fb.co.params = params.iter().map(|p| p.name.clone()).collect();
        fb.co.param_types = specs.iter().map(spec_de).collect();
        fb.co.return_type = if node.ret.is_some() { spec_de(&node.ret_spec.borrow()) } else { None };
        {
            let c = ctx.borrow();
            fb.co.free_sources = c.freevars.iter().map(|(_, src)| (src.0, src.1)).collect();
            fb.co.free_names = c.freevars.iter().map(|(s, _)| s.borrow().name.clone()).collect();
        }
        fb.co.defaults = params.iter().map(|p| p.default.is_some()).collect();
        self.pilha.push(fb);
        self.block(&node.body, Some(&|g: &mut CodeGen| g.emit_defaults(&params, &specs)));
        let c = self.fb().const_nulo();
        self.fb().emit(op::CONST, c, pos_de(node.line, node.col));
        self.fb().emit(op::RETURN, 1, pos_de(node.line, node.col));
        self.pilha.pop().unwrap().finish()
    }

    fn emit_defaults(&mut self, params: &[Rc<Param>], specs: &[Option<TipoSet>]) {
        for (p, spec) in params.iter().zip(specs.iter()) {
            let Some(d) = &p.default else { continue };
            let slot = p.sym.borrow().as_ref().unwrap().borrow().slot.unwrap();
            self.fb().emit(op::ARG_MISSING, slot, pos_de(p.line, p.col));
            let skip = self.fb().emit(op::JUMP_IF_FALSE, 0, pos_de(p.line, p.col));
            self.expr(d);
            if spec.is_some() {
                let tc = TypeCheck { spec: spec_de(spec).unwrap(), label: format!("o parâmetro '{}'", p.name) };
                let i = self.fb().const_obj(Const::Tipo(Rc::new(tc)));
                self.fb().emit(op::CHECK_TYPE, i, pos_de(d.line, d.col));
            }
            let sym = p.sym.borrow().clone().unwrap();
            self.store_decl(&sym, (p.line, p.col));
            self.fb().patch(skip, None);
        }
    }

    fn compile_constructor(&mut self, node: &DefRegistro) -> Codigo {
        let ctx = node.ctor_ctx.borrow().clone().unwrap();
        let mut fb = FunctionBuilder::novo(ctx.clone(), &node.name, &self.filename);
        fb.pos = (node.line, node.col);
        fb.co.params = node.fields.iter().map(|f| f.name.clone()).collect();
        fb.co.param_types = node.fields.iter().map(|f| spec_de(&f.spec.borrow())).collect();
        fb.co.defaults = node.fields.iter().map(|f| f.default.is_some()).collect();
        {
            let c = ctx.borrow();
            fb.co.free_sources = c.freevars.iter().map(|(_, src)| (src.0, src.1)).collect();
            fb.co.free_names = c.freevars.iter().map(|(s, _)| s.borrow().name.clone()).collect();
        }
        self.pilha.push(fb);
        let p = pos_de(node.line, node.col);
        let scope = node.ctor_scope.borrow().clone().unwrap();
        let declarados = scope.borrow().declared.clone();
        for sym in declarados {
            let s = sym.borrow();
            if s.captured {
                let slot = s.slot.unwrap();
                drop(s);
                self.fb().emit(op::BOX_LOCAL, slot, p);
            }
        }
        let specs: Vec<Option<TipoSet>> = node.fields.iter().map(|f| f.spec.borrow().clone()).collect();
        self.emit_defaults(&node.fields, &specs);
        let n = self.fb().name(&node.name);
        self.fb().emit(op::LOAD_GLOBAL, n, p);
        for f in &node.fields {
            let sym = f.sym.borrow().clone().unwrap();
            let (cap, slot) = {
                let s = sym.borrow();
                (s.captured, s.slot.unwrap())
            };
            self.fb().emit(if cap { op::LOAD_CELL } else { op::LOAD_LOCAL }, slot, p);
        }
        self.fb().emit(op::NEW_RECORD, node.fields.len(), p);
        self.fb().emit(op::RETURN, 0, p);
        self.pilha.pop().unwrap().finish()
    }

    fn record_def(&mut self, st: &DefRegistro) {
        let ctor = self.compile_constructor(st);
        let i = self.fb().const_obj(Const::Codigo(Rc::new(ctor)));
        self.fb().emit(op::MAKE_FUNCTION, i, pos_de(st.line, st.col));
        for m in &st.methods {
            let nome = format!("{}.{}", st.name, m.name.borrow());
            let co = self.compile_function(m, &nome);
            let i = self.fb().const_obj(Const::Codigo(Rc::new(co)));
            self.fb().emit(op::MAKE_FUNCTION, i, pos_de(m.line, m.col));
        }
        let info = RecordInfo {
            name: st.name.clone(),
            fields: st.fields.iter().map(|f| f.name.clone()).collect(),
            specs: st.fields.iter().map(|f| spec_de(&f.spec.borrow())).collect(),
            methods: st.methods.iter().map(|m| m.name.borrow().clone()).collect(),
        };
        let i = self.fb().const_obj(Const::Registro(Rc::new(info)));
        self.fb().emit(op::MAKE_RECORD_TYPE, i, pos_de(st.line, st.col));
        let sym = st.sym.borrow().clone().unwrap();
        self.store_decl(&sym, (st.line, st.col));
    }

    // ------------------------------------------------------------ variáveis

    fn load(&mut self, n: &Nome, pos: (i64, i64)) {
        let res = n.res.borrow().clone();
        match res {
            Res::Global(_) => {
                let i = self.fb().name(&n.name);
                self.fb().emit(op::LOAD_GLOBAL, i, Some(pos));
            }
            Res::Local(sym) => {
                let (cap, slot) = {
                    let s = sym.borrow();
                    (s.captured, s.slot.unwrap())
                };
                self.fb().emit(if cap { op::LOAD_CELL } else { op::LOAD_LOCAL }, slot, Some(pos));
            }
            Res::Free(i) => {
                self.fb().emit(op::LOAD_FREE, i, Some(pos));
            }
            _ => panic!("nome não resolvido: {}", n.name),
        }
    }

    fn store_res(&mut self, n: &Nome, pos: (i64, i64)) {
        let res = n.res.borrow().clone();
        match res {
            Res::Global(_) => {
                let i = self.fb().name(&n.name);
                self.fb().emit(op::STORE_GLOBAL, i, Some(pos));
            }
            Res::Local(sym) => {
                let (cap, slot) = {
                    let s = sym.borrow();
                    (s.captured, s.slot.unwrap())
                };
                self.fb().emit(if cap { op::STORE_CELL } else { op::STORE_LOCAL }, slot, Some(pos));
            }
            Res::Free(i) => {
                self.fb().emit(op::STORE_FREE, i, Some(pos));
            }
            _ => panic!("nome não resolvido: {}", n.name),
        }
    }

    fn store_decl(&mut self, sym: &SymRef, pos: (i64, i64)) {
        let (is_global, cap, slot, name) = {
            let s = sym.borrow();
            (s.is_global, s.captured, s.slot, s.name.clone())
        };
        if is_global {
            let i = self.fb().name(&name);
            self.fb().emit(op::DEFINE_GLOBAL, i, Some(pos));
        } else if cap {
            self.fb().emit(op::STORE_CELL, slot.unwrap(), Some(pos));
        } else {
            self.fb().emit(op::STORE_LOCAL, slot.unwrap(), Some(pos));
        }
    }

    // ------------------------------------------------------------ blocos

    fn block(&mut self, blk: &Block, prologue: Option<&dyn Fn(&mut CodeGen)>) {
        let scope = blk.scope.borrow().clone().unwrap();
        let declarados = scope.borrow().declared.clone();
        for sym in declarados {
            let (is_global, cap, kind, slot) = {
                let s = sym.borrow();
                (s.is_global, s.captured, s.kind.clone(), s.slot)
            };
            if is_global || !cap {
                continue;
            }
            let o = if kind == "parâmetro" { op::BOX_LOCAL } else { op::MAKE_CELL };
            self.fb().emit(o, slot.unwrap(), pos_de(blk.line, blk.col));
        }
        if let Some(p) = prologue {
            p(self);
        }
        for st in &blk.stmts {
            if let StmtK::DefRegistro(r) = &st.k {
                self.record_def(r);
            }
        }
        for st in &blk.stmts {
            if let StmtK::DefFuncao(f) = &st.k {
                let nome = f.name.borrow().clone();
                let co = self.compile_function(f, &nome);
                let i = self.fb().const_obj(Const::Codigo(Rc::new(co)));
                self.fb().emit(op::MAKE_FUNCTION, i, pos_de(f.line, f.col));
                let sym = f.sym.borrow().clone().unwrap();
                self.store_decl(&sym, (f.line, f.col));
            }
        }
        for st in &blk.stmts {
            if matches!(st.k, StmtK::DefFuncao(_) | StmtK::DefRegistro(_)) {
                continue;
            }
            self.fb().pos = (st.line, st.col);
            self.stmt(st);
        }
    }

    // ------------------------------------------------------------ instruções

    fn stmt(&mut self, st: &Stmt) {
        let sp = (st.line, st.col);
        match &st.k {
            StmtK::DefFuncao(_) | StmtK::DefRegistro(_) => {}
            StmtK::Defina(d) => {
                if let ExprK::FuncaoAnonima(f) = &d.value.k {
                    if *f.name.borrow() == "<anônima>" {
                        *f.name.borrow_mut() = d.name.clone();
                    }
                }
                self.expr(&d.value);
                let spec = d.spec.borrow().clone();
                if spec.is_some() {
                    let what = if d.constant { "a constante" } else { "a variável" };
                    let tc = TypeCheck { spec: spec_de(&spec).unwrap(), label: format!("{} '{}'", what, d.name) };
                    let i = self.fb().const_obj(Const::Tipo(Rc::new(tc)));
                    self.fb().emit(op::CHECK_TYPE, i, pos_de(d.value.line, d.value.col));
                }
                let sym = d.sym.borrow().clone().unwrap();
                self.store_decl(&sym, sp);
            }
            StmtK::Atribuicao(a) => self.atribuicao(a, sp),
            StmtK::Se { branches, else_block } => {
                let mut ends = Vec::new();
                let last = branches.len() - 1;
                for (i, (cond, blk)) in branches.iter().enumerate() {
                    self.expr(cond);
                    let jf = self.fb().emit(op::JUMP_IF_FALSE, 0, pos_de(cond.line, cond.col));
                    self.block(blk, None);
                    if i < last || else_block.is_some() {
                        let j = self.fb().emit(op::JUMP, 0, None);
                        ends.push(j);
                    }
                    self.fb().patch(jf, None);
                }
                if let Some(eb) = else_block {
                    self.block(eb, None);
                }
                for j in ends {
                    self.fb().patch(j, None);
                }
            }
            StmtK::Enquanto { cond, body } => {
                let start = self.fb().here();
                self.expr(cond);
                let jf = self.fb().emit(op::JUMP_IF_FALSE, 0, pos_de(cond.line, cond.col));
                let td = self.fb().try_depth;
                self.fb().loops.push(LoopInfo { continue_target: start, try_depth: td, breaks: Vec::new() });
                self.block(body, None);
                let lp = self.fb().loops.pop().unwrap();
                self.fb().emit(op::JUMP, start, None);
                self.fb().patch(jf, None);
                for j in lp.breaks {
                    self.fb().patch(j, None);
                }
            }
            StmtK::ParaCada { var1, var2, iterable, body } => {
                self.expr(iterable);
                let two = var2.is_some();
                self.fb().emit(op::ITER_PREPARE, if two { 1 } else { 0 }, pos_de(iterable.line, iterable.col));
                let prologue = |g: &mut CodeGen| {
                    if let Some(v2) = var2 {
                        let s = v2.sym.borrow().clone().unwrap();
                        g.store_decl(&s, (v2.line, v2.col));
                    }
                    let s = var1.sym.borrow().clone().unwrap();
                    g.store_decl(&s, (var1.line, var1.col));
                };
                self.iterator_loop(sp, two, body, &prologue);
            }
            StmtK::ParaIntervalo { var, start, end, step, body } => {
                self.expr(start);
                self.expr(end);
                if let Some(s) = step {
                    self.expr(s);
                }
                self.fb().emit(op::RANGE_PREPARE, if step.is_some() { 1 } else { 0 }, Some(sp));
                let prologue = |g: &mut CodeGen| {
                    let s = var.sym.borrow().clone().unwrap();
                    g.store_decl(&s, (var.line, var.col));
                };
                self.iterator_loop(sp, false, body, &prologue);
            }
            StmtK::Repita { count, body } => {
                self.expr(count);
                self.fb().emit(op::REPEAT_PREPARE, 0, pos_de(count.line, count.col));
                let prologue = |g: &mut CodeGen| {
                    g.fb().emit(op::POP, 0, None);
                };
                self.iterator_loop(sp, false, body, &prologue);
            }
            StmtK::Tente { body, err_var, handler } => {
                let setup = self.fb().emit(op::SETUP_TRY, 0, Some(sp));
                self.fb().try_depth += 1;
                self.block(body, None);
                self.fb().try_depth -= 1;
                self.fb().emit(op::POP_TRY, 0, None);
                let jump = self.fb().emit(op::JUMP, 0, None);
                self.fb().patch(setup, None);
                let prologue = |g: &mut CodeGen| match err_var {
                    Some(v) => {
                        let s = v.sym.borrow().clone().unwrap();
                        g.store_decl(&s, (v.line, v.col));
                    }
                    None => {
                        g.fb().emit(op::POP, 0, None);
                    }
                };
                self.block(handler, Some(&prologue));
                self.fb().patch(jump, None);
            }
            StmtK::Importe(i) => {
                self.fb().emit(op::IMPORT_MODULE, i.module_index.get().max(0) as usize, Some(sp));
                if let Some(a) = &i.alias {
                    let s = a.sym.borrow().clone().unwrap();
                    self.store_decl(&s, (a.line, a.col));
                    return;
                }
                for v in &i.names {
                    self.fb().emit(op::DUP, 0, None);
                    let n = self.fb().name(&v.name);
                    self.fb().emit(op::GET_FIELD, n, pos_de(v.line, v.col));
                    let s = v.sym.borrow().clone().unwrap();
                    self.store_decl(&s, (v.line, v.col));
                }
                self.fb().emit(op::POP, 0, None);
            }
            StmtK::Mostre(vs) => {
                for v in vs {
                    self.expr(v);
                }
                self.fb().emit(op::PRINT, vs.len(), Some(sp));
            }
            StmtK::Retorne(v) => {
                match v {
                    Some(e) => self.expr(e),
                    None => {
                        let c = self.fb().const_nulo();
                        self.fb().emit(op::CONST, c, Some(sp));
                    }
                }
                self.fb().emit(op::RETURN, 0, Some(sp));
            }
            StmtK::Pare => {
                let (td, ltd) = {
                    let fb = self.fb();
                    (fb.try_depth, fb.loops.last().unwrap().try_depth)
                };
                for _ in 0..(td - ltd) {
                    self.fb().emit(op::POP_TRY, 0, None);
                }
                let j = self.fb().emit(op::JUMP, 0, Some(sp));
                self.fb().loops.last_mut().unwrap().breaks.push(j);
            }
            StmtK::Continue => {
                let (td, ltd, alvo) = {
                    let fb = self.fb();
                    let l = fb.loops.last().unwrap();
                    (fb.try_depth, l.try_depth, l.continue_target)
                };
                for _ in 0..(td - ltd) {
                    self.fb().emit(op::POP_TRY, 0, None);
                }
                self.fb().emit(op::JUMP, alvo, Some(sp));
            }
            StmtK::Lance(v) => {
                self.expr(v);
                self.fb().emit(op::RAISE, 0, Some(sp));
            }
            StmtK::ExprStmt { expr, repl_print } => {
                self.expr(expr);
                self.fb().emit(if repl_print.get() { op::PRINT_REPL } else { op::POP }, 0, Some(sp));
            }
        }
    }

    fn iterator_loop(&mut self, sp: (i64, i64), two: bool, body: &Block, prologue: &dyn Fn(&mut CodeGen)) {
        let start = self.fb().here();
        let fi = self.fb().emit(if two { op::FOR_ITER2 } else { op::FOR_ITER }, 0, Some(sp));
        let td = self.fb().try_depth;
        self.fb().loops.push(LoopInfo { continue_target: start, try_depth: td, breaks: Vec::new() });
        self.block(body, Some(prologue));
        let lp = self.fb().loops.pop().unwrap();
        self.fb().emit(op::JUMP, start, None);
        if !lp.breaks.is_empty() {
            for j in lp.breaks {
                self.fb().patch(j, None);
            }
            self.fb().emit(op::POP, 0, None);
        }
        self.fb().patch(fi, None);
    }

    fn atribuicao(&mut self, st: &Atribuicao, sp: (i64, i64)) {
        let binop = if st.op != "=" { Some(binary_op(&st.op[..st.op.len() - 1])) } else { None };
        let t = &st.target;
        match &t.k {
            ExprK::Nome(n) => {
                if let Some(b) = binop {
                    self.load(n, (t.line, t.col));
                    self.expr(&st.value);
                    self.fb().emit(b, 0, Some(sp));
                } else {
                    self.expr(&st.value);
                }
                let spec = st.spec.borrow().clone();
                if spec.is_some() {
                    let tc = TypeCheck { spec: spec_de(&spec).unwrap(), label: format!("a variável '{}'", n.name) };
                    let i = self.fb().const_obj(Const::Tipo(Rc::new(tc)));
                    self.fb().emit(op::CHECK_TYPE, i, pos_de(st.value.line, st.value.col));
                }
                self.store_res(n, (t.line, t.col));
            }
            ExprK::Indice { obj, index } => {
                match binop {
                    None => {
                        self.expr(obj);
                        self.expr(index);
                        self.expr(&st.value);
                    }
                    Some(b) if matches!(obj.k, ExprK::Nome(_)) && matches!(index.k, ExprK::Nome(_)) => {
                        // nomes simples: ler cada um de novo dá o mesmo valor (as duas leituras vêm
                        // antes do valor da direita, como com as temporárias)
                        self.expr(obj);
                        self.expr(index);
                        self.expr(obj);
                        self.expr(index);
                        self.fb().emit(op::INDEX, 0, pos_de(t.line, t.col));
                        self.expr(&st.value);
                        self.fb().emit(b, 0, Some(sp));
                    }
                    Some(b) => {
                        let a = self.fb().temp();
                        let bb = self.fb().temp();
                        self.expr(obj);
                        self.fb().emit(op::STORE_LOCAL, a, None);
                        self.expr(index);
                        self.fb().emit(op::STORE_LOCAL, bb, None);
                        self.fb().emit(op::LOAD_LOCAL, a, None);
                        self.fb().emit(op::LOAD_LOCAL, bb, None);
                        self.fb().emit(op::LOAD_LOCAL, a, None);
                        self.fb().emit(op::LOAD_LOCAL, bb, None);
                        self.fb().emit(op::INDEX, 0, pos_de(t.line, t.col));
                        self.expr(&st.value);
                        self.fb().emit(b, 0, Some(sp));
                    }
                }
                self.fb().emit(op::STORE_INDEX, 0, pos_de(t.line, t.col));
            }
            ExprK::Campo(c) => {
                let name = self.fb().name(&c.name);
                match binop {
                    None => {
                        self.expr(&c.obj);
                        self.expr(&st.value);
                    }
                    Some(b) if matches!(c.obj.k, ExprK::Nome(_)) => {
                        // nome simples: lido duas vezes, antes do valor da direita (como com a temporária)
                        self.expr(&c.obj);
                        self.expr(&c.obj);
                        self.fb().emit(op::GET_FIELD, name, pos_de(t.line, t.col));
                        self.expr(&st.value);
                        self.fb().emit(b, 0, Some(sp));
                    }
                    Some(b) => {
                        let a = self.fb().temp();
                        self.expr(&c.obj);
                        self.fb().emit(op::STORE_LOCAL, a, None);
                        self.fb().emit(op::LOAD_LOCAL, a, None);
                        self.fb().emit(op::LOAD_LOCAL, a, None);
                        self.fb().emit(op::GET_FIELD, name, pos_de(t.line, t.col));
                        self.expr(&st.value);
                        self.fb().emit(b, 0, Some(sp));
                    }
                }
                self.fb().emit(op::SET_FIELD, name, pos_de(t.line, t.col));
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ expressões

    fn expr(&mut self, e: &Expr) {
        let p = pos_de(e.line, e.col);
        match &e.k {
            ExprK::Literal(l) => {
                let i = self.fb().const_lit(l);
                self.fb().emit(op::CONST, i, p);
            }
            ExprK::TextoInterpolado(parts) => {
                for part in parts {
                    match part {
                        ParteExpr::Texto(s) => {
                            let i = self.fb().const_texto(s);
                            self.fb().emit(op::CONST, i, p);
                        }
                        ParteExpr::Expr(x) => self.expr(x),
                    }
                }
                self.fb().emit(op::BUILD_STRING, parts.len(), p);
            }
            ExprK::Nome(n) => self.load(n, (e.line, e.col)),
            ExprK::ListaLit(es) => {
                for x in es {
                    self.expr(x);
                }
                self.fb().emit(op::BUILD_LIST, es.len(), p);
            }
            ExprK::MapaLit(pares) => {
                for (k, v) in pares {
                    self.expr(k);
                    self.expr(v);
                }
                self.fb().emit(op::BUILD_MAP, pares.len(), p);
            }
            ExprK::Binario { op: o, left, right } => {
                self.expr(left);
                self.expr(right);
                self.fb().emit(binary_op(o), 0, p);
            }
            ExprK::Unario { op: o, operand } => {
                self.expr(operand);
                let c = match o.as_str() {
                    "-" => op::NEG,
                    "+" => op::POS,
                    _ => op::NOT,
                };
                self.fb().emit(c, 0, p);
            }
            ExprK::SeNulo { left, right } => {
                self.expr(left);
                self.fb().emit(op::DUP, 0, p);
                let n = self.fb().const_nulo();
                self.fb().emit(op::CONST, n, p);
                self.fb().emit(op::EQ, 0, p);
                let j = self.fb().emit(op::JUMP_IF_FALSE, 0, p);
                self.fb().emit(op::POP, 0, p);
                self.expr(right);
                self.fb().patch(j, None);
            }
            ExprK::Logico { op: o, left, right } => {
                self.expr(left);
                let j = self.fb().emit(if o == "e" { op::JUMP_IF_FALSE_KEEP } else { op::JUMP_IF_TRUE_KEEP }, 0, pos_de(left.line, left.col));
                self.expr(right);
                self.fb().emit(op::CHECK_BOOL, if o == "e" { 1 } else { 2 }, pos_de(right.line, right.col));
                self.fb().patch(j, None);
            }
            ExprK::Comparacao { ops, operands, op_positions } => {
                self.expr(&operands[0]);
                let mut ends = Vec::new();
                let last = ops.len() - 1;
                for (i, o) in ops.iter().enumerate() {
                    self.expr(&operands[i + 1]);
                    let pos = Some(op_positions[i]);
                    if i < last {
                        let tmp = self.fb().temp();
                        self.fb().emit(op::DUP, 0, None);
                        self.fb().emit(op::STORE_LOCAL, tmp, None);
                        self.fb().emit(compare_op(o), 0, pos);
                        let j = self.fb().emit(op::JUMP_IF_FALSE_KEEP, 0, None);
                        ends.push(j);
                        self.fb().emit(op::LOAD_LOCAL, tmp, None);
                    } else {
                        self.fb().emit(compare_op(o), 0, pos);
                    }
                }
                for j in ends {
                    self.fb().patch(j, None);
                }
            }
            ExprK::Chamada { callee, args, kwargs } => {
                self.expr(callee);
                for a in args {
                    self.expr(a);
                }
                if !kwargs.is_empty() {
                    for k in kwargs {
                        self.expr(&k.value);
                    }
                    let info = CallInfo { npos: args.len(), names: kwargs.iter().map(|k| k.name.clone()).collect() };
                    let i = self.fb().const_obj(Const::Chamada(Rc::new(info)));
                    self.fb().emit(op::CALL_KW, i, p);
                    return;
                }
                self.fb().emit(op::CALL, args.len(), p);
            }
            ExprK::SeExpr { cond, then, otherwise } => {
                self.expr(cond);
                let jf = self.fb().emit(op::JUMP_IF_FALSE, 0, pos_de(cond.line, cond.col));
                self.expr(then);
                let end = self.fb().emit(op::JUMP, 0, None);
                self.fb().patch(jf, None);
                self.expr(otherwise);
                self.fb().patch(end, None);
            }
            ExprK::Indice { obj, index } => {
                self.expr(obj);
                self.expr(index);
                self.fb().emit(op::INDEX, 0, p);
            }
            ExprK::Campo(c) => {
                self.expr(&c.obj);
                let n = self.fb().name(&c.name);
                self.fb().emit(op::GET_FIELD, n, p);
            }
            ExprK::FuncaoAnonima(f) => {
                let nome = f.name.borrow().clone();
                let co = self.compile_function(f, &nome);
                let i = self.fb().const_obj(Const::Codigo(Rc::new(co)));
                self.fb().emit(op::MAKE_FUNCTION, i, p);
            }
        }
    }
}

fn binary_op(o: &str) -> u32 {
    match o {
        "+" => op::ADD,
        "-" => op::SUB,
        "*" => op::MUL,
        "/" => op::DIV,
        "//" => op::IDIV,
        "%" => op::MOD,
        _ => op::POW,
    }
}

fn compare_op(o: &str) -> u32 {
    match o {
        "==" => op::EQ,
        "!=" => op::NE,
        "<" => op::LT,
        "<=" => op::LE,
        ">" => op::GT,
        ">=" => op::GE,
        _ => op::IN,
    }
}
