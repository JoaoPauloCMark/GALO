//! Comando de linha `galo`.

use crate::bytecode::{self, Programa};
use crate::compilador::{self, FalhaCompilacao, Opcoes};
use crate::erros::{self, Falha, GaloErro, Tipo};
use crate::vm::{self, Vm};
use std::collections::HashMap;
use std::io::Write;

pub const EXIT_OK: i32 = 0;
pub const EXIT_COMPILE_ERROR: i32 = 1;
pub const EXIT_RUNTIME_ERROR: i32 = 2;
pub const EXIT_FILE_ERROR: i32 = 3;
pub const EXIT_INTERNAL_ERROR: i32 = 70;
pub const EXIT_USAGE: i32 = 64;
pub const EXIT_INTERRUPTED: i32 = 130;

pub fn usage() -> String {
    format!(
        "GALO {v} — linguagem de programação em português

Uso:
  galo executar <arquivo.galo> [argumentos...]   Compila e executa um programa
  galo compilar <arquivo.galo> [-o saída.galoc]  Gera o bytecode (.galoc)
  galo rodar <arquivo.galoc> [argumentos...]     Executa um programa compilado
  galo verificar <arquivo.galo> [--json]         Procura erros sem executar
  galo repl                                      Modo interativo
  galo desmontar <arquivo.galo|arquivo.galoc>    Mostra o bytecode gerado
  galo tokens <arquivo.galo>                     Mostra os tokens (depuração)
  galo ast <arquivo.galo>                        Mostra a árvore sintática (depuração)
  galo lsp                                       Servidor de linguagem para editores
  galo extensao                                  Instala a extensão nos editores (VS Code, Cursor...)
  galo abrir <arquivo.galo>                      Executa e espera Enter no fim (duplo clique)
  galo --versao                                  Mostra a versão
  galo ajuda                                     Mostra esta ajuda

Atalhos:
  galo programa.galo     é o mesmo que  galo executar programa.galo
  galo programa.galoc    é o mesmo que  galo rodar programa.galoc

Opções:
  --limite-pilha N   Máximo de chamadas de função aninhadas (padrão: {m})
  --sem-cor          Não usa cores nas mensagens de erro
  --formato-curto    Erros em uma linha (arquivo:linha:coluna: erro [código]: mensagem)

Códigos de saída: 0 sucesso, 1 erro de compilação, 2 erro de execução,
3 erro de arquivo/bytecode, 64 uso incorreto, 130 interrompido.
",
        v = bytecode::VERSAO_GALO,
        m = vm::DEFAULT_MAX_FRAMES
    )
}

const VERSION_ALIASES: &[&str] = &["--versao", "--versão", "-v", "versao", "versão", "--version"];
const HELP_ALIASES: &[&str] = &["ajuda", "--ajuda", "-h", "--help", "help", "-a"];
const COMMANDS: &[&str] = &["executar", "compilar", "rodar", "verificar", "desmontar", "tokens", "ast", "repl", "lsp", "extensao", "extensão", "abrir"];
const PASSTHROUGH: &[&str] = &["executar", "rodar", "abrir"];

/// Saída padrão com buffer (as mensagens de erro vão para a saída de erros).
pub fn out(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes());
}

pub fn flush_out() {
    let _ = std::io::stdout().flush();
}

fn eprint_(s: &str) {
    let mut e = std::io::stderr().lock();
    let _ = e.write_all(s.as_bytes());
    let _ = e.flush();
}

fn usage_error(msg: &str) -> i32 {
    eprint_(&format!("galo: {}\nUse 'galo ajuda' para ver os comandos disponíveis.\n", msg));
    EXIT_USAGE
}

fn file_error(msg: String, sugestao: Option<&str>) -> GaloErro {
    let mut e = GaloErro::novo(Tipo::Arquivo, "G501", msg);
    e.suggestion = sugestao.map(|s| s.to_string());
    e
}

