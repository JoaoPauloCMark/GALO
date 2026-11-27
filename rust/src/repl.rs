//! REPL (modo interativo) da GALO e a sessão que mantém o estado entre as entradas.

use crate::compilador::{self, semantica::SymRef, Opcoes};
use crate::erros::{self, Falha, GaloErro};
use crate::valores::repr_value;
use crate::vm::{self, Vm};
use std::io::Write;

const HELP: &str = "Comandos do modo interativo:
  :ajuda              mostra esta mensagem
  :sair               encerra o modo interativo (o mesmo que Ctrl+D)
  :variaveis          lista as variáveis, constantes e funções definidas
  :carregar ARQUIVO   executa um arquivo .galo dentro da sessão atual
  :limpar             apaga todas as definições e recomeça a sessão

Dicas:
  * Variáveis e funções continuam disponíveis entre uma entrada e outra.
  * Expressões soltas mostram seu valor: digite 2 + 3 e pressione Enter.
  * Blocos (se, enquanto, função...) continuam na linha seguinte até o 'fim'.
    Uma linha em branco força a avaliação do que já foi digitado.
";

/// Estado persistente entre execuções: variáveis, constantes e funções globais.
pub struct Sessao {
    pub vm: Vm,
    pub symbols: Vec<(String, SymRef)>,
    pub base_dir: String,
}

pub enum ErroSessao {
    Compilacao(Vec<GaloErro>),
    Execucao(Box<GaloErro>),
    Saida(i32),
    Interrupcao,
    Interna(String),
}

impl Sessao {
    pub fn nova() -> Sessao {
        let vm = Vm::nova(vm::Saida::Padrao(Box::new(std::io::stdout())), vm::Entrada::Padrao, Vec::new(), vm::DEFAULT_MAX_FRAMES);
        let base_dir = vm.base_dir.clone();
        Sessao { vm, symbols: Vec::new(), base_dir }
    }

    pub fn execute(&mut self, source: &str) -> Result<(), ErroSessao> {
        let r = compilador::compile_source(
            source,
            "<repl>",
            Opcoes { repl: true, session: self.symbols.clone(), base_dir: Some(&self.base_dir.clone()), loader: None },
        );
        let r = match r {
            Ok(r) => r,
            Err(f) => return Err(ErroSessao::Compilacao(f.erros)),
        };
        let res = self.vm.run(&r.programa);
        // Só são mantidos os nomes que realmente receberam valor.
        for (key, sym) in r.new_globals {
            if self.vm.globals.contem(&key) {
                if let Some(e) = self.symbols.iter_mut().find(|(k, _)| *k == key) {
                    e.1 = sym;
                } else {
                    self.symbols.push((key, sym));
                }
            }
        }
        match res {
            Ok(_) => Ok(()),
            Err(Falha::Erro(e)) => Err(ErroSessao::Execucao(e)),
            Err(Falha::Saida(c)) => Err(ErroSessao::Saida(c)),
            Err(Falha::Interrupcao) => Err(ErroSessao::Interrupcao),
            Err(Falha::Interna(m)) => Err(ErroSessao::Interna(m)),
        }
    }

    pub fn names(&self) -> Vec<(String, String, String)> {
        let mut ordenados = self.symbols.clone();
        ordenados.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = Vec::new();
        for (key, sym) in ordenados {
            if let Some(v) = self.vm.globals.obter(&key) {
                let s = sym.borrow();
                out.push((s.name.clone(), s.kind.clone(), repr_value(&v).unwrap_or_default()));
            }
        }
        out
    }
}

fn pad(s: &str, n: usize) -> String {
    let c = s.chars().count();
    if c >= n {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(n - c))
    }
}

enum Leitor {
    Editor(Box<rustyline::DefaultEditor>, std::path::PathBuf),
    Simples,
}

impl Leitor {
    fn ler(&mut self, prompt: &str) -> Result<String, bool> {
        match self {
            Leitor::Editor(ed, _) => match ed.readline(prompt) {
                Ok(l) => {
                    if !l.trim().is_empty() {
                        let _ = ed.add_history_entry(l.as_str());
                    }
                    Ok(l)
                }
                Err(rustyline::error::ReadlineError::Interrupted) => Err(true),
                Err(_) => Err(false),
            },
            Leitor::Simples => {
                let mut o = std::io::stdout().lock();
                let _ = o.write_all(prompt.as_bytes());
                let _ = o.flush();
                drop(o);
                let mut l = String::new();
                match std::io::stdin().read_line(&mut l) {
                    Ok(0) | Err(_) => Err(false),
                    Ok(_) => {
                        if l.ends_with('\n') {
                            l.pop();
                            if cfg!(windows) && l.ends_with('\r') {
                                l.pop();
                            }
                        }
                        Ok(l)
                    }
                }
            }
        }
    }

    fn salvar(&mut self) {
        if let Leitor::Editor(ed, p) = self {
            let _ = ed.save_history(p);
        }
    }
}

