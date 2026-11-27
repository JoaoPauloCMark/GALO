//! Compilador da GALO.
//!
//! Pipeline:  código-fonte -> Lexer -> tokens -> Parser -> AST
//!            -> Analisador (AST anotada) -> CodeGen -> Programa (bytecode)
//!
//! Módulos importados com `importe` são compilados recursivamente pelo Carregador e incluídos
//! no mesmo programa: o .galoc resultante é autossuficiente.

pub mod ast;
pub mod codegen;
pub mod lexer;
pub mod modulos;
pub mod parser;
pub mod semantica;
pub mod tipos;
pub mod tokens;

use crate::bytecode::Programa;
use crate::erros::GaloErro;
use modulos::{abspath, Carregador};
use semantica::{Analisador, SymRef};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub struct FalhaCompilacao {
    pub erros: Vec<GaloErro>,
    pub avisos: Vec<GaloErro>,
    pub fontes: HashMap<String, String>,
    /// Aninhamento excessivo (o equivalente ao RecursionError do Python).
    pub aninhamento: bool,
}

pub struct Resultado {
    pub programa: Programa,
    pub avisos: Vec<GaloErro>,
    pub ast: ast::Programa,
    pub new_globals: Vec<(String, SymRef)>,
    pub fontes: Vec<(String, String)>,
}

thread_local! {
    static ANINHAMENTO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn parse_source(source: &str, filename: &str, repl: bool) -> Result<ast::Programa, GaloErro> {
    let tokens = lexer::tokenize(source, Some(filename))?;
    let mut p = parser::Parser::novo(tokens, Some(filename), repl);
    let r = p.parse_program();
    if p.aninhamento_excessivo {
        ANINHAMENTO.with(|a| a.set(true));
    }
    r
}

pub fn default_base_dir(filename: &str) -> String {
    if !filename.is_empty() && std::path::Path::new(filename).is_file() {
        return modulos::dirname(&abspath(filename));
    }
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into())
}

fn mapa_fontes(l: &Carregador) -> HashMap<String, String> {
    l.sources.iter().cloned().collect()
}

pub struct Opcoes<'a> {
    pub repl: bool,
    pub session: Vec<(String, SymRef)>,
    pub base_dir: Option<&'a str>,
    pub loader: Option<Rc<RefCell<Carregador>>>,
}

impl Default for Opcoes<'_> {
    fn default() -> Self {
        Opcoes { repl: false, session: Vec::new(), base_dir: None, loader: None }
    }
}

/// Compila código-fonte GALO (e os módulos que ele importa).
pub fn compile_source(source: &str, filename: &str, op: Opcoes) -> Result<Resultado, FalhaCompilacao> {
    ANINHAMENTO.with(|a| a.set(false));
    let base_dir = match (&op.base_dir, &op.loader) {
        (Some(b), _) => b.to_string(),
        (None, Some(l)) => l.borrow().base_dir.clone(),
        (None, None) => default_base_dir(filename),
    };
    let loader = op.loader.clone().unwrap_or_else(|| Carregador::novo(&base_dir));
    loader.borrow_mut().guardar_fonte(filename, source);
    let falha = |erros: Vec<GaloErro>, avisos: Vec<GaloErro>| {
        let l = loader.borrow();
        let mut todos = l.warnings.clone();
        todos.extend(avisos);
        FalhaCompilacao { erros, avisos: todos, fontes: mapa_fontes(&l), aninhamento: ANINHAMENTO.with(|a| a.get()) }
    };
    let program = match parse_source(source, filename, op.repl) {
        Ok(p) => p,
        Err(e) => return Err(falha(vec![e], Vec::new())),
    };
    let mut an = Analisador::novo(Some(filename), op.repl, op.session, Some(loader.clone()), Some(&base_dir));
    let entry_path = if !filename.is_empty() && std::path::Path::new(filename).is_file() { Some(abspath(filename)) } else { None };
    if let Some(p) = &entry_path {
        loader.borrow_mut().stack.push(p.clone());
    }
    let r = an.analyze(&program);
    if entry_path.is_some() {
        loader.borrow_mut().stack.pop();
    }
    let avisos = match r {
        Ok(a) => a,
        Err((erros, avisos)) => return Err(falha(erros, avisos)),
    };
    let mut programa = codegen::CodeGen::novo(filename, op.repl).compile_program(&program);
    programa.modules = loader.borrow().module_entries();
    let l = loader.borrow();
    let mut todos = l.warnings.clone();
    todos.extend(avisos);
    Ok(Resultado { programa, avisos: todos, ast: program, new_globals: an.new_globals.clone(), fontes: l.sources.clone() })
}

/// Todos os diagnósticos (erros e avisos) sem executar.
pub fn check_source(source: &str, filename: &str, base_dir: Option<&str>) -> Vec<GaloErro> {
    match compile_source(source, filename, Opcoes { base_dir, ..Default::default() }) {
        Ok(r) => r.avisos,
        Err(f) => {
            let mut v = f.erros;
            v.extend(f.avisos);
            v
        }
    }
}

/// Compila um arquivo do disco (servidor web: programas do navegador).
pub fn compilar_fonte_arquivo(codigo: &str, nome: &str, pasta: &str) -> Result<(Programa, Vec<GaloErro>), FalhaCompilacao> {
    compile_source(codigo, nome, Opcoes { base_dir: Some(pasta), ..Default::default() }).map(|r| (r.programa, r.avisos))
}

/// compilar_programa(): um único arquivo, sem `importe`.
pub fn compilar_sem_importacoes(codigo: &str, nome: &str) -> Result<(Programa, Vec<GaloErro>), FalhaCompilacao> {
    let loader = Carregador::novo(".");
    loader.borrow_mut().sem_importacoes = true;
    compile_source(codigo, nome, Opcoes { loader: Some(loader), ..Default::default() }).map(|r| (r.programa, r.avisos))
}