pub fn read_source(path: &str) -> Result<String, GaloErro> {
    let meta = std::fs::metadata(path);
    if let Ok(m) = &meta {
        if m.is_dir() {
            return Err(file_error(format!("\"{}\" é uma pasta, não um arquivo.", path), None));
        }
    }
    match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(s) => Ok(crate::stdlib::arquivos::normalizar_linhas(s)),
            Err(_) => Err(file_error(
                format!("O arquivo \"{}\" não está em UTF-8.", path),
                Some("Salve o arquivo com a codificação UTF-8 no seu editor."),
            )),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(file_error(
            format!("O arquivo \"{}\" não foi encontrado.", path),
            Some("Verifique o nome do arquivo e a pasta atual do terminal."),
        )),
        Err(e) => Err(file_error(format!("Não foi possível ler \"{}\": {}.", path, crate::stdlib::arquivos::texto_erro_so(&e)), None)),
    }
}

fn read_bytes(path: &str) -> Result<Vec<u8>, GaloErro> {
    if std::path::Path::new(path).is_dir() {
        return Err(file_error(format!("\"{}\" é uma pasta, não um arquivo.", path), None));
    }
    match std::fs::read(path) {
        Ok(b) => Ok(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(file_error(
            format!("O arquivo \"{}\" não foi encontrado.", path),
            Some("Para gerar o bytecode, use: galo compilar programa.galo"),
        )),
        Err(e) => Err(file_error(format!("Não foi possível ler \"{}\": {}.", path, crate::stdlib::arquivos::texto_erro_so(&e)), None)),
    }
}

fn source_for<'a>(err: &GaloErro, sources: &'a HashMap<String, String>, default: Option<&'a str>) -> Option<&'a str> {
    if let Some(f) = &err.file {
        if let Some(s) = sources.get(f) {
            return Some(s);
        }
    }
    default
}

pub fn print_compilation_error(exc: &FalhaCompilacao, source: &str) {
    for e in &exc.erros {
        erros::imprimir(e, source_for(e, &exc.fontes, Some(source)));
    }
    for w in &exc.avisos {
        erros::imprimir(w, source_for(w, &exc.fontes, Some(source)));
    }
    let n = exc.erros.len();
    let s = if n != 1 { "s" } else { "" };
    eprint_(&format!("{} erro{} encontrado{}. O programa não foi executado.\n", n, s, s));
}

struct Opts {
    max_frames: Option<usize>,
    output: Option<String>,
    json: bool,
}

fn parse_options(args: &[String], passthrough: bool) -> Result<(Vec<String>, Opts), String> {
    let mut opts = Opts { max_frames: None, output: None, json: false };
    let mut rest: Vec<String> = Vec::new();
    let mut i = 0;
    let eh_digito = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    while i < args.len() {
        let a = &args[i];
        if passthrough && !rest.is_empty() {
            rest.push(a.clone());
        } else if a == "--limite-pilha" {
            if i + 1 >= args.len() || !eh_digito(&args[i + 1]) {
                return Err("--limite-pilha precisa de um número inteiro positivo".into());
            }
            opts.max_frames = Some(args[i + 1].parse::<usize>().unwrap_or(usize::MAX).max(10));
            i += 1;
        } else if let Some(v) = a.strip_prefix("--limite-pilha=") {
            if !eh_digito(v) {
                return Err("--limite-pilha precisa de um número inteiro positivo".into());
            }
            opts.max_frames = Some(v.parse::<usize>().unwrap_or(usize::MAX).max(10));
        } else if a == "-o" || a == "--saida" || a == "--saída" {
            if i + 1 >= args.len() {
                return Err(format!("{} precisa do nome do arquivo de saída", a));
            }
            opts.output = Some(args[i + 1].clone());
            i += 1;
        } else if a == "--json" {
            opts.json = true;
        } else if a.starts_with('-') && a != "-" {
            return Err(format!("opção desconhecida: {}", a));
        } else {
            rest.push(a.clone());
        }
        i += 1;
    }
    Ok((rest, opts))
}

pub fn nova_saida_padrao() -> Box<dyn Write> {
    use std::io::IsTerminal;
    if std::io::stdout().is_terminal() {
        Box::new(std::io::stdout())
    } else {
        Box::new(std::io::BufWriter::with_capacity(1 << 16, std::io::stdout()))
    }
}

fn run_module(programa: &Programa, source: Option<&str>, args: Vec<String>, max_frames: usize, sources: &HashMap<String, String>, base_dir: Option<String>) -> i32 {
    crate::interrupcao::instalar();
    let mut m = Vm::nova(vm::Saida::Padrao(nova_saida_padrao()), vm::Entrada::Padrao, args, max_frames);
    if let Some(b) = base_dir {
        m.base_dir = b;
    }
    let r = m.run(programa);
    m.flush();
    flush_out();
    match r {
        Ok(_) => EXIT_OK,
        Err(Falha::Erro(e)) => {
            let padrao = if e.file.as_deref() == Some(programa.source_name.as_str()) { source } else { None };
            erros::imprimir(&e, source_for(&e, sources, padrao));
            EXIT_RUNTIME_ERROR
        }
        Err(Falha::Saida(c)) => c,
        Err(Falha::Interrupcao) => {
            eprint_("\nExecução interrompida.\n");
            EXIT_INTERRUPTED
        }
        Err(Falha::Interna(msg)) => {
            interno(&msg);
            EXIT_INTERNAL_ERROR
        }
    }
}

fn interno(msg: &str) {
    eprint_(&format!(
        "Erro interno da GALO: {}\nIsto é uma falha da implementação, não do seu programa. Execute com GALO_DEPURAR=1 para ver detalhes.\n",
        msg
    ));
}

fn abs_dir(path: &str) -> String {
    compilador::modulos::dirname(&compilador::modulos::abspath(path))
}

// ---------------------------------------------------------------- comandos

fn cmd_executar(args: &[String], opts: &Opts) -> Result<i32, GaloErro> {
    if args.is_empty() {
        return Ok(usage_error("informe o arquivo a executar: galo executar programa.galo"));
    }
    let path = &args[0];
    if path.ends_with(".galoc") {
        return cmd_rodar(args, opts);
    }
    let source = read_source(path)?;
    let r = match compilador::compile_source(&source, path, Opcoes::default()) {
        Ok(r) => r,
        Err(exc) => {
            print_compilation_error(&exc, &source);
            return Ok(EXIT_COMPILE_ERROR);
        }
    };
    let sources: HashMap<String, String> = r.fontes.iter().cloned().collect();
    Ok(run_module(&r.programa, Some(&source), args[1..].to_vec(), opts.max_frames.unwrap_or(vm::DEFAULT_MAX_FRAMES), &sources, Some(abs_dir(path))))
}

fn cmd_compilar(args: &[String], opts: &Opts) -> Result<i32, GaloErro> {
    if args.is_empty() {
        return Ok(usage_error("informe o arquivo a compilar: galo compilar programa.galo"));
    }
    if args.len() > 1 {
        return Ok(usage_error("o comando compilar recebe apenas um arquivo"));
    }
    let path = &args[0];
    let source = read_source(path)?;
    let nome = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = abs_dir(path);
    let r = match compilador::compile_source(&source, &nome, Opcoes { base_dir: Some(&dir), ..Default::default() }) {
        Ok(r) => r,
        Err(exc) => {
            print_compilation_error(&exc, &source);
            return Ok(EXIT_COMPILE_ERROR);
        }
    };
    for w in &r.avisos {
        erros::imprimir(w, Some(&source));
    }
    let output = match &opts.output {
        Some(o) => o.clone(),
        None => {
            let p = std::path::Path::new(path);
            let stem = match p.extension() {
                Some(_) => path[..path.len() - p.extension().unwrap().len() - 1].to_string(),
                None => path.clone(),
            };
            format!("{}.galoc", stem)
        }
    };
    let data = bytecode::dump_module(&r.programa);
    if let Err(e) = std::fs::write(&output, &data) {
        return Err(file_error(format!("Não foi possível gravar \"{}\": {}.", output, crate::stdlib::arquivos::texto_erro_so(&e)), None));
    }
    out(&format!("Compilado: {} -> {} ({} bytes, formato v{})\n", path, output, data.len(), bytecode::VERSAO_BYTECODE));
    Ok(EXIT_OK)
}

fn source_near(galoc: &str, source_name: &str) -> Option<String> {
    if source_name.is_empty() {
        return None;
    }
    for c in [compilador::modulos::join(&abs_dir(galoc), source_name), source_name.to_string()] {
        if let Ok(b) = std::fs::read(&c) {
            if let Ok(s) = String::from_utf8(b) {
                return Some(crate::stdlib::arquivos::normalizar_linhas(s));
            }
        }
    }
    None
}

fn cmd_rodar(args: &[String], opts: &Opts) -> Result<i32, GaloErro> {
    if args.is_empty() {
        return Ok(usage_error("informe o arquivo compilado: galo rodar programa.galoc"));
    }
    let path = &args[0];
    if path.ends_with(".galo") {
        eprint_(&format!("galo: '{}' é código-fonte; executando com 'galo executar'.\n", path));
        return cmd_executar(args, opts);
    }
    let programa = bytecode::load_module(&read_bytes(path)?, path)?;
    let mut nomes = vec![programa.source_name.clone()];
    nomes.extend(programa.modules.iter().map(|m| m.name.clone()));
    let mut sources = HashMap::new();
    for n in nomes {
        if let Some(s) = source_near(path, &n) {
            sources.insert(n, s);
        }
    }
    let principal = sources.get(&programa.source_name).cloned();
    Ok(run_module(&programa, principal.as_deref(), args[1..].to_vec(), opts.max_frames.unwrap_or(vm::DEFAULT_MAX_FRAMES), &sources, Some(abs_dir(path))))
}

fn json_texto(s: &str) -> String {
    let mut o = String::new();
    crate::stdlib::json::escapar_json(s, &mut o);
    o
}

fn json_opt(s: &Option<String>) -> String {
    s.as_ref().map(|x| json_texto(x)).unwrap_or_else(|| "null".into())
}

fn json_int(v: Option<i64>) -> String {
    v.map(|x| x.to_string()).unwrap_or_else(|| "null".into())
}

/// d.to_dict() serializado como json.dumps(..., indent=2) dentro de uma lista.
fn diag_json(d: &GaloErro) -> String {
    let campos = [
        ("codigo", json_texto(&d.code)),
        ("tipo", json_texto(d.tipo.nome())),
        ("gravidade", json_texto(if d.is_warning() { "aviso" } else { "erro" })),
        ("mensagem", json_texto(&d.message)),
        ("sugestao", json_opt(&d.suggestion)),
        ("arquivo", json_opt(&d.file)),
        ("linha", json_int(d.line)),
        ("coluna", json_int(d.col)),
        ("comprimento", d.length.to_string()),
    ];
    let linhas: Vec<String> = campos.iter().map(|(k, v)| format!("    \"{}\": {}", k, v)).collect();
    format!("  {{\n{}\n  }}", linhas.join(",\n"))
}

fn cmd_verificar(args: &[String], opts: &Opts) -> Result<i32, GaloErro> {
    if args.is_empty() {
        return Ok(usage_error("informe o arquivo a verificar: galo verificar programa.galo"));
    }
    let mut status = EXIT_OK;
    let mut report: Vec<String> = Vec::new();
    for path in args {
        let source = read_source(path)?;
        let dir = abs_dir(path);
        let diags = compilador::check_source(&source, path, Some(&dir));
        let errors: Vec<&GaloErro> = diags.iter().filter(|d| !d.is_warning()).collect();
        let warnings: Vec<&GaloErro> = diags.iter().filter(|d| d.is_warning()).collect();
        if !errors.is_empty() {
            status = EXIT_COMPILE_ERROR;
        }
        if opts.json {
            report.extend(diags.iter().map(diag_json));
            continue;
        }
        let mut sources: HashMap<String, Option<String>> = HashMap::new();
        for d in &diags {
            if let Some(f) = &d.file {
                if f != path && !sources.contains_key(f) {
                    let s = read_source(&compilador::modulos::join(&dir, f)).ok();
                    sources.insert(f.clone(), s);
                }
            }
        }
        for d in &diags {
            let fonte = match &d.file {
                None => Some(source.as_str()),
                Some(f) if f == path => Some(source.as_str()),
                Some(f) => sources.get(f).and_then(|s| s.as_deref()),
            };
            erros::imprimir(d, fonte);
        }
        if !errors.is_empty() {
            eprint_(&format!("{}: {} erro(s), {} aviso(s).\n", path, errors.len(), warnings.len()));
        } else {
            let extra = if warnings.is_empty() { String::new() } else { format!(" ({} aviso(s))", warnings.len()) };
            out(&format!("{}: nenhum erro encontrado{}.\n", path, extra));
        }
    }
    if opts.json {
        if report.is_empty() {
            out("[]\n");
        } else {
            out(&format!("[\n{}\n]\n", report.join(",\n")));
        }
    }
    Ok(status)
}

fn cmd_desmontar(args: &[String], _opts: &Opts) -> Result<i32, GaloErro> {
    if args.is_empty() {
        return Ok(usage_error("informe o arquivo: galo desmontar programa.galo"));
    }
    let path = &args[0];
    let programa = if path.ends_with(".galoc") {
        bytecode::load_module(&read_bytes(path)?, path)?
    } else {
        let source = read_source(path)?;
        match compilador::compile_source(&source, path, Opcoes::default()) {
            Ok(r) => r.programa,
            Err(exc) => {
                print_compilation_error(&exc, &source);
                return Ok(EXIT_COMPILE_ERROR);
            }
        }
    };
    if let Some(n) = &programa.program_name {
        out(&format!("programa \"{}\"  (origem: {}, GALO {})\n\n", n, programa.source_name, programa.galo_version));
    }
    out(&(bytecode::disassemble_module(&programa).join("\n") + "\n"));
    Ok(EXIT_OK)
}

fn pad_dir(s: &str, n: usize) -> String {
    let c = s.chars().count();
    if c >= n {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(n - c))
    }
}

