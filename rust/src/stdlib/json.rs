//! Conversão entre valores GALO e JSON (o mesmo texto e as mesmas mensagens de erro do módulo
//! json do Python).

use super::*;

pub fn registrar(r: &mut Registro) {
    r.f("para_json", "valor, [indentacao]", Some("texto"), Some("para_json(valor, [indentação])"), "Converte o valor (mapas, listas, registros, textos, números, booleanos, nulo) em um texto JSON.\nCom indentação (por exemplo 2), o resultado fica formatado em várias linhas.", para_json);
    r.f("de_json", "texto", None, Some("de_json(texto)"), "Converte um texto JSON em valor GALO: objetos viram mapas, arrays viram listas.", de_json);
}

fn para_json(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let ind = match opt_nulo(a, 1) {
        None => None,
        Some(Valor::Int(i)) => Some(*i),
        Some(Valor::Grande(_)) => Some(10_000),
        Some(_) => return Err(erro("G322", "A indentação de para_json() deve ser um inteiro.")),
    };
    Ok(Valor::texto(codificar(&a[0], ind)?))
}

fn de_json(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("de_json", 1, &a[0])?;
    decodificar(&t.s)
}

// ---------------------------------------------------------------- GALO -> JSON

/// Estrutura intermediária (como os dict/list do Python).
pub enum J {
    Nulo,
    Bool(bool),
    Num(String),
    Texto(String),
    Lista(Vec<J>),
    Objeto(Vec<(String, J)>),
}

fn objeto_por(o: &mut Vec<(String, J)>, k: String, v: J) {
    if let Some(e) = o.iter_mut().find(|(c, _)| *c == k) {
        e.1 = v;
    } else {
        o.push((k, v));
    }
}

pub fn para_estrutura(v: &Valor, caminho: &str, vistos: &mut Vec<usize>) -> Res<J> {
    if vistos.len() > crate::valores::PROFUNDIDADE_MAXIMA {
        return Err(crate::valores::falha_recursao());
    }
    Ok(match v {
        Valor::Nulo => J::Nulo,
        Valor::Bool(b) => J::Bool(*b),
        Valor::Int(i) => J::Num(i.to_string()),
        Valor::Grande(g) => J::Num(g.to_string()),
        Valor::Texto(t) => J::Texto(t.s.to_string()),
        Valor::Dec(x) => {
            if x.is_nan() || x.is_infinite() {
                return Err(erro("G323", format!("{} é {}, que não pode ser representado em JSON.", caminho, display(v)?)));
            }
            J::Num(crate::num::repr_decimal(*x))
        }
        Valor::Lista(_) | Valor::Mapa(_) | Valor::Registro(_) => {
            let id = match v {
                Valor::Lista(l) => Rc::as_ptr(l) as usize,
                Valor::Mapa(m) => Rc::as_ptr(m) as usize,
                Valor::Registro(r) => Rc::as_ptr(r) as usize,
                _ => 0,
            };
            if vistos.contains(&id) {
                return Err(erro("G323", format!("{} contém a si mesmo e não pode ser convertido em JSON.", caminho)));
            }
            vistos.push(id);
            let r = (|| -> Res<J> {
                match v {
                    Valor::Lista(l) => {
                        let itens = l.itens.borrow().to_vec();
                        let mut out = Vec::with_capacity(itens.len());
                        for (i, x) in itens.iter().enumerate() {
                            out.push(para_estrutura(x, &format!("{}[{}]", caminho, i + 1), vistos)?);
                        }
                        Ok(J::Lista(out))
                    }
                    Valor::Registro(r) => {
                        let valores = r.valores.borrow().clone();
                        let mut out = Vec::new();
                        for (campo, x) in r.tipo.fields.iter().zip(valores.iter()) {
                            let j = para_estrutura(x, &format!("{}.{}", caminho, campo), vistos)?;
                            objeto_por(&mut out, campo.clone(), j);
                        }
                        Ok(J::Objeto(out))
                    }
                    Valor::Mapa(m) => {
                        let itens = m.m.borrow().itens();
                        let mut out = Vec::new();
                        for (k, x) in &itens {
                            let chave = match k {
                                Valor::Texto(t) => t.s.to_string(),
                                Valor::Int(_) | Valor::Grande(_) | Valor::Dec(_) => display(k)?,
                                _ => {
                                    return Err(erro(
                                        "G323",
                                        format!("A chave {} de {} não pode ser usada em JSON (use textos como chaves).", display(k)?, caminho),
                                    ))
                                }
                            };
                            let j = para_estrutura(x, &format!("{}[{}]", caminho, py_repr_str(&chave)), vistos)?;
                            objeto_por(&mut out, chave, j);
                        }
                        Ok(J::Objeto(out))
                    }
                    _ => unreachable!(),
                }
            })();
            vistos.pop();
            r?
        }
        _ => return Err(erro("G323", format!("{} é {}, que não pode ser convertido em JSON.", caminho, artigo_de(v)))),
    })
}

