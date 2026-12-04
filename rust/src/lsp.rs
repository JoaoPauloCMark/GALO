//! Servidor Language Server Protocol (LSP) da GALO, sobre JSON-RPC 2.0 em stdin/stdout:
//! diagnósticos, autocompletar e informações ao passar o mouse.

use crate::compilador::tokens::KEYWORDS;
use crate::nomes::canonico;
use crate::stdlib::json::{escapar_json, J};
use crate::valores::{Mapa_, Valor};
use std::collections::HashMap;
use std::io::{BufRead, Write};

const CONTEXTUAL_WORDS: &[&str] = &["cada", "de", "até", "passo", "vezes", "do", "tipo"];

const KEYWORD_HELP: &[(&str, &str)] = &[
    ("defina", "Declara uma variável: `defina nome como valor`"),
    ("constante", "Declara uma constante (não pode mudar): `constante PI como 3.14`"),
    ("mostre", "Mostra valores na tela: `mostre \"Olá\", nome`"),
    ("se", "Condicional: `se condição então ... senão ... fim`"),
    ("enquanto", "Repete enquanto a condição for verdadeira: `enquanto condição faça ... fim`"),
    ("para", "Laço: `para i de 1 até 10 faça ... fim` ou `para cada x em lista faça ... fim`"),
    ("repita", "Repete um número de vezes: `repita 3 vezes ... fim`"),
    ("função", "Define uma função: `função nome(a, b) retorna tipo ... fim`"),
    ("retorne", "Devolve um valor de dentro de uma função"),
    ("pare", "Interrompe o laço atual"),
    ("continue", "Pula para a próxima volta do laço atual"),
    ("tente", "Trata erros: `tente ... capture erro ... fim`"),
    ("lance", "Lança um erro: `lance \"mensagem\"`"),
    ("importe", "Usa outro arquivo: `importe \"util.galo\" como util` ou `importe a, b de \"util.galo\"`"),
    ("registro", "Define um tipo com campos e métodos: `registro Pessoa ... fim`"),
    ("eu", "Dentro de um método, a instância que recebeu a chamada: `eu.campo`"),
];

const SNIPPETS: &[(&str, &str, &str)] = &[
    ("se", "se ${1:condição} então\n\t$0\nfim", "Condicional"),
    ("se/senão", "se ${1:condição} então\n\t$2\nsenão\n\t$0\nfim", "Condicional com senão"),
    ("enquanto", "enquanto ${1:condição} faça\n\t$0\nfim", "Laço enquanto"),
    ("para", "para ${1:i} de ${2:1} até ${3:10} faça\n\t$0\nfim", "Laço numérico"),
    ("para cada", "para cada ${1:item} em ${2:lista} faça\n\t$0\nfim", "Percorre uma coleção"),
    ("função", "função ${1:nome}(${2:parâmetros})\n\t$0\nfim", "Nova função"),
    ("tente", "tente\n\t$1\ncapture ${2:erro}\n\tmostre ${2:erro}.mensagem\nfim", "Tratamento de erros"),
    ("registro", "registro ${1:Nome}\n\t${2:campo} como ${3:texto}\n\n\tfunção ${4:método}()\n\t\t$0\n\tfim\nfim", "Novo registro"),
    ("importe", "importe \"${1:arquivo}.galo\" como ${2:nome}", "Importar um módulo"),
    ("rota", "app.get(\"${1:/caminho}\", função(pedido)\n\t$0\nfim)", "Rota do servidor web"),
];

const K_FUNCTION: i64 = 3;
const K_VARIABLE: i64 = 6;
const K_KEYWORD: i64 = 14;
const K_SNIPPET: i64 = 15;
const K_CONSTANT: i64 = 21;

fn obj(pares: Vec<(&str, J)>) -> J {
    J::Objeto(pares.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
fn texto(s: &str) -> J {
    J::Texto(s.to_string())
}
fn num(n: i64) -> J {
    J::Num(n.to_string())
}

fn escrever(j: &J, out: &mut String) {
    match j {
        J::Nulo => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Num(n) => out.push_str(n),
        J::Texto(s) => escapar_json(s, out),
        J::Lista(itens) => {
            out.push('[');
            for (i, x) in itens.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                escrever(x, out);
            }
            out.push(']');
        }
        J::Objeto(pares) => {
            out.push('{');
            for (i, (k, v)) in pares.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                escapar_json(k, out);
                out.push_str(": ");
                escrever(v, out);
            }
            out.push('}');
        }
    }
}