fn cmd_tokens(args: &[String], _opts: &Opts) -> Result<i32, GaloErro> {
    if args.is_empty() {
        return Ok(usage_error("informe o arquivo: galo tokens programa.galo"));
    }
    let source = read_source(&args[0])?;
    let toks = match compilador::lexer::tokenize(&source, Some(&args[0])) {
        Ok(t) => t,
        Err(e) => {
            erros::imprimir(&e, Some(&source));
            return Ok(EXIT_COMPILE_ERROR);
        }
    };
    let mut s = String::new();
    for t in &toks {
        let value = if t.kind == "NL" || t.kind == "EOF" { String::new() } else { t.valor_texto() };
        s.push_str(&format!("{:>4}:{} {} {}\n", t.line, pad_dir(&t.col.to_string(), 4), pad_dir(t.kind, 12), value));
    }
    out(&s);
    Ok(EXIT_OK)
}

fn cmd_ast(args: &[String], _opts: &Opts) -> Result<i32, GaloErro> {
    if args.is_empty() {
        return Ok(usage_error("informe o arquivo: galo ast programa.galo"));
    }
    let source = read_source(&args[0])?;
    match compilador::parse_source(&source, &args[0], false) {
        Ok(p) => {
            out(&(compilador::ast::dump_programa(&p) + "\n"));
            Ok(EXIT_OK)
        }
        Err(e) => {
            erros::imprimir(&e, Some(&source));
            Ok(EXIT_COMPILE_ERROR)
        }
    }
}

