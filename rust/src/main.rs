//! Comando `galo` (versão nativa): compilador, máquina virtual, REPL e servidor de linguagem.

mod alocador;
mod bytecode;
mod cli;
mod coletor;
mod compilador;
mod difflib;
mod editores;
mod erros;
mod exata;
mod interrupcao;
mod jit;
mod lsp;
mod nomes;
mod num;
mod ops;
mod repl;
mod stdlib;
mod unicode;
mod valores;
mod vm;

/// No Linux com glibc, cada thread nova ganha uma arena de memória própria, que cresce aos poucos
/// e deixa a VM (que roda numa thread separada, veja `main`) bem mais lenta para criar e liberar
/// objetos. Com uma arena só, a VM usa o heap principal. (musl, Windows e macOS não precisam.)
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn ajustar_alocador() {
    extern "C" {
        fn mallopt(param: i32, valor: i32) -> i32;
    }
    const M_ARENA_MAX: i32 = -8;
    // SAFETY: chamada antes de criar qualquer thread; mallopt só ajusta parâmetros do malloc
    unsafe {
        mallopt(M_ARENA_MAX, 1);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn ajustar_alocador() {}

#[global_allocator]
static ALOCADOR: alocador::Alocador = alocador::Alocador;

fn main() {
    ajustar_alocador();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A máquina virtual roda numa thread com pilha grande: estruturas muito aninhadas (JSON,
    // listas dentro de listas) e o analisador recursivo nunca esgotam a pilha do sistema.
    let codigo = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || {
            alocador::ativar_nesta_thread();
            cli::main(args)
        })
        .expect("não foi possível iniciar a GALO")
        .join()
        .unwrap_or(70);
    cli::flush_out();
    std::process::exit(codigo);
}

fn json_erro(e: &erros::GaloErro) -> String {
    let j = |s: &str| {
        let mut o = String::new();
        stdlib::json::escapar_json(s, &mut o);
        o
    };
    let opt = |v: Option<i64>| v.map(|x| x.to_string()).unwrap_or_else(|| "null".into());
    let trace: Vec<String> = e.trace.iter().map(|(n, l)| format!("[{}, {}]", j(n), opt(*l))).collect();
    format!(
        "{{\"code\": {}, \"message\": {}, \"suggestion\": {}, \"line\": {}, \"col\": {}, \"length\": {}, \"file\": {}, \"tipo\": {}, \"incomplete\": {}, \"trace\": [{}]}}",
        j(&e.code),
        j(&e.message),
        e.suggestion.as_deref().map(|s| j(s)).unwrap_or_else(|| "null".into()),
        opt(e.line),
        opt(e.col),
        e.length,
        e.file.as_deref().map(|s| j(s)).unwrap_or_else(|| "null".into()),
        j(e.tipo.nome()),
        if e.incomplete { "true" } else { "false" },
        trace.join(", ")
    )
}

/// Lê um arquivo com um texto JSON por linha (códigos-fonte) e, para cada um, escreve uma linha
/// JSON com o resultado da compilação (e, com --executar, da execução).
pub fn teste_lote(args: &[String]) -> i32 {
    let executar = args.iter().any(|a| a == "--executar");
    let caminho = args.iter().find(|a| !a.starts_with("--")).cloned().unwrap_or_default();
    let conteudo = std::fs::read_to_string(&caminho).unwrap_or_default();
    let base = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut saida = String::new();
    for linha in conteudo.lines() {
        if linha.trim().is_empty() {
            continue;
        }
        let fonte = match stdlib::json::decodificar(linha) {
            Ok(valores::Valor::Texto(t)) => t.s.to_string(),
            _ => String::new(),
        };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lote_um(&fonte, &base, executar)));
        match r {
            Ok(j) => saida.push_str(&j),
            Err(_) => saida.push_str("{\"panico\": true}"),
        }
        saida.push('\n');
    }
    cli::out(&saida);
    0
}

