//! Web: servidor HTTP com rotas, respostas, cliente HTTP e entrega de GALO para o navegador.
//!
//!     defina app como criar_servidor()
//!     app.rota("GET", "/api/tarefas/<id:inteiro>", função(pedido)
//!         retorne {"id": pedido.parâmetros.id}
//!     fim)
//!     app.arquivos("/", "publico")        # arquivos estáticos
//!     app.cliente("/app.galoc", "cliente.galo")   # programa GALO que roda no navegador
//!     app.iniciar(8000)
//!
//! O código GALO roda numa única thread (a da máquina virtual); a rede é atendida por várias
//! threads, que leem os pedidos, entregam à máquina virtual e devolvem as respostas. Conexões
//! HTTP/1.1 são mantidas abertas entre pedidos (keep-alive).

use super::json::{codificar, J};
use super::*;
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

pub const GALO_JS: &[u8] = include_bytes!("../../../galo/web/galo.js");

pub fn registrar(r: &mut Registro) {
    r.f("resposta", "corpo, [status], [cabecalhos]", None, Some("resposta(corpo, [status], [cabeçalhos])"), "Resposta HTTP completa. Textos são enviados como estão (HTML por padrão);\nmapas, listas e registros viram JSON.", resposta);
    r.f("resposta_json", "valor, [status], [cabecalhos]", None, Some("resposta_json(valor, [status], [cabeçalhos])"), "Resposta HTTP com o valor convertido em JSON.", resposta_json);
    r.f("resposta_html", "texto, [status], [cabecalhos]", None, Some("resposta_html(texto, [status], [cabeçalhos])"), "Resposta HTTP com uma página HTML.", resposta_html);
    r.f("redirecionar", "endereco, [status]", None, Some("redirecionar(endereço, [status])"), "Resposta que manda o navegador para outro endereço (útil depois de enviar formulários).", redirecionar);
    r.f("criar_servidor", "", None, Some("criar_servidor()"), "Cria um servidor web. Métodos: rota(método, caminho, função), get/post/put/delete/patch(caminho, função),\narquivos(prefixo, pasta), antes(função), cliente(url, arquivo.galo), iniciar([porta], [host]), parar()\ne testar(método, caminho, [corpo], [cabeçalhos]).", criar_servidor);
    r.f("requisitar", "url, [opcoes]", Some("mapa"), Some("requisitar(endereço, [opções])"), "Faz uma requisição HTTP e espera a resposta. Opções (mapa): \"método\", \"cabeçalhos\", \"json\"\n(valor enviado como JSON), \"corpo\" (texto) e \"tempo_limite\" (segundos).\nDevolve um mapa com status, ok, corpo, cabeçalhos e json (corpo já convertido, quando for JSON).", requisitar);
    r.f("buscar", "url, opcoes, ao_concluir", Some("nulo"), Some("buscar(endereço, opções, ao_concluir)"), "Como requisitar(), mas entrega a resposta para a função ao_concluir(resposta).\nNo navegador a requisição não bloqueia a página; no servidor ela é feita na hora.\nAssim o mesmo código funciona nos dois lados. Se a rede falhar, a resposta tem\nstatus 0, ok falso e o campo \"erro\" com a explicação.", buscar);
}

pub fn status_texto(s: u16) -> &'static str {
    match s {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        413 => "Request Entity Too Large",
        415 => "Unsupported Media Type",
        418 => "I'm a Teapot",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

// ---------------------------------------------------------------- respostas

#[derive(Clone)]
pub struct Resposta {
    pub status: u16,
    pub cabecalhos: Vec<(String, String)>,
    pub corpo: Vec<u8>,
}

fn por_padrao(h: &mut Vec<(String, String)>, k: &str, v: &str) {
    if !h.iter().any(|(c, _)| c == k) {
        h.push((k.to_string(), v.to_string()));
    }
}

fn por_cabecalho(h: &mut Vec<(String, String)>, k: &str, v: &str) {
    if let Some(e) = h.iter_mut().find(|(c, _)| c == k) {
        e.1 = v.to_string();
    } else {
        h.push((k.to_string(), v.to_string()));
    }
}

fn objeto_resposta(r: Resposta) -> Valor {
    let r = Rc::new(r);
    let obj = Objeto::novo("Resposta", Box::new(r.clone()));
    let r1 = r.clone();
    objeto_prop(&obj, "status", move |_vm| Ok(Valor::Int(r1.status as i64)));
    let r2 = r.clone();
    objeto_prop(&obj, "corpo", move |_vm| Ok(Valor::texto(String::from_utf8_lossy(&r2.corpo).into_owned())));
    let r3 = r.clone();
    objeto_prop(&obj, "cabeçalhos", move |_vm| {
        let mut m = MapaInterno::default();
        for (k, v) in &r3.cabecalhos {
            let t = Texto::de(k);
            m.por_chave(Chave::Texto(t.clone()), Valor::Texto(t), Valor::texto(v.clone()));
        }
        Ok(Valor::mapa(m))
    });
    Valor::Objeto(obj)
}

fn str_chave(k: &Valor) -> Res<String> {
    Ok(match k {
        Valor::Bool(true) => "True".into(),
        Valor::Bool(false) => "False".into(),
        Valor::Nulo => "None".into(),
        _ => display(k)?,
    })
}

fn cabecalhos(fname: &str, c: Option<&Valor>) -> Res<Vec<(String, String)>> {
    match c {
        None | Some(Valor::Nulo) => Ok(Vec::new()),
        Some(v) => {
            let m = exige_mapa(fname, 3, v)?;
            let mut h = Vec::new();
            for (k, x) in m.m.borrow().itens() {
                por_cabecalho(&mut h, &str_chave(&k)?, &display(&x)?);
            }
            Ok(h)
        }
    }
}

fn status_de(fname: &str, s: Option<&Valor>, padrao: i64) -> Res<u16> {
    let v = s.cloned().unwrap_or(Valor::Int(padrao));
    exige_inteiro(fname, 2, &v)?;
    let n = inteiro_i64(&v);
    if !(100..=599).contains(&n) {
        return Err(erro("G322", format!("O código de status HTTP {} é inválido (use de 100 a 599).", repr_simples(&v))));
    }
    Ok(n as u16)
}

const HTML: &str = "text/html; charset=utf-8";
const JSON_CT: &str = "application/json; charset=utf-8";

fn resposta(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let mut h = cabecalhos("resposta", a.get(2))?;
    let dados = match &a[0] {
        Valor::Texto(t) => {
            por_padrao(&mut h, "Content-Type", HTML);
            t.s.as_bytes().to_vec()
        }
        Valor::Nulo => Vec::new(),
        v => {
            let d = codificar(v, None)?.into_bytes();
            por_padrao(&mut h, "Content-Type", JSON_CT);
            d
        }
    };
    let status = status_de("resposta", a.get(1), 200)?;
    Ok(objeto_resposta(Resposta { status, cabecalhos: h, corpo: dados }))
}

fn resposta_json(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let mut h = cabecalhos("resposta_json", a.get(2))?;
    por_cabecalho(&mut h, "Content-Type", JSON_CT);
    let status = status_de("resposta_json", a.get(1), 200)?;
    let dados = codificar(&a[0], None)?.into_bytes();
    Ok(objeto_resposta(Resposta { status, cabecalhos: h, corpo: dados }))
}

fn resposta_html(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let mut h = cabecalhos("resposta_html", a.get(2))?;
    por_cabecalho(&mut h, "Content-Type", HTML);
    let status = status_de("resposta_html", a.get(1), 200)?;
    let dados = display(&a[0])?.into_bytes();
    Ok(objeto_resposta(Resposta { status, cabecalhos: h, corpo: dados }))
}

fn redirecionar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let e = exige_texto("redirecionar", 1, &a[0])?.s.to_string();
    let status = status_de("redirecionar", a.get(1), 303)?;
    Ok(objeto_resposta(Resposta { status, cabecalhos: vec![("Location".into(), e)], corpo: Vec::new() }))
}