fn cmd_abrir(args: &[String], opts: &Opts) -> i32 {
    let codigo = match cmd_executar(args, opts) {
        Ok(c) => c,
        Err(e) => {
            erros::imprimir(&e, None);
            EXIT_FILE_ERROR
        }
    };
    flush_out();
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        let aviso = if codigo == EXIT_OK { "Programa terminado." } else { "O programa terminou com erro." };
        out(&format!("\n{} Pressione Enter para fechar...", aviso));
        flush_out();
        let mut l = String::new();
        let _ = std::io::stdin().read_line(&mut l);
    }
    codigo
}

pub fn main(argv: Vec<String>) -> i32 {
    let mut argv = argv;
    if let Some(i) = argv.iter().position(|a| a == "--sem-cor") {
        argv.remove(i);
        std::env::set_var("GALO_SEM_COR", "1");
    }
    if let Some(i) = argv.iter().position(|a| a == "--formato-curto") {
        argv.remove(i);
        std::env::set_var("GALO_FORMATO", "curto");
    }
    if argv.is_empty() {
        out(&(usage() + "\n"));
        flush_out();
        return EXIT_OK;
    }
    let mut cmd = argv[0].clone();
    if VERSION_ALIASES.contains(&cmd.as_str()) {
        out(&format!("GALO {} (bytecode v{}, nativo)\n", bytecode::VERSAO_GALO, bytecode::VERSAO_BYTECODE));
        flush_out();
        return EXIT_OK;
    }
    if HELP_ALIASES.contains(&cmd.as_str()) {
        out(&(usage() + "\n"));
        flush_out();
        return EXIT_OK;
    }
    if cmd.ends_with(".galo") || cmd.ends_with(".galoc") {
        argv.insert(0, if cmd.ends_with(".galo") { "executar".into() } else { "rodar".into() });
        cmd = argv[0].clone();
    }
    if cmd == "__teste-galoc" {
        return crate::teste_galoc(&argv[1..]);
    }
    if cmd == "__teste-lote" {
        return crate::teste_lote(&argv[1..]);
    }
    if cmd == "__teste-fonte" {
        return crate::teste_fonte(&argv[1..]);
    }
    if !COMMANDS.contains(&cmd.as_str()) {
        let cmds: Vec<String> = COMMANDS.iter().map(|s| s.to_string()).collect();
        let close = crate::difflib::get_close_matches(&cmd, &cmds, 1, 0.6);
        let hint = close.first().map(|c| format!(" Você quis dizer '{}'?", c)).unwrap_or_default();
        return usage_error(&format!("comando desconhecido '{}'.{}", cmd, hint));
    }
    if cmd == "extensao" || cmd == "extensão" {
        let r = crate::editores::instalar_extensao(&argv[1..]);
        flush_out();
        return r;
    }
    let (args, opts) = match parse_options(&argv[1..], PASSTHROUGH.contains(&cmd.as_str())) {
        Ok(x) => x,
        Err(m) => return usage_error(&m),
    };
    let r = match cmd.as_str() {
        "executar" => cmd_executar(&args, &opts),
        "compilar" => cmd_compilar(&args, &opts),
        "rodar" => cmd_rodar(&args, &opts),
        "verificar" => cmd_verificar(&args, &opts),
        "desmontar" => cmd_desmontar(&args, &opts),
        "tokens" => cmd_tokens(&args, &opts),
        "ast" => cmd_ast(&args, &opts),
        "repl" => Ok(crate::repl::run_repl()),
        "lsp" => Ok(crate::lsp::serve()),
        "abrir" => Ok(cmd_abrir(&args, &opts)),
        _ => Ok(EXIT_USAGE),
    };
    flush_out();
    match r {
        Ok(c) => c,
        Err(e) => {
            erros::imprimir(&e, None);
            EXIT_FILE_ERROR
        }
    }
}
