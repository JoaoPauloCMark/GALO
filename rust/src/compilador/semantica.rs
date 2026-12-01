//! Análise semântica da GALO.
//!
//! Resolução de nomes e escopos de bloco; uso antes da definição, redefinição e ocultação de
//! nomes; variáveis capturadas por funções internas (closures); constantes, aridade de
//! chamadas e `retorne`/`pare`; inferência de tipos conservadora (acusa apenas erros certos).
//! O resultado é a própria AST anotada, consumida pelo gerador de bytecode.

use super::ast::*;
use super::modulos::{Carregador, ModuleInfo};
use super::tipos::{self as T, TipoSet};
use crate::erros::{GaloErro, Tipo};
use crate::nomes::canonico;
use crate::valores::{describe_spec, describe_types, Nativa, Valor};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

pub type SymRef = Rc<RefCell<Simbolo>>;
pub type CtxRef = Rc<RefCell<FuncCtx>>;
pub type EscopoRef = Rc<RefCell<Escopo>>;

thread_local! {
    static PROXIMO_ID: Cell<usize> = const { Cell::new(1) };
}

fn novo_id() -> usize {
    PROXIMO_ID.with(|c| {
        let v = c.get();
        c.set(v + 1);
        v
    })
}

pub struct Simbolo {
    pub id: usize,
    pub name: String,
    pub key: String,
    /// "variável" | "constante" | "função" | "parâmetro" | "interna" | "registro" | "módulo"
    pub kind: String,
    pub typ: Option<TipoSet>,
    pub slot: Option<usize>,
    pub is_global: bool,
    pub captured: bool,
    pub ctx: Option<CtxRef>,
    pub line: Option<i64>,
    pub col: Option<i64>,
    pub params: Option<Vec<Option<TipoSet>>>,
    pub param_names: Option<Vec<String>>,
    pub ret: Option<TipoSet>,
    pub value_type: Option<TipoSet>,
    pub session: bool,
    pub native: Option<Rc<Nativa>>,
    pub param_keys: Option<Vec<String>>,
    pub required: usize,
    pub fields: Option<Vec<(String, String, Option<TipoSet>, bool)>>,
    pub methods: Option<Vec<(String, SymRef)>>,
    pub imported: bool,
    pub module: Option<Rc<ModuleInfo>>,
}

impl Simbolo {
    pub fn novo(name: &str, key: &str, kind: &str, line: Option<i64>, col: Option<i64>, typ: Option<TipoSet>) -> Simbolo {
        Simbolo {
            id: novo_id(),
            name: name.into(),
            key: key.into(),
            kind: kind.into(),
            typ,
            slot: None,
            is_global: false,
            captured: false,
            ctx: None,
            line,
            col,
            params: None,
            param_names: None,
            ret: None,
            value_type: None,
            session: false,
            native: None,
            param_keys: None,
            required: 0,
            fields: None,
            methods: None,
            imported: false,
            module: None,
        }
    }

    /// Tipo conhecido em tempo de compilação (None = desconhecido).
    pub fn static_type(&self) -> Option<TipoSet> {
        match self.kind.as_str() {
            "função" => Some(T::t_func()),
            "registro" => Some(T::t_tipo()),
            "módulo" => Some(T::t_modulo()),
            "interna" => self.value_type.clone(),
            "constante" => {
                if self.typ.is_some() {
                    self.typ.clone()
                } else {
                    self.value_type.clone()
                }
            }
            _ => self.typ.clone(),
        }
    }

    pub fn metodo(&self, key: &str) -> Option<SymRef> {
        self.methods.as_ref()?.iter().find(|(k, _)| k == key).map(|(_, s)| s.clone())
    }
}

pub struct FuncCtx {
    pub parent: Option<CtxRef>,
    pub name: String,
    pub is_module: bool,
    pub nlocals: usize,
    pub local_names: Vec<String>,
    pub freevars: Vec<(SymRef, (u8, usize))>,
    pub free_map: HashMap<usize, usize>,
    pub return_type: Option<TipoSet>,
    pub has_return_type: bool,
    pub loop_depth: i64,
}

impl FuncCtx {
    pub fn novo(parent: Option<CtxRef>, name: &str, is_module: bool) -> CtxRef {
        Rc::new(RefCell::new(FuncCtx {
            parent,
            name: name.into(),
            is_module,
            nlocals: 0,
            local_names: Vec::new(),
            freevars: Vec::new(),
            free_map: HashMap::new(),
            return_type: None,
            has_return_type: false,
            loop_depth: 0,
        }))
    }
}

pub fn new_slot(ctx: &CtxRef, name: &str) -> usize {
    let mut c = ctx.borrow_mut();
    let slot = c.nlocals;
    c.nlocals += 1;
    c.local_names.push(name.to_string());
    slot
}

pub enum Pendente {
    Funcao(Rc<Funcao>, EscopoRef),
    Construtor(Rc<DefRegistro>, EscopoRef),
}

pub struct Escopo {
    pub parent: Option<EscopoRef>,
    pub ctx: CtxRef,
    pub kind: &'static str,
    pub symbols: HashMap<String, SymRef>,
    pub ordem: Vec<String>,
    pub later: HashMap<String, i64>,
    pub pending: VecDeque<Pendente>,
    pub declared: Vec<SymRef>,
}

impl Escopo {
    pub fn novo(parent: Option<EscopoRef>, ctx: CtxRef, kind: &'static str) -> EscopoRef {
        Rc::new(RefCell::new(Escopo {
            parent,
            ctx,
            kind,
            symbols: HashMap::new(),
            ordem: Vec::new(),
            later: HashMap::new(),
            pending: VecDeque::new(),
            declared: Vec::new(),
        }))
    }
    fn inserir(&mut self, key: &str, sym: SymRef) {
        if self.symbols.insert(key.to_string(), sym).is_none() {
            self.ordem.push(key.to_string());
        }
    }
}

fn gender(kind: &str) -> &'static str {
    if kind == "variável" || kind == "constante" || kind == "função" {
        "a"
    } else {
        "o"
    }
}