fn converter_retorno(v: &Valor) -> Res<Resposta> {
    match v {
        Valor::Objeto(o) if o.tipo == "Resposta" => {
            let d = o.dados.borrow();
            match d.downcast_ref::<Rc<Resposta>>() {
                Some(r) => Ok((**r).clone()),
                None => Err(Falha::Interna("resposta inválida".into())),
            }
        }
        Valor::Texto(t) => Ok(Resposta { status: 200, cabecalhos: vec![("Content-Type".into(), HTML.into())], corpo: t.s.as_bytes().to_vec() }),
        Valor::Nulo => Ok(Resposta { status: 204, cabecalhos: Vec::new(), corpo: Vec::new() }),
        Valor::Mapa(_) | Valor::Lista(_) | Valor::Registro(_) | Valor::Int(_) | Valor::Grande(_) | Valor::Dec(_) | Valor::Bool(_) => Ok(Resposta {
            status: 200,
            cabecalhos: vec![("Content-Type".into(), JSON_CT.into())],
            corpo: codificar(v, None)?.into_bytes(),
        }),
        _ => Err(erro_s(
            "G326",
            format!("Uma rota devolveu {}, que não pode ser enviado como resposta.", artigo_de(v)),
            "Devolva um texto (HTML), um mapa/lista (JSON), nulo ou use resposta(...).",
        )),
    }
}

fn json_erro(status: u16, mensagem: &str, extra: Vec<(&str, J)>) -> Resposta {
    let mut pares = vec![("erro", J::Texto(mensagem.to_string()))];
    pares.extend(extra);
    Resposta {
        status,
        cabecalhos: vec![("Content-Type".into(), JSON_CT.into())],
        corpo: super::json::objeto_simples(&pares).into_bytes(),
    }
}

// ---------------------------------------------------------------- rotas

struct Rota {
    metodo: String,
    regex: fancy_regex::Regex,
    parametros: Vec<(String, String)>,
    funcao: Valor,
}