fn novo_leitor() -> Leitor {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        return Leitor::Simples;
    }
    match rustyline::DefaultEditor::new() {
        Ok(mut ed) => {
            let casa = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from).unwrap_or_default();
            let p = casa.join(".galo_historico");
            let _ = ed.load_history(&p);
            let _ = rustyline::config::Configurer::set_max_history_size(&mut ed, 1000);
            Leitor::Editor(Box::new(ed), p)
        }
        Err(_) => Leitor::Simples,
    }
}

fn report(e: &GaloErro, source: &str) {
    let texto = erros::formatar(e, Some(source), erros::usar_cor_stderr()) + "\n\n";
    let mut err = std::io::stderr().lock();
    let _ = err.write_all(texto.as_bytes());
    let _ = err.flush();
}

fn escreve(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

pub fn run_repl() -> i32 {
    crate::interrupcao::instalar();
    let mut leitor = novo_leitor();
    let mut sessao = Sessao::nova();
    escreve(&format!("GALO {} — modo interativo. Digite :ajuda para ver os comandos ou :sair para sair.\n", crate::bytecode::VERSAO_GALO));
    let mut buffer: Vec<String> = Vec::new();
    let codigo = loop {
        let prompt = if buffer.is_empty() { "galo> " } else { "  ... " };
        let line = match leitor.ler(prompt) {
            Ok(l) => l,
            Err(true) => {
                escreve("\n(entrada cancelada)\n");
                buffer.clear();
                crate::interrupcao::limpar();
                continue;
            }
            Err(false) => {
                escreve("\n");
                break 0;
            }
        };
        let stripped = crate::nomes::py_strip(&line).to_string();
        let mut cs = stripped.chars();
        if stripped.chars().count() > 1 && cs.next() == Some(':') && cs.next().map_or(false, crate::compilador::lexer::eh_alfa) {
            if !buffer.is_empty() {
                escreve("(entrada incompleta descartada)\n");
                buffer.clear();
            }
            let (command, rest) = match stripped.split_once(' ') {
                Some((c, r)) => (c.to_lowercase(), r.to_string()),
                None => (stripped.to_lowercase(), String::new()),
            };
            match command.as_str() {
                ":sair" | ":s" | ":q" => break 0,
                ":ajuda" | ":a" | ":h" => escreve(HELP),
                ":variaveis" | ":variáveis" | ":v" => {
                    let names = sessao.names();
                    if names.is_empty() {
                        escreve("(nenhuma definição ainda)\n");
                    }
                    for (n, k, v) in names {
                        escreve(&format!("  {} {} {}\n", pad(&n, 20), pad(&k, 10), v));
                    }
                }
                ":limpar" => {
                    sessao = Sessao::nova();
                    escreve("Sessão reiniciada.\n");
                }
                ":carregar" => {
                    let path = crate::nomes::py_strip(&rest).to_string();
                    let source = match std::fs::read(&path) {
                        Ok(b) => crate::stdlib::arquivos::normalizar_linhas(String::from_utf8_lossy(&b).into_owned()),
                        Err(e) => {
                            eprint!("Não foi possível abrir '{}': {}\n", path, crate::stdlib::arquivos::texto_erro_so(&e));
                            continue;
                        }
                    };
                    match sessao.execute(&source) {
                        Ok(()) => {}
                        Err(ErroSessao::Compilacao(es)) => {
                            for e in es {
                                report(&e, &source);
                            }
                        }
                        Err(ErroSessao::Execucao(e)) => report(&e, &source),
                        Err(ErroSessao::Saida(c)) => break c,
                        Err(ErroSessao::Interrupcao) => escreve("\nExecução interrompida.\n"),
                        Err(ErroSessao::Interna(m)) => eprint!("Erro interno da GALO: {}\n", m),
                    }
                }
                _ => eprint!("Comando desconhecido: {}. Digite :ajuda para ver os comandos.\n", command),
            }
            continue;
        }
        buffer.push(line.clone());
        let source = buffer.join("\n");
        if crate::nomes::py_strip(&source).is_empty() {
            buffer.clear();
            continue;
        }
        match sessao.execute(&source) {
            Ok(()) => {}
            Err(ErroSessao::Compilacao(es)) => {
                if !crate::nomes::py_strip(&line).is_empty() && es.iter().any(|e| e.incomplete) {
                    continue;
                }
                for e in es {
                    report(&e, &source);
                }
            }
            Err(ErroSessao::Execucao(e)) => {
                sessao.vm.flush();
                report(&e, &source);
            }
            Err(ErroSessao::Saida(c)) => break c,
            Err(ErroSessao::Interrupcao) => escreve("\nExecução interrompida.\n"),
            Err(ErroSessao::Interna(m)) => eprint!("Erro interno da GALO: {}\n", m),
        }
        buffer.clear();
    };
    leitor.salvar();
    codigo
}