fn lote_um(fonte: &str, base: &str, executar: bool) -> String {
    let lista = |v: &[erros::GaloErro]| v.iter().map(json_erro).collect::<Vec<_>>().join(", ");
    let r = compilador::compile_source(fonte, "fuzz.galo", compilador::Opcoes { base_dir: Some(base), ..Default::default() });
    match r {
        Err(f) => format!("{{\"compilou\": false, \"aninhamento\": {}, \"erros\": [{}], \"avisos\": [{}]}}", f.aninhamento, lista(&f.erros), lista(&f.avisos)),
        Ok(r) => {
            let mut b = String::new();
            stdlib::json::escapar_json(&stdlib::seguranca::b64_codificar(&bytecode::dump_module(&r.programa)), &mut b);
            let mut out = format!("{{\"compilou\": true, \"avisos\": [{}], \"bytecode\": {}", lista(&r.avisos), b);
            if executar {
                let saida = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
                let mut m = vm::Vm::nova(vm::Saida::Memoria(saida.clone()), vm::Entrada::Lista(Default::default()), Vec::new(), vm::DEFAULT_MAX_FRAMES);
                m.base_dir = base.to_string();
                let res = m.run(&r.programa);
                let mut j = String::new();
                stdlib::json::escapar_json(&saida.borrow(), &mut j);
                out.push_str(&format!(", \"saida\": {}", j));
                match res {
                    Err(erros::Falha::Erro(e)) => out.push_str(&format!(", \"erro\": {}", json_erro(&e))),
                    Err(erros::Falha::Interna(msg)) => {
                        let mut j = String::new();
                        stdlib::json::escapar_json(&msg, &mut j);
                        out.push_str(&format!(", \"interna\": {}", j));
                    }
                    _ => {}
                }
            }
            out.push('}');
            out
        }
    }
}

/// Compila e executa um código-fonte (de um arquivo) e descreve tudo em JSON: usado pelos
/// testes da implementação de referência para validar o compilador e a máquina virtual nativos.
pub fn teste_fonte(args: &[String]) -> i32 {
    let mut caminho = String::new();
    let mut nome = "teste.galo".to_string();
    let mut entradas: Option<std::collections::VecDeque<String>> = None;
    let mut limite = vm::DEFAULT_MAX_FRAMES;
    let mut so_compilar = false;
    let mut prog_args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--nome" => {
                nome = args[i + 1].clone();
                i += 1;
            }
            "--entradas" => {
                let t = std::fs::read_to_string(&args[i + 1]).unwrap_or_default();
                entradas = Some(if t.is_empty() { Default::default() } else { t.split('\u{1e}').map(|s| s.to_string()).collect() });
                i += 1;
            }
            "--limite-pilha" => {
                limite = args[i + 1].parse().unwrap_or(vm::DEFAULT_MAX_FRAMES);
                i += 1;
            }
            "--so-compilar" => so_compilar = true,
            "--" => {
                prog_args = args[i + 1..].to_vec();
                break;
            }
            a => caminho = a.to_string(),
        }
        i += 1;
    }
    let fonte = std::fs::read_to_string(&caminho).unwrap_or_default();
    let base = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let r = compilador::compile_source(&fonte, &nome, compilador::Opcoes { base_dir: Some(&base), ..Default::default() });
    let mut out = String::from("{");
    let lista = |v: &[erros::GaloErro]| v.iter().map(json_erro).collect::<Vec<_>>().join(", ");
    let programa = match r {
        Err(f) => {
            out.push_str(&format!(
                "\"compilou\": false, \"aninhamento\": {}, \"erros\": [{}], \"avisos\": [{}]}}",
                f.aninhamento,
                lista(&f.erros),
                lista(&f.avisos)
            ));
            println!("{}", out);
            return 0;
        }
        Ok(r) => {
            out.push_str(&format!("\"compilou\": true, \"erros\": [], \"avisos\": [{}]", lista(&r.avisos)));
            r.programa
        }
    };
    if so_compilar {
        let mut j = String::new();
        stdlib::json::escapar_json(&stdlib::seguranca::b64_codificar(&bytecode::dump_module(&programa)), &mut j);
        out.push_str(&format!(", \"bytecode\": {}}}", j));
        println!("{}", out);
        return 0;
    }
    let saida = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let entrada = vm::Entrada::Lista(entradas.unwrap_or_default());
    let mut m = vm::Vm::nova(vm::Saida::Memoria(saida.clone()), entrada, prog_args, limite);
    m.base_dir = base;
    let res = m.run(&programa);
    let mut j = String::new();
    stdlib::json::escapar_json(&saida.borrow(), &mut j);
    out.push_str(&format!(", \"saida\": {}", j));
    match res {
        Ok(_) => out.push_str(", \"erro\": null, \"sair\": null, \"interna\": null"),
        Err(erros::Falha::Erro(e)) => out.push_str(&format!(", \"erro\": {}, \"sair\": null, \"interna\": null", json_erro(&e))),
        Err(erros::Falha::Saida(c)) => out.push_str(&format!(", \"erro\": null, \"sair\": {}, \"interna\": null", c)),
        Err(erros::Falha::Interrupcao) => out.push_str(", \"erro\": null, \"sair\": null, \"interna\": \"interrompido\""),
        Err(erros::Falha::Interna(msg)) => {
            let mut j = String::new();
            stdlib::json::escapar_json(&msg, &mut j);
            out.push_str(&format!(", \"erro\": null, \"sair\": null, \"interna\": {}", j));
        }
    }
    out.push('}');
    println!("{}", out);
    0
}