fn escapar_regex(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) || c.is_whitespace() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn nova_rota(metodo: &str, padrao: &str, funcao: Valor) -> Rota {
    let mut partes = String::new();
    let mut parametros = Vec::new();
    let mut pos = 0;
    let b = padrao;
    let mut i = 0;
    let chars: Vec<(usize, char)> = b.char_indices().collect();
    while i < chars.len() {
        let (bi, c) = chars[i];
        if c == '<' {
            // <([^<>:]+)(?::(inteiro|texto|caminho))?>
            let mut j = i + 1;
            while j < chars.len() && !"<>:".contains(chars[j].1) {
                j += 1;
            }
            if j > i + 1 && j < chars.len() {
                let nome: String = chars[i + 1..j].iter().map(|x| x.1).collect();
                let mut tipo = "texto".to_string();
                let mut k = j;
                let mut ok = false;
                if chars[j].1 == '>' {
                    ok = true;
                } else if chars[j].1 == ':' {
                    for t in ["inteiro", "texto", "caminho"] {
                        let fim = j + 1 + t.chars().count();
                        if fim < chars.len() && chars[j + 1..fim].iter().map(|x| x.1).collect::<String>() == t && chars[fim].1 == '>' {
                            tipo = t.to_string();
                            k = fim;
                            ok = true;
                            break;
                        }
                    }
                }
                if ok {
                    partes.push_str(&escapar_regex(&padrao[pos..bi]));
                    parametros.push((crate::nomes::py_strip(&nome).to_string(), tipo.clone()));
                    partes.push_str(match tipo.as_str() {
                        "inteiro" => r"(-?\d+)",
                        "caminho" => r"(.+)",
                        _ => r"([^/]+)",
                    });
                    let fim_b = chars[k].0 + 1;
                    pos = fim_b;
                    i = k + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    partes.push_str(&escapar_regex(&padrao[pos..]));
    let mut re = format!("^(?:{})", partes);
    if !padrao.ends_with('/') {
        re.push_str("/?");
    }
    re.push('$');
    Rota { metodo: metodo.to_string(), regex: fancy_regex::Regex::new(&re).unwrap_or_else(|_| fancy_regex::Regex::new("^$^").unwrap()), parametros, funcao }
}

// ---------------------------------------------------------------- servidor

#[derive(Default)]
struct Servidor {
    rotas: Vec<Rota>,
    estaticos: Vec<(String, String)>,
    antes: Vec<Valor>,
    clientes: Vec<(String, String)>,
    cache_clientes: Mapa_<String, (Vec<(String, Option<std::time::SystemTime>)>, Vec<u8>)>,
    saida: Option<i32>,
    parar: Option<Arc<AtomicBool>>,
}

struct Pedido {
    metodo: String,
    alvo: String,
    cabecalhos: Vec<(String, String)>,
    corpo: Vec<u8>,
}

fn com_servidor<T>(o: &Rc<Objeto>, f: impl FnOnce(&mut Servidor) -> T) -> T {
    let mut d = o.dados.borrow_mut();
    let s = d.downcast_mut::<RefCell<Servidor>>().expect("servidor");
    let mut s = s.borrow_mut();
    f(&mut s)
}

/// parse_qsl(texto, keep_blank_values=True).
pub fn parse_qsl(qs: &str) -> Vec<(String, String)> {
    let mut r = Vec::new();
    if qs.is_empty() {
        return r;
    }
    for nv in qs.split('&') {
        if nv.is_empty() {
            continue;
        }
        let (n, v) = match nv.split_once('=') {
            Some((n, v)) => (n, v),
            None => (nv, ""),
        };
        let n = super::seguranca::decodificar_url_texto(&n.replace('+', " "));
        let v = super::seguranca::decodificar_url_texto(&v.replace('+', " "));
        r.push((n, v));
    }
    r
}

fn mapa_de_pares(pares: &[(String, String)]) -> Valor {
    let mut m = MapaInterno::default();
    for (k, v) in pares {
        let t = Texto::de(k);
        m.por_chave(Chave::Texto(t.clone()), Valor::Texto(t), Valor::texto(v.clone()));
    }
    Valor::mapa(m)
}

/// Cookies de um cabeçalho Cookie (como SimpleCookie para os casos comuns).
fn ler_cookies(h: &str) -> Vec<(String, String)> {
    let reservados = ["expires", "path", "comment", "domain", "max-age", "secure", "httponly", "version", "samesite", "partitioned"];
    let mut out: Vec<(String, String)> = Vec::new();
    for parte in h.split(';') {
        let parte = parte.trim();
        if parte.is_empty() {
            continue;
        }
        let (k, v) = match parte.split_once('=') {
            Some((k, v)) => (k.trim(), v.trim()),
            None => continue,
        };
        if k.is_empty() || reservados.contains(&k.to_lowercase().as_str()) || k.starts_with('$') {
            continue;
        }
        let legal = k.chars().all(|c| c.is_alphanumeric() || "!#%&'~_`><@,:/$*+-.^|)(?}{=".contains(c));
        if !legal {
            continue;
        }
        let v = if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
            let interno = &v[1..v.len() - 1];
            let mut s = String::new();
            let cs: Vec<char> = interno.chars().collect();
            let mut i = 0;
            while i < cs.len() {
                if cs[i] == '\\' && i + 3 < cs.len() + 0 && cs[i + 1..i + 4].iter().all(|c| ('0'..='7').contains(c)) {
                    let o: String = cs[i + 1..i + 4].iter().collect();
                    s.push(char::from_u32(u32::from_str_radix(&o, 8).unwrap()).unwrap_or('?'));
                    i += 4;
                } else if cs[i] == '\\' && i + 1 < cs.len() {
                    s.push(cs[i + 1]);
                    i += 2;
                } else {
                    s.push(cs[i]);
                    i += 1;
                }
            }
            s
        } else {
            v.to_string()
        };
        if let Some(e) = out.iter_mut().find(|(c, _)| c == k) {
            e.1 = v;
        } else {
            out.push((k.to_string(), v));
        }
    }
    out
}

pub fn tipo_mime(caminho: &str) -> Option<&'static str> {
    let ext = std::path::Path::new(caminho).extension()?.to_str()?.to_lowercase();
    Some(match ext.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "txt" | "text" => "text/plain",
        "csv" => "text/csv",
        "md" | "markdown" => "text/markdown",
        "xml" => "text/xml",
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/vnd.microsoft.icon",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "wasm" => "application/wasm",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/x-wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "py" => "text/x-python",
        "sh" => "application/x-sh",
        _ => return None,
    })
}

fn arquivo(caminho: &str) -> Resposta {
    match std::fs::read(caminho) {
        Ok(dados) => {
            let mut tipo = tipo_mime(caminho).unwrap_or("application/octet-stream").to_string();
            if tipo.starts_with("text/") && !tipo.contains("charset") {
                tipo.push_str("; charset=utf-8");
            }
            Resposta { status: 200, cabecalhos: vec![("Content-Type".into(), tipo)], corpo: dados }
        }
        Err(_) => json_erro(404, "Arquivo não encontrado.", vec![]),
    }
}

fn estatico(s: &Servidor, caminho: &str) -> Option<Resposta> {
    for (prefixo, pasta) in &s.estaticos {
        let base = prefixo.trim_end_matches('/');
        if caminho != base && !caminho.starts_with(&format!("{}/", base)) {
            continue;
        }
        let mut relativo = caminho[base.len()..].trim_start_matches('/').to_string();
        if relativo.is_empty() {
            relativo = "index.html".into();
        }
        let juntado = std::path::Path::new(pasta).join(&relativo);
        let alvo = std::fs::canonicalize(&juntado).unwrap_or_else(|_| normalizar_caminho(&juntado));
        let raiz = std::fs::canonicalize(pasta).unwrap_or_else(|_| std::path::PathBuf::from(pasta));
        if alvo != raiz && !alvo.starts_with(&raiz) {
            return Some(json_erro(403, "Acesso negado.", vec![]));
        }
        let mut alvo = alvo;
        if alvo.is_dir() {
            alvo = alvo.join("index.html");
        }
        if alvo.is_file() {
            return Some(arquivo(&alvo.to_string_lossy()));
        }
    }
    None
}

/// Resolve "." e ".." sem tocar no disco (para caminhos que não existem).
fn normalizar_caminho(p: &std::path::Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            outro => out.push(outro.as_os_str()),
        }
    }
    out
}

