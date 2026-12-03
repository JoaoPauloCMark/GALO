//! Leitura e escrita de arquivos de texto (UTF-8).
//!
//! Caminhos relativos partem da pasta do programa principal (não da pasta atual do terminal).
//! Como no Python, a leitura converte \r\n e \r em \n, e a escrita usa a quebra de linha do
//! sistema.

use super::*;
use std::io::{ErrorKind, Write};

pub fn registrar(r: &mut Registro) {
    r.f("ler_arquivo", "caminho", Some("texto"), None, "Conteúdo completo de um arquivo de texto.", ler_arquivo);
    r.f("ler_linhas", "caminho", Some("lista"), None, "Lista com as linhas de um arquivo de texto (sem as quebras de linha).", ler_linhas);
    r.f("escrever_arquivo", "caminho, conteudo", Some("nulo"), None, "Grava o conteúdo no arquivo, substituindo o que havia antes.", escrever_arquivo);
    r.f("anexar_arquivo", "caminho, conteudo", Some("nulo"), None, "Acrescenta o conteúdo ao final do arquivo (criando-o se não existir).", anexar_arquivo);
    r.f("arquivo_existe", "caminho", Some("booleano"), None, "Verdadeiro se existir um arquivo nesse caminho.", arquivo_existe);
    r.f("apagar_arquivo", "caminho", Some("nulo"), None, "Apaga o arquivo.", apagar_arquivo);
    r.f("listar_arquivos", "[pasta]", Some("lista"), Some("listar_arquivos([pasta])"), "Lista em ordem alfabética com os nomes dos itens de uma pasta.", listar_arquivos);
}

/// Texto do erro do sistema, sem o "(os error N)" que o Rust acrescenta.
pub fn texto_erro_so(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

fn erro_io(acao: &str, caminho: &str, e: &std::io::Error) -> Falha {
    match e.kind() {
        ErrorKind::NotFound => erro_s(
            "G313",
            format!("O arquivo \"{}\" não foi encontrado.", caminho),
            "Verifique o nome e a pasta do arquivo. Caminhos relativos partem da pasta do programa principal.",
        ),
        ErrorKind::IsADirectory => erro("G313", format!("\"{}\" é uma pasta, não um arquivo.", caminho)),
        ErrorKind::PermissionDenied => erro("G313", format!("Sem permissão para {} \"{}\".", acao, caminho)),
        _ => erro("G313", format!("Não foi possível {} \"{}\": {}.", acao, caminho, texto_erro_so(e))),
    }
}

/// Novas linhas universais do Python: \r\n e \r viram \n.
pub fn normalizar_linhas(s: String) -> String {
    if !s.contains('\r') {
        return s;
    }
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// Lê um arquivo de texto como o open(..., encoding="utf-8").read() do Python.
pub fn ler_texto(caminho_real: &str) -> Result<Result<String, ()>, std::io::Error> {
    let meta = std::fs::metadata(caminho_real)?;
    if meta.is_dir() {
        return Err(std::io::Error::new(ErrorKind::IsADirectory, "Is a directory"));
    }
    let bytes = std::fs::read(caminho_real)?;
    match String::from_utf8(bytes) {
        Ok(s) => Ok(Ok(normalizar_linhas(s))),
        Err(_) => Ok(Err(())),
    }
}

fn ler(vm: &mut Vm, fname: &str, a: &[Valor]) -> Res<String> {
    let c = exige_texto(fname, 1, &a[0])?;
    let real = vm.resolve_path(&c.s);
    match ler_texto(&real) {
        Ok(Ok(s)) => Ok(s),
        Ok(Err(())) => Err(erro("G313", format!("O arquivo \"{}\" não é um arquivo de texto UTF-8.", c.s))),
        Err(e) => Err(erro_io("ler", &c.s, &e)),
    }
}

fn ler_arquivo(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(ler(vm, "ler_arquivo", a)?))
}

fn ler_linhas(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let s = ler(vm, "ler_arquivo", a)?;
    let linhas = crate::nomes::py_splitlines(&s);
    if s.is_ascii() {
        return Ok(Valor::lista(linhas.into_iter().map(|l| Valor::Texto(Texto::de_ascii(l))).collect()));
    }
    Ok(Valor::lista(linhas.into_iter().map(Valor::texto).collect()))
}

fn para_disco(s: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) {
        std::borrow::Cow::Owned(s.replace('\n', "\r\n"))
    } else {
        std::borrow::Cow::Borrowed(s)
    }
}

fn gravar(vm: &mut Vm, fname: &str, a: &[Valor], anexar: bool) -> Res<Valor> {
    let c = exige_texto(fname, 1, &a[0])?;
    let conteudo = display(&a[1])?;
    let real = vm.resolve_path(&c.s);
    let r = (|| -> std::io::Result<()> {
        if std::path::Path::new(&real).is_dir() {
            return Err(std::io::Error::new(ErrorKind::IsADirectory, "Is a directory"));
        }
        let mut f = std::fs::OpenOptions::new().write(true).create(true).append(anexar).truncate(!anexar).open(&real)?;
        f.write_all(para_disco(&conteudo).as_bytes())?;
        Ok(())
    })();
    match r {
        Ok(()) => Ok(Valor::Nulo),
        Err(e) => Err(erro_io("escrever em", &c.s, &e)),
    }
}

fn escrever_arquivo(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    gravar(vm, "escrever_arquivo", a, false)
}

fn anexar_arquivo(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    gravar(vm, "anexar_arquivo", a, true)
}

fn arquivo_existe(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let c = exige_texto("arquivo_existe", 1, &a[0])?;
    Ok(Valor::Bool(std::path::Path::new(&vm.resolve_path(&c.s)).is_file()))
}

fn apagar_arquivo(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let c = exige_texto("apagar_arquivo", 1, &a[0])?;
    let real = vm.resolve_path(&c.s);
    let r = if std::path::Path::new(&real).is_dir() {
        Err(std::io::Error::new(ErrorKind::IsADirectory, "Is a directory"))
    } else {
        std::fs::remove_file(&real)
    };
    match r {
        Ok(()) => Ok(Valor::Nulo),
        Err(e) => Err(erro_io("apagar", &c.s, &e)),
    }
}

fn listar_arquivos(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let pasta_v = a.first().cloned().unwrap_or_else(|| Valor::texto("."));
    let pasta = exige_texto("listar_arquivos", 1, &pasta_v)?;
    let real = vm.resolve_path(&pasta.s);
    match std::fs::read_dir(&real) {
        Ok(it) => {
            let mut nomes: Vec<String> = it.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            nomes.sort();
            Ok(Valor::lista(nomes.into_iter().map(Valor::texto).collect()))
        }
        Err(e) => {
            let e = if e.kind() == ErrorKind::NotFound || std::path::Path::new(&real).is_dir() {
                e
            } else if std::path::Path::new(&real).exists() {
                std::io::Error::new(ErrorKind::NotADirectory, "Not a directory")
            } else {
                e
            };
            Err(erro_io("listar", &pasta.s, &e))
        }
    }
}