/// Executa um .galoc e descreve o resultado em JSON (usado pelos testes da implementação
/// de referência para validar esta máquina virtual).
pub fn teste_galoc(args: &[String]) -> i32 {
    let mut caminho = String::new();
    let mut entradas: Option<std::collections::VecDeque<String>> = None;
    let mut limite = vm::DEFAULT_MAX_FRAMES;
    let mut prog_args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--entradas" => {
                let t = std::fs::read_to_string(&args[i + 1]).unwrap_or_default();
                entradas = Some(t.split('\u{1e}').filter(|_| !t.is_empty()).map(|s| s.to_string()).collect());
                i += 1;
            }
            "--limite-pilha" => {
                limite = args[i + 1].parse().unwrap_or(vm::DEFAULT_MAX_FRAMES);
                i += 1;
            }
            "--" => {
                prog_args = args[i + 1..].to_vec();
                break;
            }
            a => caminho = a.to_string(),
        }
        i += 1;
    }
    let dados = std::fs::read(&caminho).unwrap_or_default();
    let mut out = String::from("{");
    let saida = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let r = match bytecode::load_module(&dados, &caminho) {
        Err(e) => Err(erros::Falha::Erro(Box::new(e))),
        Ok(programa) => {
            let entrada = match entradas {
                Some(l) => vm::Entrada::Lista(l),
                None => vm::Entrada::Lista(Default::default()),
            };
            let mut m = vm::Vm::nova(vm::Saida::Memoria(saida.clone()), entrada, prog_args, limite);
            if let Some(d) = std::path::Path::new(&caminho).parent() {
                m.base_dir = d.to_string_lossy().into_owned();
            }
            if let Ok(d) = std::env::current_dir() {
                m.base_dir = d.to_string_lossy().into_owned();
            }
            m.run(&programa).map(|_| ())
        }
    };
    let j = |s: &str| {
        let mut o = String::new();
        stdlib::json::escapar_json(s, &mut o);
        o
    };
    out.push_str(&format!("\"saida\": {}", j(&saida.borrow())));
    match r {
        Ok(()) => out.push_str(", \"erro\": null, \"sair\": null, \"interna\": null"),
        Err(erros::Falha::Erro(e)) => {
            let opt = |v: Option<i64>| v.map(|x| x.to_string()).unwrap_or_else(|| "null".into());
            let trace: Vec<String> = e.trace.iter().map(|(n, l)| format!("[{}, {}]", j(n), opt(*l))).collect();
            out.push_str(&format!(
                ", \"erro\": {{\"code\": {}, \"message\": {}, \"suggestion\": {}, \"line\": {}, \"col\": {}, \"file\": {}, \"tipo\": {}, \"trace\": [{}], \"texto\": {}}}, \"sair\": null, \"interna\": null",
                j(&e.code),
                j(&e.message),
                e.suggestion.as_deref().map(|s| j(s)).unwrap_or_else(|| "null".into()),
                opt(e.line),
                opt(e.col),
                e.file.as_deref().map(|s| j(s)).unwrap_or_else(|| "null".into()),
                j(e.tipo.nome()),
                trace.join(", "),
                j(&erros::formatar(&e, None, false))
            ));
        }
        Err(erros::Falha::Saida(c)) => out.push_str(&format!(", \"erro\": null, \"sair\": {}, \"interna\": null", c)),
        Err(erros::Falha::Interrupcao) => out.push_str(", \"erro\": null, \"sair\": null, \"interna\": \"interrompido\""),
        Err(erros::Falha::Interna(m)) => out.push_str(&format!(", \"erro\": null, \"sair\": null, \"interna\": {}", j(&m))),
    }
    out.push('}');
    println!("{}", out);
    0
}