fn cliente(vm: &mut Vm, o: &Rc<Objeto>, url: &str) -> Resposta {
    let fonte = com_servidor(o, |s| s.clientes.iter().find(|(u, _)| u == url).map(|(_, f)| f.clone())).unwrap_or_default();
    let mtime = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let em_cache = com_servidor(o, |s| s.cache_clientes.get(url).cloned());
    if let Some((arquivos, dados)) = em_cache {
        if arquivos.iter().all(|(p, t)| !std::path::Path::new(p).exists() || mtime(p) == *t) {
            return Resposta {
                status: 200,
                cabecalhos: vec![("Content-Type".into(), "application/octet-stream".into()), ("Cache-Control".into(), "no-cache".into())],
                corpo: dados,
            };
        }
    }
    let codigo = match super::arquivos::ler_texto(&fonte) {
        Ok(Ok(c)) => c,
        _ => return json_erro(500, &format!("Não foi possível ler {}.", fonte), vec![]),
    };
    let nome = std::path::Path::new(&fonte).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let pasta = std::path::Path::new(&fonte).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    match crate::compilador::compilar_fonte_arquivo(&codigo, &nome, &pasta) {
        Ok((programa, _avisos)) => {
            let dados = crate::bytecode::dump_module(&programa);
            let abs = std::fs::canonicalize(&fonte).map(|p| p.to_string_lossy().into_owned()).unwrap_or(fonte.clone());
            let dir = std::path::Path::new(&abs).parent().map(|p| p.to_path_buf()).unwrap_or_default();
            let mut arquivos = vec![abs.clone()];
            for m in &programa.modules {
                arquivos.push(dir.join(&m.name).to_string_lossy().into_owned());
            }
            let lista: Vec<(String, Option<std::time::SystemTime>)> =
                arquivos.into_iter().filter(|p| std::path::Path::new(p).exists()).map(|p| { let t = mtime(&p); (p, t) }).collect();
            com_servidor(o, |s| s.cache_clientes.insert(url.to_string(), (lista, dados.clone())));
            Resposta {
                status: 200,
                cabecalhos: vec![("Content-Type".into(), "application/octet-stream".into()), ("Cache-Control".into(), "no-cache".into())],
                corpo: dados,
            }
        }
        Err(falha) => {
            let mensagens: Vec<String> = falha
                .erros
                .iter()
                .map(|e| crate::erros::formatar(e, falha.fontes.get(e.file.as_deref().unwrap_or("")).map(|s| s.as_str()), false))
                .collect();
            for m in &mensagens {
                eprint!("{}\n\n", m);
            }
            let _ = vm;
            Resposta { status: 500, cabecalhos: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())], corpo: mensagens.join("\n\n").into_bytes() }
        }
    }
}

/// Atende um pedido (servidor real e testar()). Erros de rota viram respostas 500.
fn despachar(vm: &mut Vm, o: &Rc<Objeto>, p: &Pedido) -> Res<Resposta> {
    match despachar_interno(vm, o, p) {
        Ok(r) => Ok(r),
        Err(Falha::Saida(c)) => {
            com_servidor(o, |s| {
                s.saida = Some(c);
                if let Some(f) = &s.parar {
                    f.store(true, Ordering::SeqCst);
                }
            });
            Ok(json_erro(503, "O servidor está sendo encerrado.", vec![]))
        }
        Err(Falha::Erro(e)) => {
            eprintln!("[GALO] erro em {} {}: {}", p.metodo, p.alvo, crate::erros::formatar_curto(&e));
            if std::env::var_os("GALO_PRODUCAO").map_or(false, |v| !v.is_empty()) {
                return Ok(json_erro(500, "Erro interno no servidor.", vec![]));
            }
            Ok(json_erro(
                500,
                &e.message,
                vec![("código", J::Texto(e.code.clone())), ("linha", e.line.map(|l| J::Num(l.to_string())).unwrap_or(J::Nulo))],
            ))
        }
        Err(outra) => Err(outra),
    }
}

fn despachar_interno(vm: &mut Vm, o: &Rc<Objeto>, p: &Pedido) -> Res<Resposta> {
    let metodo = p.metodo.to_uppercase();
    // urlsplit: separa o caminho da consulta e do fragmento
    let sem_fragmento = p.alvo.split('#').next().unwrap_or("");
    let (caminho_bruto, consulta) = match sem_fragmento.split_once('?') {
        Some((c, q)) => (c.to_string(), q.to_string()),
        None => (sem_fragmento.to_string(), String::new()),
    };
    let caminho_bruto = if let Some(r) = caminho_bruto.strip_prefix("http://").or_else(|| caminho_bruto.strip_prefix("https://")) {
        r.find('/').map(|i| r[i..].to_string()).unwrap_or_default()
    } else if caminho_bruto.starts_with("//") {
        caminho_bruto[2..].find('/').map(|i| caminho_bruto[2 + i..].to_string()).unwrap_or_default()
    } else {
        caminho_bruto
    };
    let mut caminho = super::seguranca::decodificar_url_texto(&caminho_bruto);
    if caminho.is_empty() {
        caminho = "/".into();
    }
    if caminho == "/_galo/galo.js" {
        return Ok(Resposta {
            status: 200,
            cabecalhos: vec![("Content-Type".into(), "application/javascript; charset=utf-8".into())],
            corpo: GALO_JS.to_vec(),
        });
    }
    let eh_cliente = com_servidor(o, |s| s.clientes.iter().any(|(u, _)| *u == caminho));
    if eh_cliente && (metodo == "GET" || metodo == "HEAD") {
        return Ok(cliente(vm, o, &caminho));
    }
    // rotas que casam com o caminho
    let (escolhida, metodos_do_caminho) = com_servidor(o, |s| {
        let mut com_caminho = Vec::new();
        let mut escolhida = None;
        for (i, r) in s.rotas.iter().enumerate() {
            if let Ok(Some(c)) = r.regex.captures(&caminho) {
                com_caminho.push(r.metodo.clone());
                if escolhida.is_none() && (r.metodo == metodo || r.metodo == "*" || (metodo == "HEAD" && r.metodo == "GET")) {
                    let grupos: Vec<String> = (1..c.len()).map(|g| c.get(g).map_or("", |m| m.as_str()).to_string()).collect();
                    escolhida = Some((i, grupos, r.parametros.clone(), r.funcao.clone()));
                }
            }
        }
        (escolhida, com_caminho)
    });
    let Some((_, grupos, params, funcao)) = escolhida else {
        if metodo == "GET" || metodo == "HEAD" {
            if let Some(r) = com_servidor(o, |s| estatico(s, &caminho)) {
                return Ok(r);
            }
        }
        if !metodos_do_caminho.is_empty() {
            let mut permitidos = metodos_do_caminho.clone();
            permitidos.sort();
            permitidos.dedup();
            let mut r = json_erro(405, &format!("Método {} não permitido para {}.", metodo, caminho), vec![]);
            r.cabecalhos.push(("Allow".into(), permitidos.join(", ")));
            return Ok(r);
        }
        return Ok(json_erro(404, &format!("Nada encontrado em {}.", caminho), vec![]));
    };
    let mut parametros = MapaInterno::default();
    for ((nome, tipo), valor) in params.iter().zip(grupos.iter()) {
        let v = if tipo == "inteiro" {
            Valor::de_bigint(valor.parse::<num_bigint::BigInt>().unwrap_or_default())
        } else {
            Valor::texto(valor.clone())
        };
        let t = Texto::de(nome);
        parametros.por_chave(Chave::Texto(t.clone()), Valor::Texto(t), v);
    }
    let pedido = montar_pedido(&metodo, &caminho, &consulta, &p.cabecalhos, &p.corpo, Valor::mapa(parametros));
    let antes = com_servidor(o, |s| s.antes.clone());
    for f in antes {
        let r = vm.call_value(&f, vec![pedido.clone()])?;
        if !r.eh_nulo() {
            return converter_retorno(&r);
        }
    }
    let r = vm.call_value(&funcao, vec![pedido])?;
    converter_retorno(&r)
}

