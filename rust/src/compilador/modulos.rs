//! Carregador de módulos: compila (uma vez) cada arquivo importado com `importe`.

use super::semantica::{Analisador, SymRef};
use crate::bytecode::Codigo;
use crate::erros::{GaloErro, Tipo};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Módulo já compilado: índice no programa, nome exibido e símbolos exportados.
pub struct ModuleInfo {
    pub index: usize,
    pub name: String,
    pub path: String,
    pub exports: Vec<(String, SymRef)>,
    pub code: Rc<Codigo>,
}

pub struct Carregador {
    pub base_dir: String,
    pub entries: Vec<Rc<ModuleInfo>>,
    pub by_path: HashMap<String, Rc<ModuleInfo>>,
    pub stack: Vec<String>,
    pub sources: Vec<(String, String)>,
    pub warnings: Vec<GaloErro>,
    /// compilar_programa(): recusa qualquer importação.
    pub sem_importacoes: bool,
}

/// os.path.abspath (sem resolver links simbólicos).
pub fn abspath(p: &str) -> String {
    let caminho = std::path::Path::new(p);
    let completo = if caminho.is_absolute() {
        caminho.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(caminho)
    };
    normpath(&completo.to_string_lossy())
}

/// os.path.normpath.
pub fn normpath(p: &str) -> String {
    if cfg!(windows) {
        let p = p.replace('/', "\\");
        let (prefixo, resto) = if p.len() >= 2 && p.as_bytes()[1] == b':' { (p[..2].to_string(), p[2..].to_string()) } else { (String::new(), p) };
        let absoluto = resto.starts_with('\\');
        let mut partes: Vec<&str> = Vec::new();
        for parte in resto.split('\\') {
            match parte {
                "" | "." => {}
                ".." => {
                    if partes.last().map_or(false, |x| *x != "..") {
                        partes.pop();
                    } else if !absoluto {
                        partes.push("..");
                    }
                }
                x => partes.push(x),
            }
        }
        let mut s = prefixo;
        if absoluto {
            s.push('\\');
        }
        s.push_str(&partes.join("\\"));
        if s.is_empty() {
            ".".into()
        } else {
            s
        }
    } else {
        let absoluto = p.starts_with('/');
        let mut partes: Vec<&str> = Vec::new();
        for parte in p.split('/') {
            match parte {
                "" | "." => {}
                ".." => {
                    if partes.last().map_or(false, |x| *x != "..") {
                        partes.pop();
                    } else if !absoluto {
                        partes.push("..");
                    }
                }
                x => partes.push(x),
            }
        }
        let mut s = String::new();
        if absoluto {
            s.push('/');
            if p.starts_with("//") && !p.starts_with("///") {
                s.push('/');
            }
        }
        s.push_str(&partes.join("/"));
        if s.is_empty() {
            ".".into()
        } else {
            s
        }
    }
}

/// os.path.relpath(alvo, base) com "/" como separador.
pub fn relpath(alvo: &str, base: &str) -> String {
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let a: Vec<String> = abspath(alvo).split(sep).filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
    let b: Vec<String> = abspath(base).split(sep).filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
    let mut comum = 0;
    while comum < a.len() && comum < b.len() && a[comum] == b[comum] {
        comum += 1;
    }
    let mut partes: Vec<String> = std::iter::repeat("..".to_string()).take(b.len() - comum).collect();
    partes.extend(a[comum..].iter().cloned());
    if partes.is_empty() {
        ".".into()
    } else {
        partes.join("/")
    }
}