pub fn always_returns(stmts: &[Stmt]) -> bool {
    for st in stmts {
        match &st.k {
            StmtK::Retorne(_) | StmtK::Lance(_) => return true,
            StmtK::Se { branches, else_block: Some(eb) } => {
                if branches.iter().all(|(_, b)| always_returns(&b.stmts)) && always_returns(&eb.stmts) {
                    return true;
                }
            }
            StmtK::Tente { body, handler, .. } => {
                if always_returns(&body.stmts) && always_returns(&handler.stmts) {
                    return true;
                }
            }
            StmtK::Enquanto { cond, body } => {
                if let ExprK::Literal(Lit::Bool(true)) = &cond.k {
                    if !has_break(&body.stmts) {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

fn has_break(stmts: &[Stmt]) -> bool {
    for st in stmts {
        match &st.k {
            StmtK::Pare => return true,
            StmtK::Se { branches, else_block } => {
                if branches.iter().any(|(_, b)| has_break(&b.stmts)) {
                    return true;
                }
                if let Some(eb) = else_block {
                    if has_break(&eb.stmts) {
                        return true;
                    }
                }
            }
            StmtK::Tente { body, handler, .. } => {
                if has_break(&body.stmts) || has_break(&handler.stmts) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn tt(t: &Option<TipoSet>) -> Vec<String> {
    T::spec_tuple(t).unwrap_or_default()
}

fn dt(t: &Option<TipoSet>) -> String {
    let v = tt(t);
    let r: Vec<&str> = v.iter().map(|s| s.as_str()).collect();
    describe_types(&r)
}

fn ds(t: &Option<TipoSet>) -> String {
    describe_spec(&tt(t))
}

fn primeiro_ordenado(t: &TipoSet) -> String {
    t.iter().next().cloned().unwrap_or_default()
}

/// Tipo estático de um valor literal.
pub fn tipo_do_literal(l: &Lit) -> Option<TipoSet> {
    Some(match l {
        Lit::Nulo => T::t_nulo(),
        Lit::Bool(_) => T::t_bool(),
        Lit::Int(_) => T::t_int(),
        Lit::Dec(_) => T::t_dec(),
        Lit::Texto(_) => T::t_texto(),
    })
}

fn tipo_do_valor(v: &Valor) -> Option<TipoSet> {
    match v {
        Valor::Bool(_) => Some(T::t_bool()),
        Valor::Int(_) | Valor::Grande(_) => Some(T::t_int()),
        Valor::Dec(_) => Some(T::t_dec()),
        Valor::Texto(_) => Some(T::t_texto()),
        Valor::Nulo => Some(T::t_nulo()),
        _ => None,
    }
}

pub struct Analisador {
    pub filename: Option<String>,
    pub repl: bool,
    pub loader: Option<Rc<RefCell<Carregador>>>,
    pub module_dir: Option<String>,
    pub record_syms: HashMap<String, SymRef>,
    pub record_ordem: Vec<String>,
    pub session_symbols: Vec<(String, SymRef)>,
    pub errors: Vec<GaloErro>,
    pub warnings: Vec<GaloErro>,
    pub scope: Option<EscopoRef>,
    pub ctx: Option<CtxRef>,
    pub new_globals: Vec<(String, SymRef)>,
    builtin_symbols: HashMap<String, SymRef>,
    builtins: Rc<crate::valores::Mapa_<String, Valor>>,
}

impl Analisador {
    pub fn novo(filename: Option<&str>, repl: bool, session: Vec<(String, SymRef)>, loader: Option<Rc<RefCell<Carregador>>>, module_dir: Option<&str>) -> Analisador {
        Analisador {
            filename: filename.map(|s| s.to_string()),
            repl,
            loader,
            module_dir: module_dir.map(|s| s.to_string()),
            record_syms: HashMap::new(),
            record_ordem: Vec::new(),
            session_symbols: session,
            errors: Vec::new(),
            warnings: Vec::new(),
            scope: None,
            ctx: None,
            new_globals: Vec::new(),
            builtin_symbols: HashMap::new(),
            builtins: crate::stdlib::builtins(),
        }
    }

    fn scope(&self) -> EscopoRef {
        self.scope.clone().unwrap()
    }
    fn ctx(&self) -> CtxRef {
        self.ctx.clone().unwrap()
    }

    // ------------------------------------------------------------ diagnósticos

    pub fn error(&mut self, code: &str, message: impl Into<String>, line: i64, col: i64, length: i64, suggestion: Option<String>) {
        let mut e = GaloErro::novo(Tipo::Semantico, code, message);
        e.line = Some(line);
        e.col = Some(col);
        e.length = length.max(1);
        e.suggestion = suggestion;
        e.file = self.filename.clone();
        self.errors.push(e);
    }

    fn warn(&mut self, code: &str, message: impl Into<String>, line: i64, col: i64, length: i64, suggestion: Option<String>) {
        let mut e = GaloErro::novo(Tipo::Aviso, code, message);
        e.line = Some(line);
        e.col = Some(col);
        e.length = length.max(1);
        e.suggestion = suggestion;
        e.file = self.filename.clone();
        self.warnings.push(e);
    }

    fn registrar_global(&mut self, key: &str, sym: SymRef) {
        if let Some(e) = self.new_globals.iter_mut().find(|(k, _)| k == key) {
            e.1 = sym;
        } else {
            self.new_globals.push((key.to_string(), sym));
        }
    }

    fn registrar_registro(&mut self, name: &str, sym: SymRef) {
        if self.record_syms.insert(name.to_string(), sym).is_none() {
            self.record_ordem.push(name.to_string());
        }
    }

    // ------------------------------------------------------------ entrada

    /// Analisa o programa; Err((erros, avisos)) se houver erros.
    pub fn analyze(&mut self, prog: &Programa) -> Result<Vec<GaloErro>, (Vec<GaloErro>, Vec<GaloErro>)> {
        let ctx = FuncCtx::novo(None, "<programa>", true);
        let g = Escopo::novo(None, ctx.clone(), "global");
        for (key, sym) in self.session_symbols.clone() {
            sym.borrow_mut().session = true;
            g.borrow_mut().inserir(&key, sym.clone());
            if sym.borrow().kind == "registro" {
                let n = sym.borrow().name.clone();
                self.registrar_registro(&n, sym.clone());
            }
        }
        self.scope = Some(g.clone());
        self.ctx = Some(ctx.clone());
        self.visit_block(&prog.body, Some(g.clone()), &[]);
        *prog.ctx.borrow_mut() = Some(ctx);
        *prog.global_scope.borrow_mut() = Some(g);
        self.errors.sort_by_key(|e| (e.line.unwrap_or(0), e.col.unwrap_or(0)));
        self.warnings.sort_by_key(|e| (e.line.unwrap_or(0), e.col.unwrap_or(0)));
        if !self.errors.is_empty() {
            return Err((std::mem::take(&mut self.errors), std::mem::take(&mut self.warnings)));
        }
        Ok(std::mem::take(&mut self.warnings))
    }

    // ------------------------------------------------------------ tipos

    pub fn resolve_type(&mut self, annot: &Option<TypeAnnot>) -> Option<TipoSet> {
        let annot = annot.as_ref()?;
        let mut result = TipoSet::new();
        for (name, key) in annot.names.iter().zip(annot.keys.iter()) {
            let rec = self.lookup(key);
            if !T::eh_nome_de_tipo(key) {
                if let Some(r) = &rec {
                    if r.borrow().kind == "registro" {
                        result.insert(r.borrow().name.clone());
                        continue;
                    }
                }
                let opcoes: Vec<String> = T::TYPE_NAMES.iter().map(|s| s.to_string()).collect();
                let close = crate::difflib::get_close_matches(key, &opcoes, 1, 0.6);
                let hint = match close.first() {
                    Some(c) => {
                        let idx = T::TYPE_NAMES.iter().position(|t| t == c).unwrap();
                        format!("Você quis dizer '{}'?\n", T::DISPLAY_TYPE_NAMES[idx])
                    }
                    None => String::new(),
                };
                let mut records: Vec<String> = self.record_syms.keys().cloned().collect();
                records.sort();
                let mut todos: Vec<String> = T::DISPLAY_TYPE_NAMES.iter().map(|s| s.to_string()).collect();
                todos.extend(records);
                self.error(
                    "G211",
                    format!("Tipo desconhecido: '{}'.", name),
                    annot.line,
                    annot.col,
                    name.chars().count() as i64,
                    Some(format!("{}Tipos disponíveis: {}.", hint, todos.join(", "))),
                );
                return None;
            }
            match T::type_name_spec(key).unwrap() {
                None => return None,
                Some(s) => result.extend(s),
            }
        }
        Some(result)
    }

    fn lookup(&self, key: &str) -> Option<SymRef> {
        let mut s = self.scope.clone();
        while let Some(sc) = s {
            if let Some(sym) = sc.borrow().symbols.get(key) {
                return Some(sym.clone());
            }
            s = sc.borrow().parent.clone();
        }
        None
    }

    fn single_record(&self, t: &Option<TipoSet>) -> Option<SymRef> {
        let t = t.as_ref()?;
        if t.len() == 1 {
            let name = t.iter().next().unwrap();
            return self.record_syms.get(name).cloned();
        }
        None
    }

    // ------------------------------------------------------------ declarações

    pub fn declare(&mut self, name: &str, key: &str, kind: &str, line: i64, col: i64, typ: Option<TipoSet>) -> SymRef {
        let scope = self.scope();
        scope.borrow_mut().later.remove(key);
        let existing = scope.borrow().symbols.get(key).cloned();
        let nlen = name.chars().count() as i64;
        if let Some(ex) = existing {
            let (session, ekind, ename, eline) = {
                let e = ex.borrow();
                (e.session, e.kind.clone(), e.name.clone(), e.line)
            };
            if !(self.repl && scope.borrow().kind == "global" && session) {
                let what = match ekind.as_str() {
                    "função" => "A função",
                    "parâmetro" => "O parâmetro",
                    "constante" => "A constante",
                    _ => "A variável",
                };
                let mut suggestion = format!("Para alterar o valor, use: {} = novo_valor\nPara criar outro valor, escolha um nome diferente.", name);
                if ekind == "função" || ekind == "constante" || ekind == "parâmetro" || kind == "função" {
                    suggestion = "Escolha um nome diferente.".into();
                }
                self.error(
                    "G203",
                    format!("{} '{}' já foi definid{} neste escopo (linha {}).", what, ename, gender(&ekind), eline.map(|l| l.to_string()).unwrap_or("None".into())),
                    line,
                    col,
                    nlen,
                    Some(suggestion),
                );
                return ex;
            }
        } else {
            let ctx = scope.borrow().ctx.clone();
            let mut s = scope.borrow().parent.clone();
            while let Some(sc) = s {
                if !Rc::ptr_eq(&sc.borrow().ctx, &ctx) {
                    break;
                }
                let other = sc.borrow().symbols.get(key).cloned();
                if let Some(o) = other {
                    if !(self.repl && o.borrow().session) {
                        let (oname, okind, oline) = {
                            let ob = o.borrow();
                            (ob.name.clone(), ob.kind.clone(), ob.line)
                        };
                        self.error(
                            "G204",
                            format!(
                                "Já existe '{}' (definid{} na linha {}) visível neste ponto.",
                                oname,
                                gender(&okind),
                                oline.map(|l| l.to_string()).unwrap_or("None".into())
                            ),
                            line,
                            col,
                            nlen,
                            Some(format!(
                                "Dentro de uma mesma função, um bloco interno não pode criar outro valor com o mesmo nome.\nPara alterar o valor existente, use: {} = ...\nPara criar um novo, escolha outro nome.",
                                name
                            )),
                        );
                        return o;
                    }
                }
                s = sc.borrow().parent.clone();
            }
        }
        let sym = Rc::new(RefCell::new(Simbolo::novo(name, key, kind, Some(line), Some(col), typ)));
        let ctx = self.ctx();
        let is_global = scope.borrow().kind == "global";
        {
            let mut s = sym.borrow_mut();
            s.ctx = Some(ctx.clone());
            s.is_global = is_global;
        }
        if !is_global {
            let slot = new_slot(&ctx, name);
            sym.borrow_mut().slot = Some(slot);
        } else {
            self.registrar_global(key, sym.clone());
            if self.builtins.contains_key(key) {
                self.warn(
                    "A201",
                    format!("O nome '{}' esconde a função interna de mesmo nome.", name),
                    line,
                    col,
                    nlen,
                    Some(format!("A partir daqui, '{}' se refere ao seu valor e a função interna deixa de estar acessível. Considere outro nome.", name)),
                );
            }
        }
        scope.borrow_mut().inserir(key, sym.clone());
        scope.borrow_mut().declared.push(sym.clone());
        sym
    }

    fn check_param_order(&mut self, params: &[Rc<Param>], what: &str) -> usize {
        let mut seen_default: Option<String> = None;
        let mut required = 0;
        for p in params {
            if p.default.is_some() {
                seen_default = Some(p.name.clone());
            } else if let Some(sd) = &seen_default {
                self.error(
                    "G223",
                    format!("O {} '{}' não tem valor padrão, mas vem depois de '{}', que tem.", what, p.name, sd),
                    p.line,
                    p.col,
                    p.name.chars().count() as i64,
                    Some(format!("Coloque os {}s com valor padrão por último.", what)),
                );
            } else {
                required += 1;
            }
        }
        required
    }

    fn fill_signature(sym: &SymRef, params: &[Rc<Param>], specs: Vec<Option<TipoSet>>, ret: Option<TipoSet>) {
        let mut s = sym.borrow_mut();
        s.params = Some(specs);
        s.param_names = Some(params.iter().map(|p| p.name.clone()).collect());
        s.param_keys = Some(params.iter().map(|p| p.key.clone()).collect());
        s.required = params.iter().filter(|p| p.default.is_none()).count();
        s.ret = ret;
    }

    fn declare_function(&mut self, node: &Rc<Funcao>) -> SymRef {
        let params = node.params.borrow().clone();
        let specs: Vec<Option<TipoSet>> = params.iter().map(|p| self.resolve_type(&p.typ)).collect();
        *node.param_specs.borrow_mut() = specs.clone();
        let ret_spec = self.resolve_type(&node.ret);
        *node.ret_spec.borrow_mut() = ret_spec.clone();
        self.check_param_order(&params, "parâmetro");
        let sym = self.declare(&node.name.borrow(), &node.key, "função", node.name_line, node.name_col, None);
        if sym.borrow().kind == "função" {
            Self::fill_signature(&sym, &params, specs, if node.ret.is_some() { ret_spec } else { None });
        }
        let sc = self.scope();
        sc.borrow_mut().pending.push_back(Pendente::Funcao(node.clone(), sc.clone()));
        sym
    }

    fn declare_record_name(&mut self, node: &Rc<DefRegistro>) -> SymRef {
        if self.scope().borrow().kind != "global" {
            self.error(
                "G224",
                "Registros só podem ser definidos no nível principal do arquivo.",
                node.line,
                node.col,
                8,
                Some("Mova o 'registro' para fora de funções e blocos.".into()),
            );
        }
        if T::eh_nome_de_tipo(&node.key) || node.key == "tipo" || node.key == "modulo" {
            self.error(
                "G226",
                format!("'{}' é o nome de um tipo da linguagem e não pode nomear um registro.", node.name),
                node.name_line,
                node.name_col,
                node.name.chars().count() as i64,
                Some("Escolha outro nome, de preferência com inicial maiúscula.".into()),
            );
        }
        let sym = self.declare(&node.name, &node.key, "registro", node.name_line, node.name_col, None);
        if sym.borrow().kind == "registro" {
            self.registrar_registro(&node.name, sym.clone());
        }
        sym
    }

    fn declare_record_members(&mut self, node: &Rc<DefRegistro>) {
        let Some(sym) = node.sym.borrow().clone() else { return };
        if sym.borrow().kind != "registro" {
            return;
        }
        let mut seen: Vec<String> = Vec::new();
        for f in &node.fields {
            if seen.contains(&f.key) {
                self.error(
                    "G216",
                    format!("O campo '{}' aparece mais de uma vez no registro '{}'.", f.name, node.name),
                    f.line,
                    f.col,
                    f.name.chars().count() as i64,
                    None,
                );
            }
            seen.push(f.key.clone());
            let spec = self.resolve_type(&f.typ);
            *f.spec.borrow_mut() = spec;
        }
        self.check_param_order(&node.fields, "campo");
        let fields: Vec<(String, String, Option<TipoSet>, bool)> =
            node.fields.iter().map(|f| (f.name.clone(), f.key.clone(), f.spec.borrow().clone(), f.default.is_some())).collect();
        sym.borrow_mut().fields = Some(fields);
        let specs: Vec<Option<TipoSet>> = node.fields.iter().map(|f| f.spec.borrow().clone()).collect();
        let mut ret = TipoSet::new();
        ret.insert(node.name.clone());
        Self::fill_signature(&sym, &node.fields, specs, Some(ret));
        sym.borrow_mut().methods = Some(Vec::new());
        for m in &node.methods {
            if seen.contains(&m.key) {
                self.error(
                    "G216",
                    format!("O método '{}' tem o mesmo nome de um campo de '{}'.", m.name.borrow(), node.name),
                    m.name_line,
                    m.name_col,
                    m.name.borrow().chars().count() as i64,
                    None,
                );
            }
            if sym.borrow().metodo(&m.key).is_some() {
                self.error(
                    "G203",
                    format!("O método '{}' já foi definido no registro '{}'.", m.name.borrow(), node.name),
                    m.name_line,
                    m.name_col,
                    m.name.borrow().chars().count() as i64,
                    None,
                );
            }
            let eu = Rc::new(Param {
                line: m.line,
                col: m.col,
                name: "eu".into(),
                key: "eu".into(),
                typ: Some(TypeAnnot { line: m.line, col: m.col, names: vec![node.name.clone()], keys: vec![node.key.clone()] }),
                default: None,
                sym: RefCell::new(None),
                spec: RefCell::new(None),
            });
            m.params.borrow_mut().insert(0, eu);
            let params = m.params.borrow().clone();
            let specs: Vec<Option<TipoSet>> = params.iter().map(|p| self.resolve_type(&p.typ)).collect();
            *m.param_specs.borrow_mut() = specs.clone();
            let ret_spec = self.resolve_type(&m.ret);
            *m.ret_spec.borrow_mut() = ret_spec.clone();
            self.check_param_order(&params, "parâmetro");
            let msym = Rc::new(RefCell::new(Simbolo::novo(&m.name.borrow(), &m.key, "função", Some(m.name_line), Some(m.name_col), None)));
            Self::fill_signature(&msym, &params[1..], specs[1..].to_vec(), if m.ret.is_some() { ret_spec } else { None });
            {
                let mut sb = sym.borrow_mut();
                let ms = sb.methods.as_mut().unwrap();
                if let Some(e) = ms.iter_mut().find(|(k, _)| *k == m.key) {
                    e.1 = msym;
                } else {
                    ms.push((m.key.clone(), msym));
                }
            }
            let sc = self.scope();
            sc.borrow_mut().pending.push_back(Pendente::Funcao(m.clone(), sc.clone()));
        }
        let sc = self.scope();
        sc.borrow_mut().pending.push_back(Pendente::Construtor(node.clone(), sc.clone()));
    }

    fn analyze_constructor(&mut self, node: &Rc<DefRegistro>, decl_scope: &EscopoRef) {
        let (saved_scope, saved_ctx) = (self.scope.clone(), self.ctx.clone());
        let ctx = FuncCtx::novo(Some(decl_scope.borrow().ctx.clone()), &node.name, false);
        let fscope = Escopo::novo(Some(decl_scope.clone()), ctx.clone(), "função");
        self.scope = Some(fscope.clone());
        self.ctx = Some(ctx.clone());
        let mut seen: Vec<String> = Vec::new();
        for f in &node.fields {
            if seen.contains(&f.key) {
                let s = Rc::new(RefCell::new(Simbolo::novo(&f.name, &f.key, "parâmetro", Some(f.line), Some(f.col), None)));
                s.borrow_mut().slot = Some(new_slot(&ctx, &f.name));
                *f.sym.borrow_mut() = Some(s);
                continue;
            }
            seen.push(f.key.clone());
            let spec = f.spec.borrow().clone();
            if let Some(d) = &f.default {
                let t = self.visit_expr(d);
                if spec.is_some() && !T::compatible(&t, &spec) {
                    self.error(
                        "G213",
                        format!("O valor padrão do campo '{}' deve ser {}, mas é {}.", f.name, ds(&spec), dt(&t)),
                        d.line,
                        d.col,
                        1,
                        None,
                    );
                }
            }
            let s = self.declare(&f.name, &f.key, "parâmetro", f.line, f.col, spec);
            *f.sym.borrow_mut() = Some(s);
        }
        *node.ctor_ctx.borrow_mut() = Some(ctx);
        *node.ctor_scope.borrow_mut() = Some(fscope);
        self.scope = saved_scope;
        self.ctx = saved_ctx;
    }

    // ------------------------------------------------------------ importação

    fn process_import(&mut self, st: &Importe, line: i64, col: i64) {
        st.processed.set(true);
        let mut entry: Option<Rc<ModuleInfo>> = None;
        match self.loader.clone() {
            None => self.error("G220", "Importação de módulos não está disponível neste contexto.", line, col, 7, None),
            Some(l) => {
                let r = Carregador::load(&l, &st.path, self.module_dir.as_deref(), line, col, self.filename.as_deref());
                match r {
                    Ok(e) => entry = Some(e),
                    Err(erros) => self.errors.extend(erros),
                }
            }
        }
        let declarados: Vec<&VarDecl> = match &st.alias {
            Some(a) => vec![a],
            None => st.names.iter().collect(),
        };
        let Some(entry) = entry else {
            for v in declarados {
                let s = self.declare(&v.name, &v.key, "constante", v.line, v.col, None);
                s.borrow_mut().imported = true;
                *v.sym.borrow_mut() = Some(s);
            }
            st.module_index.set(-1);
            return;
        };
        st.module_index.set(entry.index as i64);
        if let Some(a) = &st.alias {
            let sym = self.declare(&a.name, &a.key, "módulo", a.line, a.col, None);
            sym.borrow_mut().module = Some(entry.clone());
            sym.borrow_mut().imported = true;
            *a.sym.borrow_mut() = Some(sym);
            return;
        }
        for v in &st.names {
            let exp = entry.exports.iter().find(|(k, _)| *k == v.key).map(|(_, s)| s.clone());
            let Some(exp) = exp else {
                let chaves: Vec<String> = entry.exports.iter().map(|(k, _)| k.clone()).collect();
                let close = crate::difflib::get_close_matches(&v.key, &chaves, 1, 0.6);
                let hint = match close.first() {
                    Some(c) => {
                        let n = entry.exports.iter().find(|(k, _)| k == c).unwrap().1.borrow().name.clone();
                        format!("Você quis dizer '{}'?", n)
                    }
                    None => {
                        let mut nomes: Vec<String> = entry.exports.iter().map(|(_, s)| s.borrow().name.clone()).collect();
                        nomes.sort();
                        format!("Nomes exportados: {}", if nomes.is_empty() { "nenhum".to_string() } else { nomes.join(", ") })
                    }
                };
                self.error(
                    "G221",
                    format!("O módulo '{}' não exporta '{}'.", entry.name, v.name),
                    v.line,
                    v.col,
                    v.name.chars().count() as i64,
                    Some(hint),
                );
                let s = self.declare(&v.name, &v.key, "constante", v.line, v.col, None);
                s.borrow_mut().imported = true;
                *v.sym.borrow_mut() = Some(s);
                continue;
            };
            let (ekind, etyp) = {
                let e = exp.borrow();
                (e.kind.clone(), e.typ.clone())
            };
            let kind = if ekind == "função" || ekind == "registro" || ekind == "módulo" { ekind.clone() } else { "constante".to_string() };
            let sym = self.declare(&v.name, &v.key, &kind, v.line, v.col, etyp.clone());
            {
                let e = exp.borrow();
                let mut s = sym.borrow_mut();
                s.params = e.params.clone();
                s.param_names = e.param_names.clone();
                s.param_keys = e.param_keys.clone();
                s.required = e.required;
                s.ret = e.ret.clone();
                s.value_type = e.value_type.clone();
                s.fields = e.fields.clone();
                s.methods = e.methods.clone();
                s.module = e.module.clone();
                if ekind == "variável" {
                    s.value_type = etyp.clone();
                }
                s.imported = true;
                if kind == "registro" {
                    s.name = e.name.clone();
                }
            }
            if kind == "registro" {
                let n = exp.borrow().name.clone();
                self.registrar_registro(&n, sym.clone());
            }
            *v.sym.borrow_mut() = Some(sym);
        }
    }

    fn stmt_importe(&mut self, st: &Importe, line: i64, col: i64) {
        if !st.processed.get() {
            self.error(
                "G224",
                "'importe' só pode ser usado no nível principal do arquivo (fora de funções e blocos).",
                line,
                col,
                7,
                Some("Coloque as importações no início do arquivo.".into()),
            );
            st.module_index.set(-1);
            match &st.alias {
                Some(a) => *a.sym.borrow_mut() = None,
                None => {
                    for v in &st.names {
                        *v.sym.borrow_mut() = None;
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ resolução

    fn builtin_symbol(&mut self, key: &str) -> SymRef {
        if let Some(s) = self.builtin_symbols.get(key) {
            return s.clone();
        }
        let v = self.builtins.get(key).cloned().unwrap();
        let sym = match &v {
            Valor::Nativa(nf) => {
                let mut s = Simbolo::novo(&nf.name, key, "interna", None, None, None);
                s.native = Some(nf.clone());
                s.value_type = Some(T::t_func());
                s
            }
            outro => {
                let mut s = Simbolo::novo(key, key, "interna", None, None, None);
                s.value_type = tipo_do_valor(outro);
                s
            }
        };
        let sym = Rc::new(RefCell::new(sym));
        sym.borrow_mut().is_global = true;
        self.builtin_symbols.insert(key.to_string(), sym.clone());
        sym
    }

    fn free_index(&mut self, ctx: &CtxRef, sym: &SymRef) -> usize {
        let id = sym.borrow().id;
        if let Some(&i) = ctx.borrow().free_map.get(&id) {
            return i;
        }
        let parent = ctx.borrow().parent.clone().unwrap();
        let sym_ctx = sym.borrow().ctx.clone().unwrap();
        let source = if Rc::ptr_eq(&sym_ctx, &parent) {
            (0u8, sym.borrow().slot.unwrap())
        } else {
            (1u8, self.free_index(&parent, sym))
        };
        let mut c = ctx.borrow_mut();
        let idx = c.freevars.len();
        c.freevars.push((sym.clone(), source));
        c.free_map.insert(id, idx);
        idx
    }

    fn visible_names(&self) -> Vec<(String, String)> {
        let mut names: Vec<(String, String)> = Vec::new();
        let mut vistos: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut s = self.scope.clone();
        while let Some(sc) = s {
            {
                let b = sc.borrow();
                for k in &b.ordem {
                    if vistos.insert(k.clone()) {
                        names.push((k.clone(), b.symbols[k].borrow().name.clone()));
                    }
                }
            }
            s = sc.borrow().parent.clone();
        }
        for (k, v) in self.builtins.iter() {
            if vistos.insert(k.clone()) {
                let n = match v {
                    Valor::Nativa(nf) => nf.name.clone(),
                    _ => k.clone(),
                };
                names.push((k.clone(), n));
            }
        }
        names
    }

    pub fn resolve(&mut self, e: &Expr, for_call: bool, for_assign: bool) -> Option<SymRef> {
        let ExprK::Nome(n) = &e.k else { return None };
        let key = n.key.clone();
        let mut s = self.scope.clone();
        while let Some(sc) = s {
            let found = sc.borrow().symbols.get(&key).cloned();
            if let Some(sym) = found {
                let (is_global, sctx) = {
                    let b = sym.borrow();
                    (b.is_global, b.ctx.clone())
                };
                let ctx = self.ctx();
                if is_global {
                    *n.res.borrow_mut() = Res::Global(key.clone());
                } else if sctx.as_ref().map_or(false, |c| Rc::ptr_eq(c, &ctx)) {
                    *n.res.borrow_mut() = Res::Local(sym.clone());
                } else {
                    sym.borrow_mut().captured = true;
                    let idx = self.free_index(&ctx, &sym);
                    *n.res.borrow_mut() = Res::Free(idx);
                }
                *n.sym.borrow_mut() = Some(sym.clone());
                return Some(sym);
            }
            let later = sc.borrow().later.get(&key).copied();
            if let Some(l) = later {
                self.error(
                    "G202",
                    format!("'{}' foi usado antes de ser definido (a definição está na linha {}).", n.name, l),
                    e.line,
                    e.col,
                    n.length,
                    Some("Mova a definição para antes deste ponto.".into()),
                );
                *n.res.borrow_mut() = Res::Erro;
                *n.sym.borrow_mut() = None;
                return None;
            }
            s = sc.borrow().parent.clone();
        }
        if self.builtins.contains_key(&key) {
            let sym = self.builtin_symbol(&key);
            if for_assign {
                self.error(
                    "G207",
                    format!("'{}' é uma função interna da GALO e não pode receber outro valor.", n.name),
                    e.line,
                    e.col,
                    n.length,
                    Some(format!("Para criar sua própria variável, use: defina {}_valor como ...", n.name)),
                );
                *n.res.borrow_mut() = Res::Erro;
                *n.sym.borrow_mut() = None;
                return None;
            }
            *n.res.borrow_mut() = Res::Global(key.clone());
            *n.sym.borrow_mut() = Some(sym.clone());
            return Some(sym);
        }
        if key == "eu" {
            self.error(
                "G225",
                "'eu' só pode ser usado dentro dos métodos de um registro.",
                e.line,
                e.col,
                2,
                Some("Dentro de um método, 'eu' é a instância que recebeu a chamada: eu.campo".into()),
            );
            *n.res.borrow_mut() = Res::Erro;
            *n.sym.borrow_mut() = None;
            return None;
        }
        let names = self.visible_names();
        let chaves: Vec<String> = names.iter().map(|(k, _)| k.clone()).collect();
        let close = crate::difflib::get_close_matches(&key, &chaves, 1, 0.75);
        let guess = close.first().map(|c| {
            let nome = &names.iter().find(|(k, _)| k == c).unwrap().1;
            format!("Você quis dizer '{}'?", nome)
        });
        if for_assign {
            let s = format!("{}Para criar a variável, use:\ndefina {} como ...", guess.as_ref().map(|g| format!("{}\n", g)).unwrap_or_default(), n.name);
            self.error("G205", format!("A variável \"{}\" ainda não foi definida.", n.name), e.line, e.col, n.length, Some(s));
        } else if for_call {
            let s = guess.unwrap_or_else(|| format!("Defina a função antes de usá-la:\nfunção {}(...)\n    ...\nfim", n.name));
            self.error("G201", format!("A função \"{}\" não foi definida.", n.name), e.line, e.col, n.length, Some(s));
        } else {
            let suggestion = if let Some(g) = guess {
                format!("{}\nSe for uma nova variável, declare-a antes de utilizá-la:\ndefina {} como 0", g, n.name)
            } else if n.is_map_key.get() {
                format!("Para usar o texto como chave do mapa, coloque-o entre aspas: {{\"{}\": ...}}", n.name)
            } else {
                format!("Declare a variável antes de utilizá-la:\ndefina {} como 0", n.name)
            };
            self.error("G201", format!("A variável \"{}\" não foi definida.", n.name), e.line, e.col, n.length, Some(suggestion));
        }
        *n.res.borrow_mut() = Res::Erro;
        *n.sym.borrow_mut() = None;
        None
    }

    // ------------------------------------------------------------ blocos

    pub fn visit_block(&mut self, block: &Block, scope: Option<EscopoRef>, pre: &[(&VarDecl, &str)]) {
        let scope = scope.unwrap_or_else(|| Escopo::novo(self.scope.clone(), self.ctx(), "bloco"));
        let saved = self.scope.clone();
        self.scope = Some(scope.clone());
        *block.scope.borrow_mut() = Some(scope.clone());
        for (decl, kind) in pre {
            let s = self.declare(&decl.name, &decl.key, kind, decl.line, decl.col, None);
            *decl.sym.borrow_mut() = Some(s);
        }
        for st in &block.stmts {
            if let StmtK::Defina(d) = &st.k {
                let parent = scope.borrow().parent.clone();
                if !self.visible_in_function(parent, &d.key) {
                    scope.borrow_mut().later.entry(d.key.clone()).or_insert(d.name_line);
                }
            }
        }
        if scope.borrow().kind == "global" {
            for st in &block.stmts {
                if let StmtK::Importe(i) = &st.k {
                    self.process_import(i, st.line, st.col);
                }
            }
        }
        let records: Vec<Rc<DefRegistro>> = block
            .stmts
            .iter()
            .filter_map(|s| if let StmtK::DefRegistro(r) = &s.k { Some(r.clone()) } else { None })
            .collect();
        for r in &records {
            let s = self.declare_record_name(r);
            *r.sym.borrow_mut() = Some(s);
        }
        for r in &records {
            self.declare_record_members(r);
        }
        for st in &block.stmts {
            if let StmtK::DefFuncao(f) = &st.k {
                let s = self.declare_function(f);
                *f.sym.borrow_mut() = Some(s);
            }
        }
        let mut terminated = false;
        let mut warned = false;
        for st in &block.stmts {
            if terminated && !warned {
                self.warn(
                    "A202",
                    "Este código nunca será executado.",
                    st.line,
                    st.col,
                    1,
                    Some("Ele vem depois de um 'retorne', 'pare', 'continue' ou 'lance' no mesmo bloco.".into()),
                );
                warned = true;
            }
            self.visit_stmt(st);
            if matches!(st.k, StmtK::Retorne(_) | StmtK::Pare | StmtK::Continue | StmtK::Lance(_)) {
                terminated = true;
            }
        }
        loop {
            let p = scope.borrow_mut().pending.pop_front();
            let Some(p) = p else { break };
            match p {
                Pendente::Construtor(node, ds) => self.analyze_constructor(&node, &ds),
                Pendente::Funcao(node, ds) => self.analyze_function_body(&node, &ds),
            }
        }
        self.scope = saved;
    }

    fn visible_in_function(&self, scope: Option<EscopoRef>, key: &str) -> bool {
        let ctx = self.ctx();
        let mut s = scope;
        while let Some(sc) = s {
            if !Rc::ptr_eq(&sc.borrow().ctx, &ctx) {
                break;
            }
            if sc.borrow().symbols.contains_key(key) {
                return true;
            }
            s = sc.borrow().parent.clone();
        }
        false
    }

    fn analyze_function_body(&mut self, node: &Rc<Funcao>, decl_scope: &EscopoRef) {
        let (saved_scope, saved_ctx) = (self.scope.clone(), self.ctx.clone());
        let ctx = FuncCtx::novo(Some(decl_scope.borrow().ctx.clone()), &node.name.borrow(), false);
        {
            let mut c = ctx.borrow_mut();
            c.return_type = node.ret_spec.borrow().clone();
            c.has_return_type = node.ret.is_some();
        }
        let fscope = Escopo::novo(Some(decl_scope.clone()), ctx.clone(), "função");
        self.scope = Some(fscope.clone());
        self.ctx = Some(ctx.clone());
        let mut seen: Vec<String> = Vec::new();
        let params = node.params.borrow().clone();
        let specs = node.param_specs.borrow().clone();
        for (p, spec) in params.iter().zip(specs.iter()) {
            if let Some(d) = &p.default {
                let t = self.visit_expr(d);
                if spec.is_some() && !T::compatible(&t, spec) {
                    self.error(
                        "G213",
                        format!("O valor padrão do parâmetro '{}' deve ser {}, mas é {}.", p.name, ds(spec), dt(&t)),
                        d.line,
                        d.col,
                        1,
                        None,
                    );
                }
            }
            if seen.contains(&p.key) {
                self.error(
                    "G216",
                    format!("O parâmetro '{}' aparece mais de uma vez na função '{}'.", p.name, node.name.borrow()),
                    p.line,
                    p.col,
                    p.name.chars().count() as i64,
                    None,
                );
                *p.sym.borrow_mut() = None;
                new_slot(&ctx, &p.name);
                continue;
            }
            seen.push(p.key.clone());
            let s = self.declare(&p.name, &p.key, "parâmetro", p.line, p.col, spec.clone());
            *p.sym.borrow_mut() = Some(s);
        }
        self.visit_block(&node.body, Some(fscope), &[]);
        *node.ctx.borrow_mut() = Some(ctx.clone());
        let (rt, has) = {
            let c = ctx.borrow();
            (c.return_type.clone(), c.has_return_type)
        };
        if has && rt.is_some() && !rt.as_ref().unwrap().contains("nulo") && !always_returns(&node.body.stmts) {
            self.warn(
                "A203",
                format!("A função '{}' declara que retorna {}, mas pode terminar sem executar 'retorne'.", node.name.borrow(), ds(&rt)),
                node.line,
                node.col,
                1,
                Some("Se isso acontecer durante a execução, ocorrerá um erro de tipo de retorno.".into()),
            );
        }
        self.scope = saved_scope;
        self.ctx = saved_ctx;
    }

    // ------------------------------------------------------------ instruções

    fn visit_stmt(&mut self, st: &Stmt) {
        match &st.k {
            StmtK::DefFuncao(_) | StmtK::DefRegistro(_) => {}
            StmtK::Importe(i) => self.stmt_importe(i, st.line, st.col),
            StmtK::Defina(d) => self.stmt_defina(d),
            StmtK::Atribuicao(a) => self.stmt_atribuicao(a, (st.line, st.col)),
            StmtK::Se { branches, else_block } => {
                for (cond, block) in branches {
                    let t = self.visit_expr(cond);
                    self.check_condition(&t, cond, "do 'se'");
                    self.visit_block(block, None, &[]);
                }
                if let Some(eb) = else_block {
                    self.visit_block(eb, None, &[]);
                }
            }
            StmtK::Enquanto { cond, body } => {
                let t = self.visit_expr(cond);
                self.check_condition(&t, cond, "do 'enquanto'");
                self.ctx().borrow_mut().loop_depth += 1;
                self.visit_block(body, None, &[]);
                self.ctx().borrow_mut().loop_depth -= 1;
            }
            StmtK::Repita { count, body } => {
                let t = self.visit_expr(count);
                if let Some(tt_) = &t {
                    if !tt_.contains("inteiro") {
                        self.error("G213", format!("A quantidade do 'repita' deve ser um inteiro, mas é {}.", dt(&t)), count.line, count.col, 1, None);
                    }
                }
                self.ctx().borrow_mut().loop_depth += 1;
                self.visit_block(body, None, &[]);
                self.ctx().borrow_mut().loop_depth -= 1;
            }
            StmtK::ParaCada { var1, var2, iterable, body } => {
                let t = self.visit_expr(iterable);
                if let Some(ts) = &t {
                    if !T::intersecta(ts, &T::t_indexable()) {
                        let hint = if T::intersecta(ts, &T::t_num()) {
                            "Para repetir um número de vezes, use 'para i de 1 até n faça'."
                        } else {
                            "O 'para cada' percorre listas, textos e mapas."
                        };
                        self.error(
                            "G212",
                            format!("Não é possível percorrer {} com 'para cada'.", dt(&t)),
                            iterable.line,
                            iterable.col,
                            1,
                            Some(hint.into()),
                        );
                    }
                }
                if let Some(v2) = var2 {
                    if v2.key == var1.key {
                        self.error(
                            "G216",
                            format!("As duas variáveis do 'para cada' têm o mesmo nome ('{}').", var1.name),
                            v2.line,
                            v2.col,
                            v2.name.chars().count() as i64,
                            None,
                        );
                    }
                }
                self.ctx().borrow_mut().loop_depth += 1;
                let mut pre: Vec<(&VarDecl, &str)> = vec![(var1, "variável")];
                if let Some(v2) = var2 {
                    if v2.key != var1.key {
                        pre.push((v2, "variável"));
                    } else {
                        *v2.sym.borrow_mut() = None;
                    }
                }
                self.visit_block(body, None, &pre);
                self.ctx().borrow_mut().loop_depth -= 1;
            }
            StmtK::ParaIntervalo { var, start, end, step, body } => {
                for (label, node) in [("inicial", Some(start)), ("final", Some(end)), ("do passo", step.as_ref())] {
                    let Some(node) = node else { continue };
                    let t = self.visit_expr(node);
                    if let Some(ts) = &t {
                        if !T::intersecta(ts, &T::t_num()) {
                            self.error(
                                "G213",
                                format!("O valor {} do 'para' deve ser um número, mas é {}.", label, dt(&t)),
                                node.line,
                                node.col,
                                1,
                                None,
                            );
                        }
                    }
                }
                if let Some(s) = step {
                    let zero = match &s.k {
                        ExprK::Literal(Lit::Int(i)) => i == &num_bigint::BigInt::from(0),
                        ExprK::Literal(Lit::Dec(x)) => *x == 0.0,
                        _ => false,
                    };
                    if zero {
                        self.error("G213", "O passo do 'para' não pode ser zero: o laço nunca terminaria.", s.line, s.col, 1, None);
                    }
                }
                self.ctx().borrow_mut().loop_depth += 1;
                self.visit_block(body, None, &[(var, "variável")]);
                self.ctx().borrow_mut().loop_depth -= 1;
            }
            StmtK::Tente { body, err_var, handler } => {
                self.visit_block(body, None, &[]);
                match err_var {
                    Some(v) => self.visit_block(handler, None, &[(v, "variável")]),
                    None => self.visit_block(handler, None, &[]),
                }
            }
            StmtK::Mostre(vs) => {
                for v in vs {
                    self.visit_expr(v);
                }
            }
            StmtK::Retorne(v) => self.stmt_retorne(v, st),
            StmtK::Pare => {
                if self.ctx().borrow().loop_depth == 0 {
                    self.error("G209", "'pare' só pode ser usado dentro de um laço (enquanto, para, repita).", st.line, st.col, 4, None);
                }
            }
            StmtK::Continue => {
                if self.ctx().borrow().loop_depth == 0 {
                    self.error("G209", "'continue' só pode ser usado dentro de um laço (enquanto, para, repita).", st.line, st.col, 8, None);
                }
            }
            StmtK::Lance(v) => {
                self.visit_expr(v);
            }
            StmtK::ExprStmt { expr, .. } => {
                self.visit_expr(expr);
            }
        }
    }

    fn stmt_defina(&mut self, st: &Defina) {
        let vt = self.visit_expr(&st.value);
        let spec = if st.typ.is_some() { self.resolve_type(&st.typ) } else { None };
        if st.typ.is_some() && spec.is_some() && !T::compatible(&vt, &spec) {
            let what = if st.constant { "A constante" } else { "A variável" };
            self.error(
                "G213",
                format!("{} '{}' é do tipo {}, mas o valor inicial é {}.", what, st.name, ds(&spec), dt(&vt)),
                st.value.line,
                st.value.col,
                1,
                None,
            );
        }
        let sym = self.declare(&st.name, &st.key, if st.constant { "constante" } else { "variável" }, st.name_line, st.name_col, spec.clone());
        if st.constant && sym.borrow().kind == "constante" {
            sym.borrow_mut().value_type = if spec.is_some() { spec.clone() } else { vt };
        }
        *st.sym.borrow_mut() = Some(sym);
        *st.spec.borrow_mut() = spec;
    }

    fn stmt_atribuicao(&mut self, st: &Atribuicao, pos: (i64, i64)) {
        let mut vt = self.visit_expr(&st.value);
        *st.spec.borrow_mut() = None;
        let target = &st.target;
        match &target.k {
            ExprK::Nome(n) => {
                let Some(sym) = self.resolve(target, false, true) else { return };
                let (kind, sname, sline, styp) = {
                    let s = sym.borrow();
                    (s.kind.clone(), s.name.clone(), s.line, s.typ.clone())
                };
                if kind == "constante" {
                    self.error(
                        "G206",
                        format!("'{}' é uma constante e não pode receber outro valor.", sname),
                        target.line,
                        target.col,
                        n.length,
                        Some(format!(
                            "Se o valor precisa mudar, declare com 'defina' em vez de 'constante' (linha {}).",
                            sline.map(|l| l.to_string()).unwrap_or("None".into())
                        )),
                    );
                    return;
                }
                if kind == "função" {
                    self.error(
                        "G207",
                        format!("'{}' é uma função e não pode receber outro valor.", sname),
                        target.line,
                        target.col,
                        n.length,
                        Some("Escolha outro nome para a variável.".into()),
                    );
                    return;
                }
                let current = sym.borrow().static_type();
                if st.op != "=" {
                    let op = &st.op[..st.op.len() - 1];
                    vt = self.binop_type(op, &current, &vt, pos);
                }
                if styp.is_some() && !T::compatible(&vt, &styp) {
                    self.error(
                        "G213",
                        format!("A variável '{}' é do tipo {}, mas recebeu {}.", sname, ds(&styp), dt(&vt)),
                        st.value.line,
                        st.value.col,
                        1,
                        Some(format!("A variável foi declarada com 'do tipo' na linha {}.", sline.map(|l| l.to_string()).unwrap_or("None".into()))),
                    );
                }
                *st.spec.borrow_mut() = styp;
            }
            ExprK::Indice { obj, index } => {
                let ot = self.visit_expr(obj);
                self.visit_expr(index);
                if let Some(o) = &ot {
                    if *o == T::t_texto() {
                        self.error(
                            "G219",
                            "Textos não podem ser alterados por posição.",
                            target.line,
                            target.col,
                            1,
                            Some("Crie um novo texto, por exemplo com substituir(...) ou fatia(...).".into()),
                        );
                    } else if !T::intersecta(o, &T::set(&["lista", "mapa"])) {
                        self.error("G219", format!("Não é possível alterar posições de {}.", dt(&ot)), target.line, target.col, 1, None);
                    }
                }
                if st.op != "=" {
                    let op = &st.op[..st.op.len() - 1];
                    self.binop_type(op, &None, &vt, pos);
                }
            }
            ExprK::Campo(c) => {
                let ot = self.visit_expr(&c.obj);
                let rec = self.single_record(&ot);
                let rec_fields = rec.as_ref().and_then(|r| r.borrow().fields.clone());
                if let (Some(rec), Some(fields)) = (rec.clone(), rec_fields) {
                    let key = canonico(&c.name);
                    let field = fields.iter().find(|f| f.1 == key).cloned();
                    let rname = rec.borrow().name.clone();
                    match field {
                        None => {
                            if rec.borrow().metodo(&key).is_some() {
                                self.error(
                                    "G222",
                                    format!("'{}' é um método de {} e não pode receber outro valor.", c.name, rname),
                                    target.line,
                                    target.col,
                                    c.name.chars().count() as i64,
                                    None,
                                );
                            } else {
                                self.unknown_field(&rec, &c.name, target.line, target.col);
                            }
                        }
                        Some(f) => {
                            if f.2.is_some() && !T::compatible(&vt, &f.2) {
                                self.error(
                                    "G213",
                                    format!("O campo '{}' de {} é do tipo {}, mas recebeu {}.", f.0, rname, ds(&f.2), dt(&vt)),
                                    st.value.line,
                                    st.value.col,
                                    1,
                                    None,
                                );
                            }
                        }
                    }
                } else if let Some(o) = &ot {
                    if T::subset(o, &T::no_fields()) {
                        self.error(
                            "G219",
                            format!("O acesso com '.' só funciona em mapas e registros, mas o valor é {}.", dt(&ot)),
                            target.line,
                            target.col,
                            1,
                            None,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn check_condition(&mut self, t: &Option<TipoSet>, node: &Expr, where_: &str) {
        if let Some(ts) = t {
            if !ts.contains("booleano") {
                self.error(
                    "G215",
                    format!("A condição {} precisa ser um booleano (verdadeiro ou falso), mas é {}.", where_, dt(t)),
                    node.line,
                    node.col,
                    1,
                    Some("Use uma comparação, por exemplo: se x > 0 então".into()),
                );
            }
        }
    }

    fn stmt_retorne(&mut self, v: &Option<Expr>, st: &Stmt) {
        let vt = match v {
            Some(e) => self.visit_expr(e),
            None => Some(T::t_nulo()),
        };
        if self.ctx().borrow().is_module {
            self.error(
                "G208",
                "'retorne' só pode ser usado dentro de uma função.",
                st.line,
                st.col,
                7,
                Some("Para encerrar o programa antes do fim, use sair().".into()),
            );
            return;
        }
        let (rt, has, cname) = {
            let c = self.ctx();
            let b = c.borrow();
            (b.return_type.clone(), b.has_return_type, b.name.clone())
        };
        if has && rt.is_some() && !T::compatible(&vt, &rt) {
            let (l, c) = match v {
                Some(e) => (e.line, e.col),
                None => (st.line, st.col),
            };
            let got = if v.is_none() { "nenhum valor (nulo)".to_string() } else { dt(&vt) };
            self.error("G214", format!("A função '{}' deveria retornar {}, mas aqui retorna {}.", cname, ds(&rt), got), l, c, 1, None);
        }
    }

    // ------------------------------------------------------------ expressões

    pub fn visit_expr(&mut self, e: &Expr) -> Option<TipoSet> {
        match &e.k {
            ExprK::Literal(l) => tipo_do_literal(l),
            ExprK::TextoInterpolado(parts) => {
                for p in parts {
                    if let ParteExpr::Expr(x) = p {
                        self.visit_expr(x);
                    }
                }
                Some(T::t_texto())
            }
            ExprK::Nome(_) => self.resolve(e, false, false).and_then(|s| s.borrow().static_type()),
            ExprK::ListaLit(es) => {
                for x in es {
                    self.visit_expr(x);
                }
                Some(T::t_lista())
            }
            ExprK::MapaLit(pairs) => {
                let mut seen: Vec<String> = Vec::new();
                for (k, v) in pairs {
                    let kt = self.visit_expr(k);
                    self.visit_expr(v);
                    if let Some(ks) = &kt {
                        let resto: TipoSet = ks.iter().filter(|t| !["lista", "mapa", "função"].contains(&t.as_str())).cloned().collect();
                        if resto.is_empty() {
                            let d = dt(&kt);
                            self.error(
                                "G212",
                                format!("{} não pode ser usado como chave de mapa.", crate::nomes::py_capitalize(&d)),
                                k.line,
                                k.col,
                                1,
                                Some("Use textos, números, booleanos ou nulo como chaves.".into()),
                            );
                        }
                    }
                    if let ExprK::Literal(l) = &k.k {
                        let ident = match l {
                            Lit::Nulo => "N".to_string(),
                            Lit::Bool(b) => format!("B{}", b),
                            Lit::Int(i) => format!("I{}", i),
                            Lit::Dec(x) => {
                                // ("float", valor): 1.0 == 1.0; -0.0 == 0.0 no Python
                                if *x == 0.0 {
                                    "D0".to_string()
                                } else {
                                    format!("D{}", x.to_bits())
                                }
                            }
                            Lit::Texto(s) => format!("S{}", s),
                        };
                        if seen.contains(&ident) {
                            self.warn("A204", "Esta chave aparece mais de uma vez no mesmo mapa; vale o último valor.", k.line, k.col, 1, None);
                        }
                        seen.push(ident);
                    }
                }
                Some(T::t_mapa())
            }
            ExprK::Binario { op, left, right } => {
                let lt = self.visit_expr(left);
                let rt = self.visit_expr(right);
                self.binop_type(op, &lt, &rt, (e.line, e.col))
            }
            ExprK::Comparacao { ops, operands, op_positions } => {
                let types: Vec<Option<TipoSet>> = operands.iter().map(|x| self.visit_expr(x)).collect();
                for (i, op) in ops.iter().enumerate() {
                    let (a, b) = (&types[i], &types[i + 1]);
                    let (line, col) = op_positions[i];
                    if ["<", "<=", ">", ">="].contains(&op.as_str()) && a.is_some() && b.is_some() {
                        let (a, b) = (a.as_ref().unwrap(), b.as_ref().unwrap());
                        if !a.iter().any(|x| b.iter().any(|y| T::order_pair(x, y))) {
                            let (x, y) = (primeiro_ordenado(a), primeiro_ordenado(b));
                            self.error(
                                "G212",
                                format!("Não é possível comparar {} com {} usando '{}'.", describe_types(&[x.as_str()]), describe_types(&[y.as_str()]), op),
                                line,
                                col,
                                op.chars().count() as i64,
                                None,
                            );
                        }
                    } else if op == "em" && b.is_some() {
                        let bs = b.as_ref().unwrap();
                        if !T::intersecta(bs, &T::t_indexable()) {
                            self.error(
                                "G212",
                                format!("O operador 'em' precisa de uma lista, um texto ou um mapa à direita, mas recebeu {}.", dt(b)),
                                line,
                                col,
                                2,
                                None,
                            );
                        } else if *bs == T::t_texto() && a.as_ref().map_or(false, |a| !a.contains("texto")) {
                            self.error("G212", "Para procurar dentro de um texto com 'em', o valor procurado deve ser um texto.", line, col, 2, None);
                        }
                    }
                }
                Some(T::t_bool())
            }
            ExprK::SeNulo { left, right } => {
                let a = self.visit_expr(left);
                let b = self.visit_expr(right);
                match (a, b) {
                    (Some(a), Some(b)) => {
                        let mut r: T::TipoSet = a.into_iter().filter(|t| t != "nulo").collect();
                        r.extend(b);
                        Some(r)
                    }
                    _ => None,
                }
            }
            ExprK::Logico { op, left, right } => {
                for side in [left, right] {
                    let t = self.visit_expr(side);
                    if let Some(ts) = &t {
                        if !ts.contains("booleano") {
                            self.error(
                                "G215",
                                format!("O operador '{}' exige valores booleanos, mas recebeu {}.", op, dt(&t)),
                                side.line,
                                side.col,
                                1,
                                Some("Combine comparações, por exemplo: x > 0 e x < 10".into()),
                            );
                        }
                    }
                }
                Some(T::t_bool())
            }
            ExprK::Unario { op, operand } => {
                let t = self.visit_expr(operand);
                if op == "não" {
                    if let Some(ts) = &t {
                        if !ts.contains("booleano") {
                            self.error("G215", format!("O operador 'não' exige um booleano, mas recebeu {}.", dt(&t)), e.line, e.col, 3, None);
                        }
                    }
                    return Some(T::t_bool());
                }
                if let Some(ts) = &t {
                    if !T::intersecta(ts, &T::t_num()) {
                        self.error("G212", format!("Não é possível aplicar '{}' a {}.", op, dt(&t)), e.line, e.col, 1, None);
                        return None;
                    }
                    return Some(ts.iter().filter(|x| *x == "inteiro" || *x == "decimal").cloned().collect());
                }
                None
            }
            ExprK::Chamada { callee, args, kwargs } => self.expr_chamada(e, callee, args, kwargs),
            ExprK::SeExpr { cond, then, otherwise } => {
                let t = self.visit_expr(cond);
                self.check_condition(&t, cond, "da expressão 'se'");
                let a = self.visit_expr(then);
                let b = self.visit_expr(otherwise);
                match (a, b) {
                    (Some(a), Some(b)) => Some(a.union(&b).cloned().collect()),
                    _ => None,
                }
            }
            ExprK::Indice { obj, index } => {
                let ot = self.visit_expr(obj);
                let it = self.visit_expr(index);
                if let Some(o) = &ot {
                    if !T::intersecta(o, &T::t_indexable()) {
                        self.error(
                            "G219",
                            format!("Não é possível acessar posições de {}.", dt(&ot)),
                            e.line,
                            e.col,
                            1,
                            Some("O acesso com [ ] funciona em listas, textos e mapas.".into()),
                        );
                        return None;
                    }
                    if T::subset(o, &T::set(&["lista", "texto"])) {
                        if let Some(i) = &it {
                            if !i.contains("inteiro") {
                                self.error("G219", format!("A posição deve ser um inteiro, mas é {}.", dt(&it)), index.line, index.col, 1, None);
                            }
                        }
                    }
                    if *o == T::t_texto() {
                        return Some(T::t_texto());
                    }
                }
                None
            }
            ExprK::Campo(c) => self.expr_campo(e, c),
            ExprK::FuncaoAnonima(f) => {
                let params = f.params.borrow().clone();
                let specs: Vec<Option<TipoSet>> = params.iter().map(|p| self.resolve_type(&p.typ)).collect();
                *f.param_specs.borrow_mut() = specs;
                let r = self.resolve_type(&f.ret);
                *f.ret_spec.borrow_mut() = r;
                self.check_param_order(&params, "parâmetro");
                let sc = self.scope();
                sc.borrow_mut().pending.push_back(Pendente::Funcao(f.clone(), sc.clone()));
                Some(T::t_func())
            }
        }
    }

    fn binop_type(&mut self, op: &str, lt: &Option<TipoSet>, rt: &Option<TipoSet>, pos: (i64, i64)) -> Option<TipoSet> {
        if lt.is_none() || rt.is_none() {
            for (side, pos_left) in [(lt, true), (rt, false)] {
                let Some(s) = side else { continue };
                let ok = s.iter().any(|a| T::BASE.iter().any(|b| if pos_left { T::binop_rule(op, a, b).is_some() } else { T::binop_rule(op, b, a).is_some() }));
                if !ok {
                    let a = primeiro_ordenado(s);
                    self.error(
                        "G212",
                        format!("O operador '{}' não pode ser usado com {}.", op, describe_types(&[a.as_str()])),
                        pos.0,
                        pos.1,
                        1,
                        None,
                    );
                    return None;
                }
            }
            return if op == "/" { Some(T::t_dec()) } else { None };
        }
        let (l, r) = (lt.as_ref().unwrap(), rt.as_ref().unwrap());
        let mut result = TipoSet::new();
        for a in l {
            for b in r {
                if let Some(x) = T::binop_rule(op, a, b) {
                    result.extend(x);
                }
            }
        }
        if result.is_empty() {
            let (a, b) = (primeiro_ordenado(l), primeiro_ordenado(r));
            let (msg, sugestao) = crate::ops::binop_message(op, &a, &b);
            self.error("G212", msg, pos.0, pos.1, 1, sugestao);
            return None;
        }
        Some(result)
    }

    fn check_call(&mut self, sym: &SymRef, e: &Expr, callee: &Expr, args: &[Expr], kwargs: &[ArgNomeado], arg_types: &[Option<TipoSet>], kw_types: &[Option<TipoSet>]) {
        let (names, keys, specs, kind, sname, required) = {
            let s = sym.borrow();
            (
                s.param_names.clone().unwrap_or_default(),
                s.param_keys.clone().unwrap_or_default(),
                s.params.clone().unwrap_or_default(),
                s.kind.clone(),
                s.name.clone(),
                s.required,
            )
        };
        let _ = e;
        let total = names.len();
        let n = args.len();
        let what = if kind == "registro" { "O registro" } else { "A função" };
        let (line, col) = (callee.line, callee.col);
        let length = callee.length();
        let form = format!("Forma correta: {}({})", sname, names.join(", "));
        if n > total {
            let plural = if total == 1 { "argumento" } else { "argumentos" };
            let limite = if required == total { "" } else { "no máximo " };
            self.error("G210", format!("{} '{}' espera {}{} {}, mas recebeu {}.", what, sname, limite, total, plural, n), line, col, length, Some(form));
            return;
        }
        let mut given: Vec<usize> = (0..n).collect();
        let mut typed: Vec<(usize, Option<TipoSet>, (i64, i64))> = (0..n).map(|i| (i, arg_types[i].clone(), (args[i].line, args[i].col))).collect();
        for (kw, kt) in kwargs.iter().zip(kw_types.iter()) {
            let Some(idx) = keys.iter().position(|k| *k == kw.key) else {
                let close = crate::difflib::get_close_matches(&kw.key, &keys, 1, 0.6);
                let hint = match close.first() {
                    Some(c) => format!("Você quis dizer '{}'?", names[keys.iter().position(|k| k == c).unwrap()]),
                    None => form.clone(),
                };
                self.error("G223", format!("'{}' não tem o parâmetro '{}'.", sname, kw.name), kw.line, kw.col, kw.name.chars().count() as i64, Some(hint));
                continue;
            };
            if given.contains(&idx) {
                self.error(
                    "G223",
                    format!("O parâmetro '{}' recebeu valor duas vezes (pela posição e pelo nome).", names[idx]),
                    kw.line,
                    kw.col,
                    kw.name.chars().count() as i64,
                    None,
                );
                continue;
            }
            given.push(idx);
            typed.push((idx, kt.clone(), (kw.value.line, kw.value.col)));
        }
        let missing: Vec<&String> = (0..total).filter(|i| !given.contains(i) && *i < required).map(|i| &names[i]).collect();
        if !missing.is_empty() {
            let lista: Vec<String> = missing.iter().map(|m| format!("'{}'", m)).collect();
            let varios = missing.len() > 1;
            self.error(
                "G210",
                format!(
                    "Na chamada de '{}', falta{} o{} argumento{} {}.",
                    sname,
                    if varios { "m" } else { "" },
                    if varios { "s" } else { "" },
                    if varios { "s" } else { "" },
                    lista.join(", ")
                ),
                line,
                col,
                length,
                Some(form.clone()),
            );
        }
        for (idx, at, (l, c)) in typed {
            let pt = specs.get(idx).cloned().unwrap_or(None);
            if pt.is_some() && !T::compatible(&at, &pt) {
                self.error("G213", format!("O argumento '{}' de '{}' deve ser {}, mas é {}.", names[idx], sname, ds(&pt), dt(&at)), l, c, 1, None);
            }
        }
    }

    fn callee_symbol(&mut self, callee: &Expr) -> (Option<SymRef>, Option<TipoSet>) {
        match &callee.k {
            ExprK::Nome(_) => {
                let sym = self.resolve(callee, true, false);
                let t = sym.as_ref().and_then(|s| s.borrow().static_type());
                (sym, t)
            }
            ExprK::Campo(c) => {
                let ct = self.expr_campo(callee, c);
                let ms = c.member_sym.borrow().clone();
                if let Some(s) = ms {
                    return (Some(s), ct);
                }
                let os = c.obj_static.borrow().clone();
                if let Some(rec) = self.single_record(&os) {
                    if let Some(m) = rec.borrow().metodo(&canonico(&c.name)) {
                        return (Some(m), Some(T::t_func()));
                    }
                }
                (None, ct)
            }
            _ => (None, self.visit_expr(callee)),
        }
    }

    fn expr_chamada(&mut self, e: &Expr, callee: &Expr, args: &[Expr], kwargs: &[ArgNomeado]) -> Option<TipoSet> {
        let (sym, ct) = self.callee_symbol(callee);
        let arg_types: Vec<Option<TipoSet>> = args.iter().map(|a| self.visit_expr(a)).collect();
        let kw_types: Vec<Option<TipoSet>> = kwargs.iter().map(|k| self.visit_expr(&k.value)).collect();
        let n = args.len();
        if let Some(sym) = &sym {
            let (kind, tem_params, native) = {
                let s = sym.borrow();
                (s.kind.clone(), s.params.is_some(), s.native.clone())
            };
            if (kind == "função" || kind == "registro") && tem_params {
                self.check_call(sym, e, callee, args, kwargs, &arg_types, &kw_types);
                return sym.borrow().ret.clone();
            }
            if let Some(nf) = native {
                if !kwargs.is_empty() {
                    let k = &kwargs[0];
                    self.error(
                        "G223",
                        format!("A função interna '{}' não aceita argumentos nomeados.", nf.name),
                        k.line,
                        k.col,
                        k.name.chars().count() as i64,
                        Some(format!("Forma de uso: {}", nf.signature)),
                    );
                    return nf.returns.as_ref().map(|r| r.iter().cloned().collect());
                }
                if n < nf.min_args || nf.max_args.map_or(false, |m| n > m) {
                    let expected = match nf.max_args {
                        None => format!("pelo menos {}", nf.min_args),
                        Some(m) if m == nf.min_args => m.to_string(),
                        Some(m) => format!("de {} a {}", nf.min_args, m),
                    };
                    self.error(
                        "G210",
                        format!("A função interna '{}' espera {} argumento(s), mas recebeu {}.", nf.name, expected, n),
                        callee.line,
                        callee.col,
                        callee.length(),
                        Some(format!("Forma de uso: {}", nf.signature)),
                    );
                }
                return nf.returns.as_ref().map(|r| r.iter().cloned().collect());
            }
        }
        if let Some(c) = &ct {
            if !T::intersecta(c, &T::set(&["função", "tipo"])) && T::subset(c, &T::all()) {
                self.error(
                    "G217",
                    format!("Este valor é {} e não pode ser chamado como uma função.", dt(&ct)),
                    callee.line,
                    callee.col,
                    callee.length(),
                    None,
                );
            }
        }
        None
    }

    fn unknown_field(&mut self, rec: &SymRef, name: &str, line: i64, col: i64) {
        let (opcoes, rname, campos) = {
            let r = rec.borrow();
            let mut o: Vec<String> = r.fields.as_ref().map(|f| f.iter().map(|x| x.0.clone()).collect()).unwrap_or_default();
            let campos = o.clone();
            if let Some(ms) = &r.methods {
                for (_, m) in ms {
                    o.push(m.borrow().name.clone());
                }
            }
            (o, r.name.clone(), campos)
        };
        let canon: Vec<String> = opcoes.iter().map(|o| canonico(o)).collect();
        let close = crate::difflib::get_close_matches(&canonico(name), &canon, 1, 0.6);
        let hint = match close.first() {
            Some(c) => format!("Você quis dizer '{}'?", opcoes[canon.iter().position(|x| x == c).unwrap()]),
            None => format!("Campos de {}: {}", rname, campos.join(", ")),
        };
        self.error(
            "G222",
            format!("O registro {} não possui o campo '{}'.", rname, name),
            line,
            col,
            name.chars().count() as i64,
            Some(hint),
        );
    }

    fn expr_campo(&mut self, e: &Expr, c: &Campo) -> Option<TipoSet> {
        let ot;
        if let ExprK::Nome(_) = &c.obj.k {
            let osym = self.resolve(&c.obj, false, false);
            ot = osym.as_ref().and_then(|s| s.borrow().static_type());
            *c.obj_static.borrow_mut() = ot.clone();
            if let Some(os) = &osym {
                let (kind, module) = {
                    let b = os.borrow();
                    (b.kind.clone(), b.module.clone())
                };
                if kind == "módulo" {
                    if let Some(entry) = module {
                        let key = canonico(&c.name);
                        let exp = entry.exports.iter().find(|(k, _)| *k == key).map(|(_, s)| s.clone());
                        let Some(exp) = exp else {
                            let chaves: Vec<String> = entry.exports.iter().map(|(k, _)| k.clone()).collect();
                            let close = crate::difflib::get_close_matches(&key, &chaves, 1, 0.6);
                            let hint = match close.first() {
                                Some(cc) => format!("Você quis dizer '{}'?", entry.exports.iter().find(|(k, _)| k == cc).unwrap().1.borrow().name),
                                None => {
                                    let mut nomes: Vec<String> = entry.exports.iter().map(|(_, s)| s.borrow().name.clone()).collect();
                                    nomes.sort();
                                    format!("Nomes exportados: {}", if nomes.is_empty() { "nenhum".to_string() } else { nomes.join(", ") })
                                }
                            };
                            self.error(
                                "G221",
                                format!("O módulo '{}' não exporta '{}'.", entry.name, c.name),
                                e.line,
                                e.col,
                                c.name.chars().count() as i64,
                                Some(hint),
                            );
                            return None;
                        };
                        *c.member_sym.borrow_mut() = Some(exp.clone());
                        return exp.borrow().static_type();
                    }
                }
            }
        } else {
            ot = self.visit_expr(&c.obj);
            *c.obj_static.borrow_mut() = ot.clone();
        }
        let rec = self.single_record(&ot);
        if let Some(rec) = rec {
            let fields = rec.borrow().fields.clone();
            if let Some(fields) = fields {
                let key = canonico(&c.name);
                for (_, fkey, fspec, _) in &fields {
                    if *fkey == key {
                        return fspec.clone();
                    }
                }
                if rec.borrow().metodo(&key).is_some() {
                    return Some(T::t_func());
                }
                self.unknown_field(&rec, &c.name, e.line, e.col);
                return None;
            }
        }
        if let Some(o) = &ot {
            if T::subset(o, &T::no_fields()) {
                self.error(
                    "G219",
                    format!("O acesso com '.' (campo '{}') só funciona em mapas e registros, mas o valor é {}.", c.name, dt(&ot)),
                    e.line,
                    e.col,
                    c.name.chars().count() as i64,
                    Some("Para aplicar uma função ao valor, use a forma função(valor), como tamanho(lista).".into()),
                );
            }
        }
        None
    }
}