fn obter_cab<'a>(cab: &'a [(String, String)], k: &str) -> Option<&'a str> {
    cab.iter().rev().find(|(c, _)| c == k).map(|(_, v)| v.as_str())
}

fn montar_pedido(metodo: &str, caminho: &str, consulta: &str, cab: &[(String, String)], corpo: &[u8], parametros: Valor) -> Valor {
    let texto = String::from_utf8_lossy(corpo).into_owned();
    let tipo = obter_cab(cab, "content-type").unwrap_or("").to_string();
    let json = if tipo.contains("application/json") && !crate::nomes::py_strip(&texto).is_empty() {
        super::json::decodificar(&texto).unwrap_or(Valor::Nulo)
    } else {
        Valor::Nulo
    };
    let formulario = if tipo.contains("application/x-www-form-urlencoded") { mapa_de_pares(&parse_qsl(&texto)) } else { Valor::mapa_vazio() };
    let cookies = match obter_cab(cab, "cookie") {
        Some(c) => mapa_de_pares(&ler_cookies(c)),
        None => Valor::mapa_vazio(),
    };
    Valor::mapa_de(vec![
        ("método", Valor::texto(metodo)),
        ("caminho", Valor::texto(caminho)),
        ("parâmetros", parametros),
        ("consulta", mapa_de_pares(&parse_qsl(consulta))),
        ("cabeçalhos", mapa_de_pares(cab)),
        ("corpo", Valor::texto(texto)),
        ("json", json),
        ("formulário", formulario),
        ("cookies", cookies),
    ])
}

/// Mapa de resposta HTTP (para testar() e requisitar()).
fn resultado_http(status: u16, cab: &[(String, String)], corpo: &[u8]) -> Valor {
    let texto = String::from_utf8_lossy(corpo).into_owned();
    let mut lower: Vec<(String, String)> = Vec::new();
    for (k, v) in cab {
        let k = k.to_lowercase();
        if let Some(e) = lower.iter_mut().find(|(c, _)| *c == k) {
            e.1 = v.clone();
        } else {
            lower.push((k, v.clone()));
        }
    }
    let tipo = lower.iter().find(|(k, _)| k == "content-type").map(|(_, v)| v.clone()).unwrap_or_default();
    let json = if tipo.contains("json") && !crate::nomes::py_strip(&texto).is_empty() {
        super::json::decodificar(&texto).unwrap_or(Valor::Nulo)
    } else {
        Valor::Nulo
    };
    Valor::mapa_de(vec![
        ("status", Valor::Int(status as i64)),
        ("ok", Valor::Bool((200..300).contains(&status))),
        ("corpo", Valor::texto(texto)),
        ("cabeçalhos", mapa_de_pares(&lower)),
        ("json", json),
    ])
}

fn criar_servidor(_vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    let obj = Objeto::novo("Servidor", Box::new(RefCell::new(Servidor::default())));
    fn rota(o: &Rc<Objeto>, metodo: &Valor, caminho: &Valor, funcao: &Valor) -> Res<Valor> {
        let m = exige_texto("rota", 1, metodo)?.s.to_uppercase();
        let c = exige_texto("rota", 2, caminho)?.s.to_string();
        exige_funcao("rota", 3, funcao)?;
        if !c.starts_with('/') {
            return Err(erro("G322", format!("O caminho da rota deve começar com '/': \"{}\".", c)));
        }
        let r = nova_rota(&m, &c, funcao.clone());
        com_servidor(o, |s| s.rotas.push(r));
        Ok(Valor::Nulo)
    }
    objeto_metodo(&obj, "rota", 3, Some(3), Some("nulo"), "Registra uma função para um método HTTP e um caminho.", |_vm, o, a| rota(o, &a[0], &a[1], &a[2]));
    for m in ["get", "post", "put", "delete", "patch"] {
        let mm = m.to_uppercase();
        let doc: &'static str = Box::leak(format!("Atalho para rota(\"{}\", ...).", mm).into_boxed_str());
        objeto_metodo(&obj, m, 2, Some(2), Some("nulo"), doc, move |_vm, o, a| rota(o, &Valor::texto(mm.clone()), &a[0], &a[1]));
    }
    objeto_metodo(&obj, "arquivos", 2, Some(2), Some("nulo"), "Serve os arquivos de uma pasta a partir de um prefixo de URL.", |vm, o, a| {
        let prefixo = exige_texto("arquivos", 1, &a[0])?.s.to_string();
        let pasta = exige_texto("arquivos", 2, &a[1])?.s.to_string();
        let real = vm.resolve_path(&pasta);
        if !std::path::Path::new(&real).is_dir() {
            return Err(erro("G326", format!("A pasta de arquivos estáticos \"{}\" não existe.", pasta)));
        }
        com_servidor(o, |s| s.estaticos.push((prefixo, real)));
        Ok(Valor::Nulo)
    });
    objeto_metodo(&obj, "antes", 1, Some(1), Some("nulo"), "Função executada antes de toda rota; se devolver algo, responde no lugar dela.", |_vm, o, a| {
        exige_funcao("antes", 1, &a[0])?;
        com_servidor(o, |s| s.antes.push(a[0].clone()));
        Ok(Valor::Nulo)
    });
    objeto_metodo(&obj, "cliente", 2, Some(2), Some("nulo"), "Compila e entrega um programa GALO para o navegador.", |vm, o, a| {
        let url = exige_texto("cliente", 1, &a[0])?.s.to_string();
        let arq = exige_texto("cliente", 2, &a[1])?.s.to_string();
        let real = vm.resolve_path(&arq);
        if !std::path::Path::new(&real).is_file() {
            return Err(erro("G326", format!("O programa do navegador \"{}\" não existe.", arq)));
        }
        com_servidor(o, |s| {
            if let Some(e) = s.clientes.iter_mut().find(|(u, _)| *u == url) {
                e.1 = real;
            } else {
                s.clientes.push((url, real));
            }
        });
        Ok(Valor::Nulo)
    });
    objeto_metodo(&obj, "iniciar", 0, Some(2), Some("nulo"), "Inicia o servidor (bloqueia até Ctrl+C ou parar()).", |vm, o, a| {
        let porta = a.first().cloned().unwrap_or(Valor::Int(8000));
        let host = a.get(1).cloned().unwrap_or_else(|| Valor::texto("127.0.0.1"));
        exige_inteiro("iniciar", 1, &porta)?;
        let host = exige_texto("iniciar", 2, &host)?.s.to_string();
        iniciar(vm, o, inteiro_i64(&porta), &host)?;
        Ok(Valor::Nulo)
    });
    objeto_metodo(&obj, "parar", 0, Some(0), Some("nulo"), "Encerra o servidor.", |_vm, o, _a| {
        com_servidor(o, |s| {
            if let Some(f) = &s.parar {
                f.store(true, Ordering::SeqCst);
            }
        });
        Ok(Valor::Nulo)
    });
    objeto_metodo(&obj, "testar", 2, Some(4), Some("mapa"), "Simula um pedido HTTP sem rede e devolve a resposta (útil em testes).", |vm, o, a| {
        let metodo = exige_texto("testar", 1, &a[0])?.s.to_string();
        let caminho = exige_texto("testar", 2, &a[1])?.s.to_string();
        let mut cab: Vec<(String, String)> = Vec::new();
        if let Some(c) = a.get(3) {
            let vazio = match c {
                Valor::Nulo => true,
                Valor::Mapa(m) => m.len() == 0,
                _ => false,
            };
            if !vazio {
                let m = exige_mapa("testar", 4, c)?;
                for (k, v) in m.m.borrow().itens() {
                    let k = str_chave(&k)?.to_lowercase();
                    let v = display(&v)?;
                    if let Some(e) = cab.iter_mut().find(|(x, _)| *x == k) {
                        e.1 = v;
                    } else {
                        cab.push((k, v));
                    }
                }
            }
        }
        let dados = match a.get(2) {
            None | Some(Valor::Nulo) => Vec::new(),
            Some(Valor::Texto(t)) => t.s.as_bytes().to_vec(),
            Some(v) => {
                let d = codificar(v, None)?.into_bytes();
                if !cab.iter().any(|(k, _)| k == "content-type") {
                    cab.push(("content-type".into(), "application/json".into()));
                }
                d
            }
        };
        let r = despachar(vm, o, &Pedido { metodo, alvo: caminho, cabecalhos: cab, corpo: dados })?;
        Ok(resultado_http(r.status, &r.cabecalhos, &r.corpo))
    });
    Ok(Valor::Objeto(obj))
}