pub fn escapar_json(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn escrever(j: &J, ind: Option<i64>, nivel: usize, out: &mut String) {
    match j {
        J::Nulo => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Num(n) => out.push_str(n),
        J::Texto(s) => escapar_json(s, out),
        J::Lista(itens) => {
            if itens.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, x) in itens.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(n) = ind {
                    out.push('\n');
                    out.push_str(&" ".repeat(n.max(0) as usize * (nivel + 1)));
                }
                escrever(x, ind, nivel + 1, out);
            }
            if let Some(n) = ind {
                out.push('\n');
                out.push_str(&" ".repeat(n.max(0) as usize * nivel));
            }
            out.push(']');
        }
        J::Objeto(pares) => {
            if pares.is_empty() {
                out.push_str("{}");
                return;
            }
            let sep = match ind {
                Some(n) if n != 0 => ": ",
                _ => ":",
            };
            out.push('{');
            for (i, (k, x)) in pares.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(n) = ind {
                    out.push('\n');
                    out.push_str(&" ".repeat(n.max(0) as usize * (nivel + 1)));
                }
                escapar_json(k, out);
                out.push_str(sep);
                escrever(x, ind, nivel + 1, out);
            }
            if let Some(n) = ind {
                out.push('\n');
                out.push_str(&" ".repeat(n.max(0) as usize * nivel));
            }
            out.push('}');
        }
    }
}

/// json.dumps(para_python(valor), ensure_ascii=False, indent=..., separators=...).
pub fn codificar(v: &Valor, ind: Option<i64>) -> Res<String> {
    let mut vistos = Vec::new();
    let mut out = String::new();
    escrever_valor(v, &Caminho::Raiz, &mut vistos, ind, 0, &mut out)?;
    Ok(out)
}

/// Onde está o valor sendo convertido, para as mensagens de erro (`valor[3]["nome"]`): o texto
/// só é montado se houver erro.
enum Caminho<'a> {
    Raiz,
    Indice(&'a Caminho<'a>, usize),
    Chave(&'a Caminho<'a>, &'a str),
    Campo(&'a Caminho<'a>, &'a str),
}

impl Caminho<'_> {
    fn texto(&self) -> String {
        match self {
            Caminho::Raiz => "valor".to_string(),
            Caminho::Indice(p, i) => format!("{}[{}]", p.texto(), i + 1),
            Caminho::Chave(p, k) => format!("{}[{}]", p.texto(), py_repr_str(k)),
            Caminho::Campo(p, c) => format!("{}.{}", p.texto(), c),
        }
    }
}

fn recuo(ind: Option<i64>, nivel: usize, out: &mut String) {
    if let Some(n) = ind {
        out.push('\n');
        for _ in 0..n.max(0) as usize * nivel {
            out.push(' ');
        }
    }
}