pub fn dirname(p: &str) -> String {
    std::path::Path::new(p).parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn join(a: &str, b: &str) -> String {
    std::path::Path::new(a).join(b).to_string_lossy().into_owned()
}

impl Carregador {
    pub fn novo(base_dir: &str) -> Rc<RefCell<Carregador>> {
        Rc::new(RefCell::new(Carregador {
            base_dir: abspath(base_dir),
            entries: Vec::new(),
            by_path: HashMap::new(),
            stack: Vec::new(),
            sources: Vec::new(),
            warnings: Vec::new(),
            sem_importacoes: false,
        }))
    }

    pub fn display(&self, abs: &str) -> String {
        relpath(abs, &self.base_dir)
    }

    pub fn fonte(&self, nome: &str) -> Option<String> {
        self.sources.iter().find(|(n, _)| n == nome).map(|(_, s)| s.clone())
    }

    pub fn guardar_fonte(&mut self, nome: &str, fonte: &str) {
        if !self.sources.iter().any(|(n, _)| n == nome) {
            self.sources.push((nome.to_string(), fonte.to_string()));
        }
    }

    pub fn load(this: &Rc<RefCell<Carregador>>, path_text: &str, importer_dir: Option<&str>, line: i64, col: i64, importer_file: Option<&str>) -> Result<Rc<ModuleInfo>, Vec<GaloErro>> {
        let fail = |message: String, suggestion: Option<String>| -> Vec<GaloErro> {
            let mut e = GaloErro::novo(Tipo::Semantico, "G220", message);
            e.line = Some(line);
            e.col = Some(col);
            e.length = 7;
            e.suggestion = suggestion;
            e.file = importer_file.map(|s| s.to_string());
            vec![e]
        };
        if this.borrow().sem_importacoes {
            return Err(fail(
                format!("Este programa não pode importar módulos (importe \"{}\").", path_text),
                Some("Programas compilados com compilar_programa() ficam em um único arquivo.".into()),
            ));
        }
        let target = if path_text.ends_with(".galo") { path_text.to_string() } else { format!("{}.galo", path_text) };
        let base = this.borrow().base_dir.clone();
        let abs = normpath(&join(importer_dir.unwrap_or(&base), &target));
        if let Some(i) = this.borrow().by_path.get(&abs) {
            return Ok(i.clone());
        }
        let ciclo = {
            let l = this.borrow();
            l.stack.iter().position(|p| *p == abs).map(|i| {
                let mut c: Vec<String> = l.stack[i..].to_vec();
                c.push(abs.clone());
                c.iter().map(|p| l.display(p)).collect::<Vec<_>>().join(" → ")
            })
        };
        if let Some(c) = ciclo {
            return Err(fail(
                format!("Importação circular: {}.", c),
                Some("Mova o código usado pelos dois módulos para um terceiro módulo, importado por ambos.".into()),
            ));
        }
        let source = match std::fs::metadata(&abs) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let d = this.borrow().display(&abs);
                return Err(fail(
                    format!("O módulo \"{}\" não foi encontrado (procurado em {}).", path_text, d),
                    Some("O caminho é relativo à pasta do arquivo que faz a importação.".into()),
                ));
            }
            _ => match std::fs::read(&abs) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(s) => crate::stdlib::arquivos::normalizar_linhas(s),
                    Err(e) => {
                        return Err(fail(format!("Não foi possível ler o módulo \"{}\": {}.", path_text, e), None));
                    }
                },
                Err(e) => {
                    let msg = if e.kind() == std::io::ErrorKind::IsADirectory || std::path::Path::new(&abs).is_dir() {
                        format!("[Errno 21] Is a directory: '{}'", abs)
                    } else {
                        format!("[Errno {}] {}: '{}'", e.raw_os_error().unwrap_or(0), crate::stdlib::arquivos::texto_erro_so(&e), abs)
                    };
                    return Err(fail(format!("Não foi possível ler o módulo \"{}\": {}.", path_text, msg), None));
                }
            },
        };
        let name = this.borrow().display(&abs);
        this.borrow_mut().guardar_fonte(&name, &source);
        this.borrow_mut().stack.push(abs.clone());
        let r = (|| -> Result<(Rc<Codigo>, Vec<(String, SymRef)>), Vec<GaloErro>> {
            let program = super::parse_source(&source, &name, false).map_err(|e| vec![e])?;
            let mut an = Analisador::novo(Some(&name), false, Vec::new(), Some(this.clone()), Some(&dirname(&abs)));
            match an.analyze(&program) {
                Ok(avisos) => this.borrow_mut().warnings.extend(avisos),
                Err((erros, _)) => return Err(erros),
            }
            let mut programa = super::codegen::CodeGen::novo(&name, false).compile_program(&program);
            let code = Rc::get_mut(&mut programa.code).map(|c| {
                c.name = format!("<módulo {}>", name);
            });
            let _ = code;
            let exports: Vec<(String, SymRef)> = an
                .new_globals
                .iter()
                .filter(|(_, s)| {
                    let b = s.borrow();
                    !b.imported && !b.name.starts_with('_')
                })
                .map(|(k, s)| (k.clone(), s.clone()))
                .collect();
            Ok((programa.code, exports))
        })();
        this.borrow_mut().stack.pop();
        let (code, exports) = r?;
        let index = this.borrow().entries.len();
        let info = Rc::new(ModuleInfo { index, name, path: abs.clone(), exports, code });
        this.borrow_mut().entries.push(info.clone());
        this.borrow_mut().by_path.insert(abs, info.clone());
        Ok(info)
    }

    pub fn module_entries(&self) -> Vec<crate::bytecode::ModuleEntry> {
        self.entries
            .iter()
            .map(|i| crate::bytecode::ModuleEntry {
                name: i.name.clone(),
                code: i.code.clone(),
                exports: i.exports.iter().map(|(_, s)| s.borrow().name.clone()).collect(),
            })
            .collect()
    }
}