// ---------------------------------------------------------------- rede

struct Trabalho {
    pedido: Pedido,
    resposta: mpsc::Sender<Resposta>,
}

const LIMITE_CORPO: usize = 64 * 1024 * 1024;

fn ler_pedido(leitor: &mut impl BufRead) -> Option<(Pedido, String, bool)> {
    let mut linha = String::new();
    loop {
        linha.clear();
        let n = leitor.read_line(&mut linha).ok()?;
        if n == 0 {
            return None;
        }
        if !linha.trim().is_empty() {
            break;
        }
    }
    let mut partes = linha.split_whitespace();
    let metodo = partes.next()?.to_string();
    let alvo = partes.next()?.to_string();
    let versao = partes.next().unwrap_or("HTTP/1.0").to_string();
    let mut cab: Vec<(String, String)> = Vec::new();
    loop {
        let mut l = String::new();
        let n = leitor.read_line(&mut l).ok()?;
        if n == 0 {
            break;
        }
        let l = l.trim_end_matches(['\r', '\n']);
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            let k = k.trim().to_lowercase();
            let v = v.trim().to_string();
            if let Some(e) = cab.iter_mut().find(|(x, _)| *x == k) {
                e.1 = v;
            } else {
                cab.push((k, v));
            }
        }
        if cab.len() > 200 {
            return None;
        }
    }
    let tamanho: usize = obter_cab(&cab, "content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if tamanho > LIMITE_CORPO {
        return None;
    }
    let mut corpo = vec![0u8; tamanho];
    if tamanho > 0 {
        leitor.read_exact(&mut corpo).ok()?;
    }
    let conexao = obter_cab(&cab, "connection").unwrap_or("").to_lowercase();
    let manter = if versao == "HTTP/1.1" { conexao != "close" } else { conexao == "keep-alive" };
    Some((Pedido { metodo, alvo, cabecalhos: cab, corpo }, versao, manter))
}

fn data_http() -> String {
    chrono::Utc::now().format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

fn atender_conexao(stream: std::net::TcpStream, tx: &mpsc::Sender<Trabalho>, parar: &AtomicBool) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    // lê e escreve pelo mesmo socket (&TcpStream é Read + Write), sem duplicar o descritor
    let mut leitor = BufReader::new(&stream);
    let mut escrita = &stream;
    let ultimo_registro = loop {
        if parar.load(Ordering::SeqCst) {
            return;
        }
        let Some((pedido, versao, manter)) = ler_pedido(&mut leitor) else { return };
        let inicio = std::time::Instant::now();
        let (metodo, alvo) = (pedido.metodo.clone(), pedido.alvo.clone());
        let (rtx, rrx) = mpsc::channel();
        if tx.send(Trabalho { pedido, resposta: rtx }).is_err() {
            return;
        }
        let Ok(r) = rrx.recv() else { return };
        let versao_resp = if versao == "HTTP/1.1" { "HTTP/1.1" } else { "HTTP/1.0" };
        let mut s = format!("{} {} {}\r\nServer: GALO\r\nDate: {}\r\n", versao_resp, r.status, status_texto(r.status), data_http());
        for (k, v) in &r.cabecalhos {
            s.push_str(&format!("{}: {}\r\n", k, v));
        }
        s.push_str(&format!("Content-Length: {}\r\n", r.corpo.len()));
        if !manter {
            s.push_str("Connection: close\r\n");
        } else if versao_resp == "HTTP/1.0" {
            s.push_str("Connection: keep-alive\r\n");
        }
        s.push_str("\r\n");
        let mut saida = s.into_bytes();
        if metodo != "HEAD" {
            saida.extend_from_slice(&r.corpo);
        }
        if escrita.write_all(&saida).is_err() {
            return;
        }
        let _ = escrita.flush();
        let ms = inicio.elapsed().as_secs_f64() * 1000.0;
        // a linha do registro sai numa escrita só (eprintln! faria uma escrita por pedaço)
        let registro = format!("{} {} -> {} ({:.0} ms)\n", metodo, alvo, r.status, ms);
        if !manter {
            break registro;
        }
        let _ = std::io::stderr().write_all(registro.as_bytes());
    };
    // sem keep-alive, fecha a conexão antes de registrar: o cliente não espera pelo registro
    drop(leitor);
    drop(stream);
    let _ = std::io::stderr().write_all(ultimo_registro.as_bytes());
}