/// Escreve o JSON de `v` direto em `out` (o mesmo texto de `para_estrutura` + `escrever`, sem a
/// estrutura intermediária). Mapas com chaves que não são textos (que podem coincidir depois de
/// convertidas: `1` e `"1"`) passam pelo caminho antigo, que junta as repetidas.
fn escrever_valor(v: &Valor, caminho: &Caminho, vistos: &mut Vec<usize>, ind: Option<i64>, nivel: usize, out: &mut String) -> Res<()> {
    if vistos.len() > crate::valores::PROFUNDIDADE_MAXIMA {
        return Err(crate::valores::falha_recursao());
    }
    match v {
        Valor::Nulo => out.push_str("null"),
        Valor::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Valor::Int(i) => crate::vm::escrever_inteiro(out, *i),
        Valor::Texto(t) => escapar_json(&t.s, out),
        Valor::Dec(x) if !x.is_nan() && !x.is_infinite() => out.push_str(&crate::num::repr_decimal(*x)),
        Valor::Lista(_) | Valor::Mapa(_) | Valor::Registro(_) => {
            let id = match v {
                Valor::Lista(l) => Rc::as_ptr(l) as usize,
                Valor::Mapa(m) => Rc::as_ptr(m) as usize,
                Valor::Registro(r) => Rc::as_ptr(r) as usize,
                _ => 0,
            };
            if let Valor::Mapa(m) = v {
                if !m.m.borrow().iter().all(|(k, _)| matches!(k, Valor::Texto(_))) {
                    let j = para_estrutura(v, &caminho.texto(), vistos)?;
                    escrever(&j, ind, nivel, out);
                    return Ok(());
                }
            }
            if vistos.contains(&id) {
                return Err(erro("G323", format!("{} contém a si mesmo e não pode ser convertido em JSON.", caminho.texto())));
            }
            vistos.push(id);
            // a conversão não executa código GALO: nada muda os itens enquanto são lidos
            let r = (|| -> Res<()> {
                match v {
                    Valor::Lista(l) => {
                        let itens = l.itens.borrow();
                        let itens = itens.valores();
                        if itens.is_empty() {
                            out.push_str("[]");
                            return Ok(());
                        }
                        out.push('[');
                        for (i, x) in itens.iter().enumerate() {
                            if i > 0 {
                                out.push(',');
                            }
                            recuo(ind, nivel + 1, out);
                            escrever_valor(x, &Caminho::Indice(caminho, i), vistos, ind, nivel + 1, out)?;
                        }
                        recuo(ind, nivel, out);
                        out.push(']');
                    }
                    Valor::Mapa(_) | Valor::Registro(_) => {
                        let sep = match ind {
                            Some(n) if n != 0 => ": ",
                            _ => ":",
                        };
                        let mut primeiro = true;
                        let mut par = |k: &str, x: &Valor, c: &Caminho, out: &mut String, vistos: &mut Vec<usize>| -> Res<()> {
                            out.push(if primeiro { '{' } else { ',' });
                            primeiro = false;
                            recuo(ind, nivel + 1, out);
                            escapar_json(k, out);
                            out.push_str(sep);
                            escrever_valor(x, c, vistos, ind, nivel + 1, out)
                        };
                        match v {
                            Valor::Mapa(m) => {
                                let mm = m.m.borrow();
                                for (k, x) in mm.iter() {
                                    let k = match k {
                                        Valor::Texto(t) => t.s.as_str(),
                                        _ => unreachable!(),
                                    };
                                    par(k, x, &Caminho::Chave(caminho, k), out, vistos)?;
                                }
                            }
                            Valor::Registro(r) => {
                                let valores = r.valores.borrow();
                                for (campo, x) in r.tipo.fields.iter().zip(valores.iter()) {
                                    par(campo, x, &Caminho::Campo(caminho, campo), out, vistos)?;
                                }
                            }
                            _ => unreachable!(),
                        }
                        if primeiro {
                            out.push_str("{}");
                        } else {
                            recuo(ind, nivel, out);
                            out.push('}');
                        }
                    }
                    _ => unreachable!(),
                }
                Ok(())
            })();
            vistos.pop();
            r?
        }
        // os demais casos (inteiros grandes, decimais infinitos, funções...) e as mensagens de
        // erro ficam com o caminho antigo
        _ => {
            let j = para_estrutura(v, &caminho.texto(), vistos)?;
            escrever(&j, ind, nivel, out);
        }
    }
    Ok(())
}

/// json.dumps de um objeto simples {texto: valor} com separadores padrão (", ", ": ").
pub fn objeto_simples(pares: &[(&str, J)]) -> String {
    let mut out = String::from("{");
    for (i, (k, v)) in pares.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        escapar_json(k, &mut out);
        out.push_str(": ");
        let mut s = String::new();
        escrever(v, None, 0, &mut s);
        out.push_str(&s);
    }
    out.push('}');
    out
}