/// Converte um valor GALO (vindo do JSON recebido) de volta para J.
fn de_valor(v: &Valor) -> J {
    match v {
        Valor::Nulo => J::Nulo,
        Valor::Bool(b) => J::Bool(*b),
        Valor::Int(i) => J::Num(i.to_string()),
        Valor::Grande(g) => J::Num(g.to_string()),
        Valor::Dec(x) => J::Num(crate::num::repr_decimal(*x)),
        Valor::Texto(t) => J::Texto(t.s.to_string()),
        Valor::Lista(l) => J::Lista(l.itens.borrow().iter().map(|v| de_valor(&v)).collect()),
        Valor::Mapa(m) => J::Objeto(m.m.borrow().itens().iter().map(|(k, v)| (crate::valores::display(k).unwrap_or_default(), de_valor(v))).collect()),
        _ => J::Nulo,
    }
}

fn campo(v: &Valor, k: &str) -> Valor {
    match v {
        Valor::Mapa(m) => m.obter_texto(k).unwrap_or(Valor::Nulo),
        _ => Valor::Nulo,
    }
}

fn txt(v: &Valor) -> String {
    match v {
        Valor::Texto(t) => t.s.to_string(),
        _ => String::new(),
    }
}

fn int(v: &Valor, padrao: i64) -> i64 {
    match v {
        Valor::Int(i) => *i,
        _ => padrao,
    }
}

fn utf16_len(s: &str) -> usize {
    s.chars().map(|c| c.len_utf16()).sum()
}

fn to_utf16_col(line: &str, col: usize) -> usize {
    utf16_len(&line.chars().take(col).collect::<String>())
}

fn from_utf16_col(line: &str, units: usize) -> usize {
    let mut count = 0;
    for (i, ch) in line.chars().enumerate() {
        if count >= units {
            return i;
        }
        count += if (ch as u32) > 0xFFFF { 2 } else { 1 };
    }
    line.chars().count()
}

fn caminho_da_uri(uri: &str) -> Option<String> {
    let resto = uri.strip_prefix("file://")?;
    let caminho = match resto.find('/') {
        Some(i) => &resto[i..],
        None => "",
    };
    let mut p = crate::stdlib::seguranca::decodificar_url_texto(caminho);
    if cfg!(windows) && p.starts_with('/') && p.len() > 2 && p.as_bytes()[2] == b':' {
        p = p[1..].to_string();
    }
    Some(p)
}

fn uri_to_name(uri: &str) -> String {
    match caminho_da_uri(uri) {
        Some(p) => p.rsplit('/').next().unwrap_or("").to_string(),
        None => uri.to_string(),
    }
}

fn uri_to_dir(uri: &str) -> Option<String> {
    caminho_da_uri(uri).map(|p| crate::compilador::modulos::dirname(&p))
}

fn eh_palavra(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// Palavras ([^\W\d]\w*) com suas posições (em caracteres).
fn palavras(linha: &str) -> Vec<(usize, usize, String)> {
    let cs: Vec<char> = linha.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if eh_palavra(cs[i]) && !crate::unicode::eh_digito_decimal_unicode(cs[i]) {
            let ini = i;
            while i < cs.len() && eh_palavra(cs[i]) {
                i += 1;
            }
            out.push((ini, i, cs[ini..i].iter().collect()));
        } else {
            i += 1;
        }
    }
    out
}