/// Threads de conexão à espera de trabalho: cada uma deixa aqui o canal por onde recebe a próxima
/// conexão (`None` = encerrar). Criar uma thread custa dezenas de microssegundos, mais que o resto
/// de um pedido simples, então quem termina uma conexão fica ociosa em vez de acabar.
type Ociosas = Arc<std::sync::Mutex<Vec<(u64, mpsc::Sender<Option<std::net::TcpStream>>)>>>;

/// Acima disso, quem termina uma conexão acaba em vez de ficar esperando.
const MAX_OCIOSAS: usize = 64;
/// Tempo que uma thread ociosa espera por conexão antes de acabar.
const ESPERA_OCIOSA: std::time::Duration = std::time::Duration::from_secs(60);

fn travar<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn trabalhador(id: u64, primeira: std::net::TcpStream, tx: mpsc::Sender<Trabalho>, parar: Arc<AtomicBool>, ociosas: Ociosas) {
    let (meu_tx, meu_rx) = mpsc::channel::<Option<std::net::TcpStream>>();
    let mut atual = Some(primeira);
    while let Some(stream) = atual.take() {
        atender_conexao(stream, &tx, &parar);
        {
            let mut lista = travar(&ociosas);
            // `parar` é conferido com a lista travada: o aceitador liga `parar` antes de esvaziá-la
            if parar.load(Ordering::SeqCst) || lista.len() >= MAX_OCIOSAS {
                return;
            }
            lista.push((id, meu_tx.clone()));
        }
        atual = match meu_rx.recv_timeout(ESPERA_OCIOSA) {
            Ok(proxima) => proxima,
            Err(_) => {
                let mut lista = travar(&ociosas);
                if let Some(i) = lista.iter().position(|(x, _)| *x == id) {
                    lista.remove(i);
                    None
                } else {
                    // o aceitador já tirou esta thread da lista: a conexão está a caminho
                    drop(lista);
                    meu_rx.recv().ok().flatten()
                }
            }
        };
    }
}

/// Desbloqueia a thread parada em `accept()` conectando no próprio ouvinte (quem chama já ligou
/// `parar`, então a thread sai assim que aceita). Devolve se conseguiu conectar.
fn acordar_aceitador(endereco: Option<std::net::SocketAddr>) -> bool {
    let Some(mut alvo) = endereco else { return false };
    if alvo.ip().is_unspecified() {
        // ouvindo em 0.0.0.0 ou [::]: o loopback da mesma família chega nele
        let local: std::net::IpAddr = if alvo.is_ipv4() { std::net::Ipv4Addr::LOCALHOST.into() } else { std::net::Ipv6Addr::LOCALHOST.into() };
        alvo.set_ip(local);
    }
    std::net::TcpStream::connect_timeout(&alvo, std::time::Duration::from_secs(2)).is_ok()
}