// ---------------------------------------------------------------- JSON -> GALO

struct Erro {
    msg: &'static str,
    pos: usize,
}

/// Lê os bytes do UTF-8 direto: tudo o que o leitor procura (aspas, barra, espaços, dígitos,
/// pontuação) é ASCII, e esses bytes nunca aparecem no meio de um caractere multibyte. As
/// posições são em bytes; só no erro viram posição em caracteres (como no Python).
struct Leitor<'a> {
    s: &'a [u8],
    txt: &'a str,
    prof: usize,
}

const MAX_PROFUNDIDADE: usize = 900;

enum Falhou {
    Decodificacao(Erro),
    Constante(&'static str),
    Profundidade,
}

impl<'a> Leitor<'a> {
    fn ws(&self, mut i: usize) -> usize {
        while i < self.s.len() && matches!(self.s[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        i
    }

    fn comeca(&self, i: usize, t: &str) -> bool {
        self.s[i..].starts_with(t.as_bytes())
    }

    /// scan_once: Err(Ok(pos)) = StopIteration(pos).
    fn valor(&mut self, i: usize) -> Result<(Valor, usize), Result<usize, Falhou>> {
        if i >= self.s.len() {
            return Err(Ok(i));
        }
        match self.s[i] {
            b'"' => self.texto(i + 1).map(|(t, f)| (Valor::texto(t), f)).map_err(Err),
            b'{' => self.objeto(i + 1).map_err(Err),
            b'[' => self.lista(i + 1).map_err(Err),
            b'n' if self.comeca(i, "null") => Ok((Valor::Nulo, i + 4)),
            b't' if self.comeca(i, "true") => Ok((Valor::Bool(true), i + 4)),
            b'f' if self.comeca(i, "false") => Ok((Valor::Bool(false), i + 5)),
            b'N' if self.comeca(i, "NaN") => Err(Err(Falhou::Constante("NaN"))),
            b'I' if self.comeca(i, "Infinity") => Err(Err(Falhou::Constante("Infinity"))),
            b'-' if self.comeca(i, "-Infinity") => Err(Err(Falhou::Constante("-Infinity"))),
            _ => self.numero(i),
        }
    }

    fn numero(&self, inicio: usize) -> Result<(Valor, usize), Result<usize, Falhou>> {
        let s = self.s;
        let mut i = inicio;
        if i < s.len() && s[i] == b'-' {
            i += 1;
            if i >= s.len() {
                return Err(Ok(inicio));
            }
        }
        if i < s.len() && (b'1'..=b'9').contains(&s[i]) {
            i += 1;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
        } else if i < s.len() && s[i] == b'0' {
            i += 1;
        } else {
            return Err(Ok(inicio));
        }
        let mut decimal = false;
        if i + 1 < s.len() && s[i] == b'.' && s[i + 1].is_ascii_digit() {
            i += 2;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            decimal = true;
        }
        if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
            let salvo = i;
            i += 1;
            if i < s.len() && (s[i] == b'-' || s[i] == b'+') {
                i += 1;
            }
            let d0 = i;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            if i > d0 {
                decimal = true;
            } else {
                i = salvo;
            }
        }
        let texto = &self.txt[inicio..i];
        let v = if decimal {
            Valor::Dec(texto.parse::<f64>().unwrap_or(f64::NAN))
        } else if texto.len() <= 18 {
            // até 18 dígitos (com o sinal) sempre cabe em i64: sem passar pelo BigInt
            Valor::Int(texto.parse::<i64>().unwrap())
        } else {
            Valor::de_bigint(texto.parse::<num_bigint::BigInt>().unwrap())
        };
        Ok((v, i))
    }

    fn texto(&self, mut fim: usize) -> Result<(String, usize), Falhou> {
        let s = self.s;
        let n = s.len();
        let comeco = fim - 1;
        let mut out = String::new();
        loop {
            let mut prox = fim;
            let mut c = 0u8;
            while prox < n {
                c = s[prox];
                if c == b'"' || c == b'\\' {
                    break;
                }
                if c <= 0x1f {
                    return Err(Falhou::Decodificacao(Erro { msg: "Invalid control character at", pos: prox }));
                }
                prox += 1;
            }
            if prox >= n || (c != b'"' && c != b'\\') {
                return Err(Falhou::Decodificacao(Erro { msg: "Unterminated string starting at", pos: comeco }));
            }
            out.push_str(&self.txt[fim..prox]);
            prox += 1;
            if c == b'"' {
                return Ok((out, prox));
            }
            if prox == n {
                return Err(Falhou::Decodificacao(Erro { msg: "Unterminated string starting at", pos: comeco }));
            }
            let e = s[prox];
            if e != b'u' {
                fim = prox + 1;
                let ch = match e {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    b'b' => '\u{08}',
                    b'f' => '\u{0c}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    _ => return Err(Falhou::Decodificacao(Erro { msg: "Invalid \\escape", pos: fim - 2 })),
                };
                out.push(ch);
            } else {
                prox += 1;
                fim = prox + 4;
                if fim >= n {
                    return Err(Falhou::Decodificacao(Erro { msg: "Invalid \\uXXXX escape", pos: prox - 1 }));
                }
                let hex = |a: usize, b: usize| -> Option<u32> {
                    let t = &s[a..b];
                    if t.iter().all(|c| c.is_ascii_hexdigit()) {
                        // só dígitos hexadecimais ASCII: é UTF-8 válido
                        u32::from_str_radix(std::str::from_utf8(t).ok()?, 16).ok()
                    } else {
                        None
                    }
                };
                let Some(mut cod) = hex(prox, fim) else {
                    return Err(Falhou::Decodificacao(Erro { msg: "Invalid \\uXXXX escape", pos: fim - 5 }));
                };
                prox = fim;
                if (0xD800..=0xDBFF).contains(&cod) && fim + 6 < n && s[prox] == b'\\' && s[prox + 1] == b'u' {
                    let fim2 = fim + 6;
                    let Some(c2) = hex(prox + 2, fim2) else {
                        return Err(Falhou::Decodificacao(Erro { msg: "Invalid \\uXXXX escape", pos: fim2 - 5 }));
                    };
                    if (0xDC00..=0xDFFF).contains(&c2) {
                        cod = 0x10000 + (((cod - 0xD800) << 10) | (c2 - 0xDC00));
                        fim = fim2;
                    }
                }
                out.push(char::from_u32(cod).unwrap_or('\u{FFFD}'));
            }
        }
    }

    fn lista(&mut self, inicio: usize) -> Result<(Valor, usize), Falhou> {
        self.prof += 1;
        if self.prof > MAX_PROFUNDIDADE {
            return Err(Falhou::Profundidade);
        }
        let mut itens = Vec::new();
        let mut i = self.ws(inicio);
        let n = self.s.len();
        if i < n && self.s[i] != b']' {
            loop {
                let (v, f) = match self.valor(i) {
                    Ok(x) => x,
                    Err(Ok(p)) => return Err(Falhou::Decodificacao(Erro { msg: "Expecting value", pos: p })),
                    Err(Err(e)) => return Err(e),
                };
                itens.push(v);
                i = self.ws(f);
                if i < n && self.s[i] == b']' {
                    break;
                }
                if i >= n || self.s[i] != b',' {
                    return Err(Falhou::Decodificacao(Erro { msg: "Expecting ',' delimiter", pos: i }));
                }
                let virgula = i;
                i = self.ws(i + 1);
                if i < n && self.s[i] == b']' {
                    return Err(Falhou::Decodificacao(Erro { msg: "Illegal trailing comma before end of array", pos: virgula }));
                }
            }
        }
        if i >= n || self.s[i] != b']' {
            return Err(Falhou::Decodificacao(Erro { msg: "Expecting value", pos: i }));
        }
        self.prof -= 1;
        Ok((Valor::lista(itens), i + 1))
    }

    fn objeto(&mut self, inicio: usize) -> Result<(Valor, usize), Falhou> {
        self.prof += 1;
        if self.prof > MAX_PROFUNDIDADE {
            return Err(Falhou::Profundidade);
        }
        let mut m = MapaInterno::default();
        let mut i = self.ws(inicio);
        let n = self.s.len();
        if i >= n || self.s[i] != b'}' {
            loop {
                if i >= n || self.s[i] != b'"' {
                    return Err(Falhou::Decodificacao(Erro { msg: "Expecting property name enclosed in double quotes", pos: i }));
                }
                let (k, f) = self.texto(i + 1)?;
                i = self.ws(f);
                if i >= n || self.s[i] != b':' {
                    return Err(Falhou::Decodificacao(Erro { msg: "Expecting ':' delimiter", pos: i }));
                }
                i = self.ws(i + 1);
                let (v, f) = match self.valor(i) {
                    Ok(x) => x,
                    Err(Ok(p)) => return Err(Falhou::Decodificacao(Erro { msg: "Expecting value", pos: p })),
                    Err(Err(e)) => return Err(e),
                };
                let t = Texto::novo(k);
                m.por_valida(Valor::Texto(t), v);
                i = self.ws(f);
                if i < n && self.s[i] == b'}' {
                    break;
                }
                if i >= n || self.s[i] != b',' {
                    return Err(Falhou::Decodificacao(Erro { msg: "Expecting ',' delimiter", pos: i }));
                }
                let virgula = i;
                i = self.ws(i + 1);
                if i < n && self.s[i] == b'}' {
                    return Err(Falhou::Decodificacao(Erro { msg: "Illegal trailing comma before end of object", pos: virgula }));
                }
            }
        }
        self.prof -= 1;
        Ok((Valor::mapa(m), i + 1))
    }
}

fn traduzir(msg: &str) -> &str {
    match msg {
        "Expecting value" => "esperava um valor",
        "Expecting property name enclosed in double quotes" => "esperava o nome de um campo entre aspas duplas",
        "Expecting ',' delimiter" => "esperava uma vírgula",
        "Expecting ':' delimiter" => "esperava ':'",
        "Unterminated string starting at" => "texto não fechado",
        "Extra data" => "há conteúdo depois do fim do JSON",
        "Invalid control character at" => "caractere de controle inválido",
        m => m,
    }
}

fn erro_decodificacao(chars: &[char], e: Erro) -> Falha {
    let antes = &chars[..e.pos.min(chars.len())];
    let linha = antes.iter().filter(|c| **c == '\n').count() + 1;
    let coluna = match antes.iter().rposition(|c| *c == '\n') {
        Some(p) => e.pos - p,
        None => e.pos + 1,
    };
    erro_s(
        "G323",
        format!("JSON inválido na linha {}, coluna {}: {}.", linha, coluna, traduzir(e.msg)),
        "Confira aspas, vírgulas e chaves. Textos JSON usam aspas duplas.",
    )
}

pub fn decodificar(texto: &str) -> Res<Valor> {
    let mut l = Leitor { s: texto.as_bytes(), txt: texto, prof: 0 };
    let i = l.ws(0);
    let r = match l.valor(i) {
        Ok((v, f)) => {
            let fim = l.ws(f);
            if fim != texto.len() {
                Err(Falhou::Decodificacao(Erro { msg: "Extra data", pos: fim }))
            } else {
                return Ok(v);
            }
        }
        Err(Ok(p)) => Err(Falhou::Decodificacao(Erro { msg: "Expecting value", pos: p })),
        Err(Err(e)) => Err(e),
    };
    match r {
        Err(Falhou::Decodificacao(mut e)) => {
            // posição em bytes -> em caracteres (as mensagens contam caracteres, como o Python)
            let mut b = e.pos.min(texto.len());
            while !texto.is_char_boundary(b) {
                b -= 1;
            }
            e.pos = texto[..b].chars().count();
            let chars: Vec<char> = texto.chars().collect();
            Err(erro_decodificacao(&chars, e))
        }
        Err(Falhou::Constante(c)) => Err(erro("G323", format!("JSON inválido: o valor {} não é permitido em JSON.", c))),
        Err(Falhou::Profundidade) => Err(erro("G323", "JSON aninhado demais.")),
        Ok(v) => Ok(v),
    }
}