fn sem_textos_e_comentarios(texto: &str) -> String {
    let r1 = fancy_regex::Regex::new(r"(?s)#\[.*?\]#").unwrap();
    let r2 = fancy_regex::Regex::new(r"#.*").unwrap();
    let r3 = fancy_regex::Regex::new(r#""(?:\\.|[^"\\\n])*""#).unwrap();
    let a = r1.replace_all(texto, " ").into_owned();
    let b = r2.replace_all(&a, " ").into_owned();
    r3.replace_all(&b, " ").into_owned()
}

struct Servidor {
    docs: HashMap<String, String>,
    desligando: bool,
    internas: Vec<std::rc::Rc<crate::valores::Nativa>>,
    constantes: Vec<(String, String)>,
    builtins: std::rc::Rc<Mapa_<String, Valor>>,
}

impl Servidor {
    fn enviar(&self, msg: &J) {
        let mut s = String::new();
        escrever(msg, &mut s);
        let mut o = std::io::stdout().lock();
        let _ = write!(o, "Content-Length: {}\r\n\r\n", s.len());
        let _ = o.write_all(s.as_bytes());
        let _ = o.flush();
    }

    fn responder(&self, id: &Valor, resultado: Option<J>, erro: Option<J>) {
        let mut pares = vec![("jsonrpc", texto("2.0")), ("id", de_valor(id))];
        match erro {
            Some(e) => pares.push(("error", e)),
            None => pares.push(("result", resultado.unwrap_or(J::Nulo))),
        }
        self.enviar(&obj(pares));
    }

    fn notificar(&self, metodo: &str, params: J) {
        self.enviar(&obj(vec![("jsonrpc", texto("2.0")), ("method", texto(metodo)), ("params", params)]));
    }

    fn diagnosticos(&self, uri: &str) -> J {
        let text = self.docs.get(uri).cloned().unwrap_or_default();
        let mut lines: Vec<String> = crate::nomes::py_splitlines(&text).into_iter().map(|s| s.to_string()).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        let name = uri_to_name(uri);
        let dir = uri_to_dir(uri);
        let mut out = Vec::new();
        for mut d in crate::compilador::check_source(&text, &name, dir.as_deref()) {
            if let Some(f) = &d.file {
                if *f != name {
                    d.message = format!("Erro no módulo '{}' (linha {}): {}", f, d.line.map(|l| l.to_string()).unwrap_or("None".into()), d.message);
                    d.line = Some(1);
                    d.col = Some(1);
                    d.length = 1;
                }
            }
            let line = (d.line.unwrap_or(1).max(1) - 1).max(0) as usize;
            let lt = lines.get(line).cloned().unwrap_or_default();
            let col = (d.col.unwrap_or(1).max(1) - 1).max(0) as usize;
            let n = lt.chars().count();
            let start = to_utf16_col(&lt, col);
            let end = if col < n { to_utf16_col(&lt, n.min(col + d.length as usize)) } else { start + 1 };
            let mut msg = d.message.clone();
            if let Some(s) = &d.suggestion {
                if !s.is_empty() {
                    msg.push_str(&format!("\nSugestão: {}", s));
                }
            }
            out.push(obj(vec![
                (
                    "range",
                    obj(vec![
                        ("start", obj(vec![("line", num(line as i64)), ("character", num(start as i64))])),
                        ("end", obj(vec![("line", num(line as i64)), ("character", num(end.max(start + 1) as i64))])),
                    ]),
                ),
                ("severity", num(if d.is_warning() { 2 } else { 1 })),
                ("code", texto(&d.code)),
                ("source", texto("galo")),
                ("message", texto(&msg)),
            ]));
        }
        J::Lista(out)
    }

    fn publicar(&self, uri: &str) {
        self.notificar("textDocument/publishDiagnostics", obj(vec![("uri", texto(uri)), ("diagnostics", self.diagnosticos(uri))]));
    }

    fn completar(&self, params: &Valor) -> J {
        let mut itens = Vec::new();
        let mut vistos: Vec<String> = Vec::new();
        let mut add = |label: &str, kind: i64, detail: Option<&str>, doc: Option<&str>, insert: Option<&str>, snippet: bool| {
            if vistos.iter().any(|v| v == label) {
                return;
            }
            vistos.push(label.to_string());
            let mut pares = vec![("label", texto(label)), ("kind", num(kind))];
            if let Some(d) = detail.filter(|d| !d.is_empty()) {
                pares.push(("detail", texto(d)));
            }
            if let Some(d) = doc.filter(|d| !d.is_empty()) {
                pares.push(("documentation", obj(vec![("kind", texto("markdown")), ("value", texto(d))])));
            }
            if let Some(i) = insert.filter(|d| !d.is_empty()) {
                pares.push(("insertText", texto(i)));
                pares.push(("insertTextFormat", num(if snippet { 2 } else { 1 })));
            }
            itens.push(obj(pares));
        };
        for (label, corpo, detail) in SNIPPETS {
            add(label, K_SNIPPET, Some(detail), Some(&format!("```galo\n{}\n```", corpo)), Some(corpo), true);
        }
        for kw in KEYWORDS.iter().chain(CONTEXTUAL_WORDS.iter()) {
            let help = KEYWORD_HELP.iter().find(|(k, _)| k == kw).map(|(_, h)| *h);
            add(kw, K_KEYWORD, Some("palavra-chave"), help, None, false);
        }
        for nf in &self.internas {
            add(&nf.name, K_FUNCTION, Some(&nf.signature), Some(&nf.doc), None, false);
        }
        for (nome, doc) in &self.constantes {
            add(nome, K_CONSTANT, Some("constante"), Some(doc), None, false);
        }
        let uri = txt(&campo(&campo(params, "textDocument"), "uri"));
        let text = self.docs.get(&uri).cloned().unwrap_or_default();
        let chaves_kw: Vec<String> = KEYWORDS.iter().map(|k| canonico(k)).collect();
        let mut ws: Vec<String> = Vec::new();
        for linha in sem_textos_e_comentarios(&text).split('\n') {
            for (_, _, w) in palavras(linha) {
                ws.push(w);
            }
        }
        ws.sort();
        ws.dedup();
        for w in ws {
            if !chaves_kw.contains(&canonico(&w)) {
                add(&w, K_VARIABLE, Some("nome do documento"), None, None, false);
            }
        }
        J::Lista(itens)
    }

    fn hover(&self, params: &Valor) -> J {
        let uri = txt(&campo(&campo(params, "textDocument"), "uri"));
        let pos = campo(params, "position");
        let text = self.docs.get(&uri).cloned().unwrap_or_default();
        let lines = crate::nomes::py_splitlines(&text);
        let line_no = int(&campo(&pos, "line"), 0).max(0) as usize;
        if line_no >= lines.len() {
            return J::Nulo;
        }
        let line = lines[line_no];
        let col = from_utf16_col(line, int(&campo(&pos, "character"), 0).max(0) as usize);
        for (ini, fim, w) in palavras(line) {
            if ini <= col && col <= fim {
                let key = canonico(&w);
                if let Some(v) = self.builtins.get(&key) {
                    if let Valor::Nativa(nf) = v {
                        return obj(vec![("contents", obj(vec![("kind", texto("markdown")), ("value", texto(&format!("```galo\n{}\n```\n{}", nf.signature, nf.doc)))]))]);
                    }
                }
                if let Some((nome, doc)) = self.constantes.iter().find(|(n, _)| canonico(n) == key) {
                    return obj(vec![("contents", obj(vec![("kind", texto("markdown")), ("value", texto(&format!("**{}** — {}", nome, doc)))]))]);
                }
                for (kw, h) in KEYWORD_HELP {
                    if canonico(kw) == key {
                        return obj(vec![("contents", obj(vec![("kind", texto("markdown")), ("value", texto(h))]))]);
                    }
                }
                return J::Nulo;
            }
        }
        J::Nulo
    }

    fn tratar(&mut self, msg: &Valor) {
        let metodo = txt(&campo(msg, "method"));
        let id = campo(msg, "id");
        let params = campo(msg, "params");
        match metodo.as_str() {
            "initialize" => self.responder(
                &id,
                Some(obj(vec![
                    (
                        "capabilities",
                        obj(vec![
                            ("textDocumentSync", obj(vec![("openClose", J::Bool(true)), ("change", num(1)), ("save", obj(vec![("includeText", J::Bool(true))]))])),
                            ("completionProvider", obj(vec![("triggerCharacters", J::Lista(vec![texto(".")]))])),
                            ("hoverProvider", J::Bool(true)),
                        ]),
                    ),
                    ("serverInfo", obj(vec![("name", texto("galo-lsp")), ("version", texto(crate::bytecode::VERSAO_GALO))])),
                ])),
                None,
            ),
            "initialized" => {}
            "shutdown" => {
                self.desligando = true;
                self.responder(&id, Some(J::Nulo), None);
            }
            "textDocument/didOpen" => {
                let doc = campo(&params, "textDocument");
                let uri = txt(&campo(&doc, "uri"));
                self.docs.insert(uri.clone(), txt(&campo(&doc, "text")));
                self.publicar(&uri);
            }
            "textDocument/didChange" => {
                let uri = txt(&campo(&campo(&params, "textDocument"), "uri"));
                if let Valor::Lista(l) = campo(&params, "contentChanges") {
                    if let Some(ultima) = l.itens.borrow().last() {
                        self.docs.insert(uri.clone(), txt(&campo(&ultima, "text")));
                    }
                }
                self.publicar(&uri);
            }
            "textDocument/didSave" => {
                let uri = txt(&campo(&campo(&params, "textDocument"), "uri"));
                if let Valor::Mapa(m) = &params {
                    if let Some(t) = m.obter_texto("text") {
                        self.docs.insert(uri.clone(), txt(&t));
                    }
                }
                self.publicar(&uri);
            }
            "textDocument/didClose" => {
                let uri = txt(&campo(&campo(&params, "textDocument"), "uri"));
                self.docs.remove(&uri);
                self.notificar("textDocument/publishDiagnostics", obj(vec![("uri", texto(&uri)), ("diagnostics", J::Lista(Vec::new()))]));
            }
            "textDocument/completion" => {
                let itens = self.completar(&params);
                self.responder(&id, Some(obj(vec![("isIncomplete", J::Bool(false)), ("items", itens)])), None);
            }
            "textDocument/hover" => {
                let h = self.hover(&params);
                self.responder(&id, Some(h), None);
            }
            _ => {
                if !id.eh_nulo() {
                    self.responder(&id, None, Some(obj(vec![("code", num(-32601)), ("message", texto(&format!("método não suportado: {}", metodo)))])));
                }
            }
        }
    }
}

fn ler_mensagem(entrada: &mut impl BufRead) -> Option<Valor> {
    let mut tamanho = 0usize;
    loop {
        let mut linha = Vec::new();
        let n = entrada.read_until(b'\n', &mut linha).ok()?;
        if n == 0 {
            return None;
        }
        let l = String::from_utf8_lossy(&linha).trim().to_string();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                tamanho = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut corpo = vec![0u8; tamanho];
    if tamanho > 0 && entrada.read_exact(&mut corpo).is_err() {
        return None;
    }
    let texto = String::from_utf8_lossy(&corpo).into_owned();
    Some(crate::stdlib::json::decodificar(&texto).unwrap_or_else(|_| Valor::mapa_vazio()))
}

pub fn serve() -> i32 {
    let r = crate::stdlib::todas();
    let internas: Vec<std::rc::Rc<crate::valores::Nativa>> = r.funcoes.iter().map(crate::stdlib::nativa_de).collect();
    let constantes: Vec<(String, String)> = r.constantes.iter().map(|c| (c.nome.to_string(), c.doc.to_string())).collect();
    let mut s = Servidor { docs: HashMap::new(), desligando: false, internas, constantes, builtins: crate::stdlib::builtins() };
    let stdin = std::io::stdin();
    let mut entrada = stdin.lock();
    loop {
        let Some(msg) = ler_mensagem(&mut entrada) else {
            return if s.desligando { 0 } else { 1 };
        };
        if txt(&campo(&msg, "method")) == "exit" {
            return if s.desligando { 0 } else { 1 };
        }
        let id = campo(&msg, "id");
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.tratar(&msg)));
        if r.is_err() && !id.eh_nulo() {
            s.responder(&id, None, Some(obj(vec![("code", num(-32603)), ("message", texto("erro interno"))])));
        }
    }
}