fn iniciar(vm: &mut Vm, o: &Rc<Objeto>, porta: i64, host: &str) -> Res<()> {
    if !(0..=65535).contains(&porta) {
        return Err(erro_s(
            "G326",
            format!("Não foi possível iniciar o servidor em {}:{}: port must be 0-65535.", host, porta),
            "A porta pode estar em uso por outro programa. Tente outra porta.",
        ));
    }
    let ouvinte = match std::net::TcpListener::bind((host, porta as u16)) {
        Ok(l) => l,
        Err(e) => {
            return Err(erro_s(
                "G326",
                format!("Não foi possível iniciar o servidor em {}:{}: {}.", host, porta, super::arquivos::texto_erro_so(&e)),
                "A porta pode estar em uso por outro programa. Tente outra porta.",
            ))
        }
    };
    let porta_real = ouvinte.local_addr().map(|a| a.port()).unwrap_or(porta as u16);
    let nome = if host == "127.0.0.1" || host == "0.0.0.0" { "localhost" } else { host };
    eprintln!("Servidor GALO em http://{}:{}  (Ctrl+C para parar)", nome, porta_real);
    vm.flush();
    let parar = Arc::new(AtomicBool::new(false));
    com_servidor(o, |s| {
        s.parar = Some(parar.clone());
        s.saida = None;
    });
    let (tx, rx) = mpsc::channel::<Trabalho>();
    // O aceite é bloqueante: a thread acorda no instante em que chega uma conexão. (Uma versão
    // anterior consultava o ouvinte em modo não bloqueante e dormia 5 ms com a fila vazia, o que
    // somava até 5 ms a cada conexão nova.) Para encerrar, `acordar_aceitador` conecta no próprio
    // ouvinte depois de ligar `parar`.
    let endereco = ouvinte.local_addr().ok();
    let parar_aceite = parar.clone();
    let aceitador = std::thread::spawn(move || {
        let ociosas: Ociosas = Arc::default();
        let mut threads: Vec<std::thread::JoinHandle<()>> = Vec::new();
        let mut proximo_id = 0u64;
        loop {
            let aceito = ouvinte.accept();
            if parar_aceite.load(Ordering::SeqCst) {
                break;
            }
            match aceito {
                Ok((stream, _)) => {
                    let _ = stream.set_nodelay(true);
                    // a ociosa mais recente primeiro (a que tem a memória ainda quente)
                    let ociosa = travar(&ociosas).pop();
                    let stream = match ociosa {
                        Some((_, canal)) => match canal.send(Some(stream)) {
                            Ok(()) => continue,
                            Err(mpsc::SendError(Some(devolvida))) => devolvida,
                            Err(mpsc::SendError(None)) => continue,
                        },
                        None => stream,
                    };
                    proximo_id += 1;
                    let (id, tx, p, o) = (proximo_id, tx.clone(), parar_aceite.clone(), ociosas.clone());
                    threads.retain(|t| !t.is_finished());
                    threads.push(std::thread::spawn(move || trabalhador(id, stream, tx, p, o)));
                }
                // falta de descritores e afins: espera um pouco em vez de girar sem parar
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
        // as ociosas encerram; as ocupadas terminam a conexão em que estão
        for (_, canal) in travar(&ociosas).drain(..) {
            let _ = canal.send(None);
        }
        drop(tx);
        threads
    });
    let encerrar_aceite = |parar: &AtomicBool| {
        parar.store(true, Ordering::SeqCst);
        acordar_aceitador(endereco)
    };
    let mut interrompido = false;
    loop {
        if parar.load(Ordering::SeqCst) {
            break;
        }
        if crate::interrupcao::interrompido() {
            crate::interrupcao::limpar();
            interrompido = true;
            break;
        }
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(t) => {
                let r = match despachar(vm, o, &t.pedido) {
                    Ok(r) => r,
                    Err(Falha::Interrupcao) => {
                        interrompido = true;
                        let _ = t.resposta.send(json_erro(503, "O servidor está sendo encerrado.", vec![]));
                        break;
                    }
                    Err(Falha::Interna(m)) => {
                        eprintln!("[GALO] falha interna em {} {}: {}", t.pedido.metodo, t.pedido.alvo, m);
                        json_erro(500, "Erro interno no servidor.", vec![])
                    }
                    Err(outra) => {
                        encerrar_aceite(&parar);
                        return Err(outra);
                    }
                };
                let _ = t.resposta.send(r);
                vm.flush();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    // responde os pedidos que já chegaram e espera as conexões terminarem de enviar; se não deu
    // para acordar o aceitador (caso raro), ele fica para trás e some com o processo
    let threads = if encerrar_aceite(&parar) { aceitador.join().unwrap_or_default() } else { Vec::new() };
    while let Ok(t) = rx.try_recv() {
        let _ = t.resposta.send(json_erro(503, "O servidor está sendo encerrado.", vec![]));
    }
    drop(rx);
    for t in threads {
        let _ = t.join();
    }
    if interrompido {
        eprintln!("\nServidor encerrado.");
    }
    let saida = com_servidor(o, |s| {
        s.parar = None;
        s.saida.take()
    });
    if let Some(c) = saida {
        return Err(Falha::Saida(c));
    }
    Ok(())
}

// ---------------------------------------------------------------- cliente HTTP

fn opcao(m: &Rc<Mapa>, nomes: &[&str]) -> Option<Valor> {
    for n in nomes {
        if let Some(v) = m.obter_texto(n) {
            return Some(v);
        }
    }
    None
}

fn requisicao(url: &str, opcoes: Option<&Valor>) -> Res<Valor> {
    let opcoes = match opcoes {
        None | Some(Valor::Nulo) => Mapa::novo_interno(MapaInterno::default()),
        Some(v) => exige_mapa("requisitar", 2, v)?.clone(),
    };
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(erro_s("G325", format!("Endereço inválido: \"{}\".", url), "O endereço deve começar com http:// ou https://."));
    }
    let nulo_ou = |v: Option<Valor>| v.filter(|x| !x.eh_nulo());
    let metodo = match nulo_ou(opcao(&opcoes, &["método", "metodo"])) {
        Some(v) => display(&v)?.to_uppercase(),
        None => "GET".into(),
    };
    let mut cab: Vec<(String, String)> = Vec::new();
    if let Some(Valor::Mapa(c)) = nulo_ou(opcao(&opcoes, &["cabeçalhos", "cabecalhos"])) {
        for (k, v) in c.m.borrow().itens() {
            por_cabecalho(&mut cab, &str_chave(&k)?, &display(&v)?);
        }
    }
    let mut dados: Option<Vec<u8>> = None;
    if let Some(j) = nulo_ou(opcao(&opcoes, &["json"])) {
        dados = Some(codificar(&j, None)?.into_bytes());
        por_padrao(&mut cab, "Content-Type", "application/json");
    } else if let Some(c) = nulo_ou(opcao(&opcoes, &["corpo"])) {
        match &c {
            Valor::Texto(t) => dados = Some(t.s.as_bytes().to_vec()),
            v => {
                dados = Some(codificar(v, None)?.into_bytes());
                por_padrao(&mut cab, "Content-Type", "application/json");
            }
        }
    }
    let limite = match nulo_ou(opcao(&opcoes, &["tempo_limite"])) {
        Some(v) if v.eh_numero() => crate::ops::para_decimal(&v)?,
        _ => 30.0,
    };
    let limite = if limite > 0.0 && limite.is_finite() { limite } else { 30.0 };
    let agente: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs_f64(limite)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut req = ureq::http::Request::builder().method(metodo.as_str()).uri(url);
    for (k, v) in &cab {
        req = req.header(k.as_str(), v.as_str());
    }
    let corpo = dados.unwrap_or_default();
    let pedido = match req.body(corpo) {
        Ok(p) => p,
        Err(e) => return Err(erro_s("G325", format!("Não foi possível acessar \"{}\": {}.", url, e), "Verifique o endereço e a conexão com a internet.")),
    };
    match agente.run(pedido) {
        Ok(mut r) => {
            let status = r.status().as_u16();
            let cabs: Vec<(String, String)> = r
                .headers()
                .iter()
                .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
                .collect();
            let corpo = r.body_mut().with_config().limit(256 * 1024 * 1024).read_to_vec().unwrap_or_default();
            Ok(resultado_http(status, &cabs, &corpo))
        }
        Err(e) => Err(erro_s("G325", format!("Não foi possível acessar \"{}\": {}.", url, e), "Verifique o endereço e a conexão com a internet.")),
    }
}

fn requisitar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let url = exige_texto("requisitar", 1, &a[0])?.s.to_string();
    requisicao(&url, a.get(1))
}

fn buscar(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_funcao("buscar", 3, &a[2])?;
    let r = match exige_texto("buscar", 1, &a[0]).map(|t| t.s.to_string()).and_then(|u| requisicao(&u, a.get(1))) {
        Ok(r) => r,
        Err(Falha::Erro(e)) if e.code == "G325" => Valor::mapa_de(vec![
            ("status", Valor::Int(0)),
            ("ok", Valor::Bool(false)),
            ("corpo", Valor::texto("")),
            ("cabeçalhos", Valor::mapa_vazio()),
            ("json", Valor::Nulo),
            ("erro", Valor::texto(e.message.clone())),
        ]),
        Err(e) => return Err(e),
    };
    vm.call_value(&a[2], vec![r])?;
    Ok(Valor::Nulo)
}
