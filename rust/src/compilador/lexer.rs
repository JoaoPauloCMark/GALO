//! Analisador léxico da GALO: transforma código-fonte em tokens.

use super::tokens::*;
use crate::erros::{GaloErro, Tipo};
use unicode_general_category::{get_general_category, GeneralCategory as GC};
use unicode_normalization::UnicodeNormalization;

/// `str.isalpha()` do Python: categorias Lu, Ll, Lt, Lm, Lo.
pub fn eh_alfa(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic();
    }
    matches!(
        get_general_category(c),
        GC::UppercaseLetter | GC::LowercaseLetter | GC::TitlecaseLetter | GC::ModifierLetter | GC::OtherLetter
    )
}

pub fn is_ident_start(c: char) -> bool {
    c == '_' || eh_alfa(c)
}

pub fn is_ident_char(c: char) -> bool {
    if c == '_' || eh_alfa(c) || c.is_ascii_digit() {
        return true;
    }
    if c.is_ascii() {
        return false;
    }
    matches!(get_general_category(c), GC::NonspacingMark | GC::SpacingMark | GC::DecimalNumber)
}

pub fn normalize_source(source: &str) -> String {
    let s = source.strip_prefix('\u{feff}').unwrap_or(source);
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    if s.is_ascii() {
        s
    } else {
        s.nfc().collect()
    }
}

pub struct Lexer {
    src: Vec<char>,
    n: usize,
    i: usize,
    line: i64,
    col: i64,
    filename: Option<String>,
}

type R<T> = Result<T, GaloErro>;

fn escape_char(e: char) -> Option<char> {
    Some(match e {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '"' => '"',
        '\\' => '\\',
        '{' => '{',
        '}' => '}',
        '0' => '\0',
        _ => return None,
    })
}

impl Lexer {
    pub fn novo(source: &str, filename: Option<&str>) -> Lexer {
        let src: Vec<char> = normalize_source(source).chars().collect();
        let n = src.len();
        Lexer { src, n, i: 0, line: 1, col: 1, filename: filename.map(|s| s.to_string()) }
    }

    #[allow(clippy::too_many_arguments)]
    fn erro(&self, code: &str, message: impl Into<String>, line: Option<i64>, col: Option<i64>, length: i64, suggestion: Option<String>, incomplete: bool) -> GaloErro {
        let mut e = GaloErro::novo(Tipo::Lexico, code, message);
        e.line = Some(line.unwrap_or(self.line));
        e.col = Some(col.unwrap_or(self.col));
        e.length = length.max(1);
        e.suggestion = suggestion;
        e.file = self.filename.clone();
        e.incomplete = incomplete;
        e
    }

    fn peek(&self, k: usize) -> Option<char> {
        self.src.get(self.i + k).copied()
    }

    fn adv(&mut self) -> char {
        let c = self.src[self.i];
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        c
    }

    fn texto(&self, a: usize, b: usize) -> String {
        self.src[a..b].iter().collect()
    }

    fn comeca_com(&self, j: usize, s: &str) -> bool {
        let cs: Vec<char> = s.chars().collect();
        j + cs.len() <= self.n && self.src[j..j + cs.len()] == cs[..]
    }

    pub fn tokenize(&mut self) -> R<Vec<Token>> {
        self.scan(false, None)
    }

    fn scan(&mut self, in_interp: bool, opened_at: Option<(i64, i64)>) -> R<Vec<Token>> {
        let mut toks: Vec<Token> = Vec::new();
        let mut depth = 0i64;
        let mut bol = !in_interp;
        loop {
            if self.i >= self.n {
                if in_interp {
                    let (l, c) = match opened_at {
                        Some((l, c)) => (Some(l), Some(c)),
                        None => (None, None),
                    };
                    return Err(self.erro(
                        "G005",
                        "A interpolação iniciada com '{' não foi fechada com '}'.",
                        l,
                        c,
                        1,
                        Some("Feche a expressão com '}' antes das aspas finais.".into()),
                        false,
                    ));
                }
                break;
            }
            let c = self.src[self.i];
            if c == ' ' || c == '\t' {
                self.adv();
                continue;
            }
            if c == '\n' {
                if in_interp {
                    return Err(self.erro(
                        "G005",
                        "A interpolação '{...}' precisa ser fechada na mesma linha.",
                        None,
                        None,
                        1,
                        Some("Feche a expressão com '}' e o texto com aspas na mesma linha.".into()),
                        false,
                    ));
                }
                if toks.last().map_or(false, |t| t.kind != NL) {
                    toks.push(Token::novo(NL, TokVal::Nada, self.line, self.col, 1));
                }
                self.adv();
                bol = true;
                continue;
            }
            if c == '#' {
                if in_interp {
                    return Err(self.erro("G005", "Comentários não são permitidos dentro de uma interpolação '{...}'.", None, None, 1, None, false));
                }
                self.comment()?;
                continue;
            }
            let mut tok = if c.is_ascii_digit() {
                self.number()?
            } else if c == '\'' {
                self.string('\'')?
            } else if c == '"' {
                if in_interp {
                    match self.string('"') {
                        Ok(t) => t,
                        Err(e) => {
                            if e.code != "G002" || opened_at.is_none() {
                                return Err(e);
                            }
                            let (l, cc) = opened_at.unwrap();
                            return Err(self.erro(
                                "G005",
                                "A interpolação iniciada com '{' não foi fechada com '}'.",
                                Some(l),
                                Some(cc),
                                1,
                                Some("Feche a expressão com '}' antes das aspas finais. Para escrever uma chave literal, use \\{.".into()),
                                false,
                            ));
                        }
                    }
                } else {
                    self.string('"')?
                }
            } else if is_ident_start(c) {
                self.word()
            } else {
                if in_interp && c == '}' && depth == 0 {
                    self.adv();
                    toks.push(Token::novo(EOF, TokVal::Nada, self.line, self.col, 1));
                    return Ok(toks);
                }
                let t = self.operator()?;
                if in_interp {
                    if t.kind == "{" {
                        depth += 1;
                    } else if t.kind == "}" {
                        depth -= 1;
                    }
                }
                t
            };
            tok.bol = bol;
            bol = false;
            toks.push(tok);
        }
        if toks.last().map_or(false, |t| t.kind != NL) {
            toks.push(Token::novo(NL, TokVal::Nada, self.line, self.col, 1));
        }
        toks.push(Token::novo(EOF, TokVal::Nada, self.line, self.col, 1));
        Ok(toks)
    }

    fn comment(&mut self) -> R<()> {
        if self.peek(1) == Some('[') {
            let (sl, sc) = (self.line, self.col);
            self.adv();
            self.adv();
            let mut depth = 1;
            while depth > 0 {
                if self.i >= self.n {
                    return Err(self.erro(
                        "G006",
                        "O comentário de bloco iniciado com '#[' não foi fechado.",
                        Some(sl),
                        Some(sc),
                        2,
                        Some("Feche o comentário com ']#'.".into()),
                        true,
                    ));
                }
                if self.peek(0) == Some('#') && self.peek(1) == Some('[') {
                    self.adv();
                    self.adv();
                    depth += 1;
                } else if self.peek(0) == Some(']') && self.peek(1) == Some('#') {
                    self.adv();
                    self.adv();
                    depth -= 1;
                } else {
                    self.adv();
                }
            }
            return Ok(());
        }
        while self.i < self.n && self.src[self.i] != '\n' {
            self.adv();
        }
        Ok(())
    }

    fn digits(&mut self) {
        loop {
            match self.peek(0) {
                Some(c) if c.is_ascii_digit() => {
                    self.adv();
                }
                Some('_') if self.peek(1).map_or(false, |d| d.is_ascii_digit()) => {
                    self.adv();
                }
                _ => return,
            }
        }
    }

    fn number(&mut self) -> R<Token> {
        let (start, line, col) = (self.i, self.line, self.col);
        self.digits();
        let mut is_dec = false;
        if self.peek(0) == Some('.') && self.peek(1).map_or(false, |d| d.is_ascii_digit()) {
            self.adv();
            self.digits();
            is_dec = true;
        } else if self.peek(0) == Some('.') && !is_ident_start(self.peek(1).unwrap_or('0')) {
            let text = self.texto(start, self.i);
            let n = text.chars().count() as i64;
            return Err(self.erro(
                "G003",
                format!("Número decimal incompleto: '{}.'.", text),
                Some(line),
                Some(col),
                n + 1,
                Some(format!("Escreva os dígitos depois do ponto, por exemplo: {}.0", text)),
                false,
            ));
        }
        if let Some(c) = self.peek(0) {
            if c == 'e' || c == 'E' {
                let nxt = self.peek(1);
                let ok = nxt.map_or(false, |d| d.is_ascii_digit())
                    || (matches!(nxt, Some('+') | Some('-')) && self.peek(2).map_or(false, |d| d.is_ascii_digit()));
                if ok {
                    self.adv();
                    if matches!(self.peek(0), Some('+') | Some('-')) {
                        self.adv();
                    }
                    self.digits();
                    is_dec = true;
                }
            }
        }
        if let Some(c) = self.peek(0) {
            if is_ident_char(c) {
                while self.peek(0).map_or(false, is_ident_char) {
                    self.adv();
                }
                let text = self.texto(start, self.i);
                let n = text.chars().count() as i64;
                return Err(self.erro(
                    "G003",
                    format!("Número malformado: '{}'.", text),
                    Some(line),
                    Some(col),
                    n,
                    Some("Nomes de variáveis não podem começar com dígitos, e números não podem conter letras.".into()),
                    false,
                ));
            }
        }
        let text = self.texto(start, self.i);
        let n = text.chars().count() as i64;
        if text.contains("__") || text.ends_with('_') {
            return Err(self.erro(
                "G003",
                format!("Número malformado: '{}'.", text),
                Some(line),
                Some(col),
                n,
                Some("Use '_' apenas entre dígitos, como em 1_000_000.".into()),
                false,
            ));
        }
        let clean: String = text.chars().filter(|c| *c != '_').collect();
        let mut t = if is_dec {
            Token::novo(DECIMAL, TokVal::Decimal(clean.parse::<f64>().unwrap_or(f64::INFINITY)), line, col, n)
        } else {
            Token::novo(INTEIRO, TokVal::Inteiro(clean.parse().unwrap()), line, col, n)
        };
        t.text = text;
        Ok(t)
    }

    fn long_string_indent(&self, delim: &str) -> usize {
        let mut j = self.i + 3;
        while j < self.n && !(self.comeca_com(j, delim) && self.src[j - 1] != '\\') {
            j += 1;
        }
        let corpo: String = self.src[(self.i + 3).min(j)..j].iter().collect();
        let linhas: Vec<&str> = corpo.split('\n').skip(1).collect();
        let mut recuos = Vec::new();
        for (k, ln) in linhas.iter().enumerate() {
            let stripped = ln.trim_start_matches([' ', '\t']);
            if !stripped.is_empty() || k == linhas.len() - 1 {
                recuos.push(ln.chars().count() - stripped.chars().count());
            }
        }
        recuos.into_iter().min().unwrap_or(0)
    }

    fn interpolation(&mut self, parts: &mut Vec<Parte>, buf: &mut Vec<char>) -> R<()> {
        let (bl, bc) = (self.line, self.col);
        self.adv();
        if !buf.is_empty() {
            parts.push(Parte::Texto(buf.iter().collect()));
            buf.clear();
        }
        let sub = self.scan(true, Some((bl, bc)))?;
        if sub.len() == 1 {
            return Err(self.erro(
                "G005",
                "Interpolação vazia: '{}' precisa conter uma expressão.",
                Some(bl),
                Some(bc),
                2,
                Some("Coloque uma expressão entre as chaves, como {nome}, escreva \\{ para mostrar uma chave ou use aspas simples ('...') para um texto sem interpolação.".into()),
                false,
            ));
        }
        parts.push(Parte::Interp { tokens: sub, line: bl, col: bc + 1 });
        Ok(())
    }

    fn long_string(&mut self, quote: char) -> R<Token> {
        let delim: String = std::iter::repeat(quote).take(3).collect();
        let interpolate = quote == '"';
        let (line, col) = (self.line, self.col);
        let indent = self.long_string_indent(&delim);
        for _ in 0..3 {
            self.adv();
        }
        let mut parts: Vec<Parte> = Vec::new();
        let mut buf: Vec<char> = Vec::new();
        let mut k = self.i;
        while k < self.n && (self.src[k] == ' ' || self.src[k] == '\t') {
            k += 1;
        }
        if k < self.n && self.src[k] == '\n' {
            while self.i <= k {
                self.adv();
            }
            self.skip_indent(indent);
        }
        let mut line_start = 0usize;
        loop {
            if self.i >= self.n {
                return Err(self.erro(
                    "G002",
                    format!("O texto multilinha iniciado na linha {}, coluna {} não foi fechado.", line, col),
                    Some(line),
                    Some(col),
                    3,
                    Some(format!("Feche o texto com três aspas: {}", delim)),
                    true,
                ));
            }
            if self.comeca_com(self.i, &delim) {
                for _ in 0..3 {
                    self.adv();
                }
                if buf[line_start.min(buf.len())..].iter().all(|c| *c == ' ' || *c == '\t') {
                    buf.truncate(line_start.min(buf.len()));
                }
                break;
            }
            let c = self.src[self.i];
            if c == '\n' {
                let ch = self.adv();
                buf.push(ch);
                self.skip_indent(indent);
                line_start = buf.len();
                continue;
            }
            if c == '\\' {
                if interpolate {
                    self.escape(&mut buf)?;
                } else {
                    self.raw_backslash(&mut buf, quote);
                }
                continue;
            }
            if c == '{' && interpolate {
                self.interpolation(&mut parts, &mut buf)?;
                line_start = 0;
                continue;
            }
            let ch = self.adv();
            buf.push(ch);
        }
        if !buf.is_empty() || parts.is_empty() {
            parts.push(Parte::Texto(buf.iter().collect()));
        }
        let mut t = Token::novo(TEXTO, TokVal::Partes(parts), line, col, 3);
        t.text = delim;
        Ok(t)
    }

    fn raw_backslash(&mut self, buf: &mut Vec<char>, quote: char) {
        self.adv();
        if self.peek(0) == Some(quote) {
            let c = self.adv();
            buf.push(c);
        } else {
            buf.push('\\');
        }
    }

    fn skip_indent(&mut self, indent: usize) {
        let mut skipped = 0;
        while skipped < indent && self.i < self.n && (self.src[self.i] == ' ' || self.src[self.i] == '\t') {
            self.adv();
            skipped += 1;
        }
    }

    fn escape(&mut self, buf: &mut Vec<char>) -> R<()> {
        let (el, ec) = (self.line, self.col);
        self.adv();
        let e = self.peek(0);
        match e {
            Some('\'') => {
                self.adv();
                buf.push('\'');
            }
            Some(c) if escape_char(c).is_some() => {
                self.adv();
                buf.push(escape_char(c).unwrap());
            }
            Some('u') => {
                self.adv();
                let hexa: String = self.src[self.i..(self.i + 4).min(self.n)].iter().collect();
                if hexa.chars().count() == 4 && hexa.chars().all(|h| h.is_ascii_hexdigit()) {
                    for _ in 0..4 {
                        self.adv();
                    }
                    let cod = u32::from_str_radix(&hexa, 16).unwrap();
                    buf.push(char::from_u32(cod).unwrap_or('\u{FFFD}'));
                } else {
                    return Err(self.erro(
                        "G004",
                        "Sequência '\\u' deve ser seguida de 4 dígitos hexadecimais.",
                        Some(el),
                        Some(ec),
                        2,
                        Some("Exemplo: \\u00e9 representa 'é'.".into()),
                        false,
                    ));
                }
            }
            _ => {
                let s = e.map(|c| c.to_string()).unwrap_or_default();
                return Err(self.erro(
                    "G004",
                    format!("Sequência de escape inválida: '\\{}'.", s),
                    Some(el),
                    Some(ec),
                    2,
                    Some("Sequências válidas: \\n (nova linha), \\t (tabulação), \\\" e \\' (aspas), \\\\ (barra), \\{ e \\} (chaves), \\uXXXX (caractere Unicode).".into()),
                    false,
                ));
            }
        }
        Ok(())
    }

    fn string(&mut self, quote: char) -> R<Token> {
        let delim: String = std::iter::repeat(quote).take(3).collect();
        if self.comeca_com(self.i, &delim) {
            return self.long_string(quote);
        }
        let interpolate = quote == '"';
        let (start, line, col) = (self.i, self.line, self.col);
        self.adv();
        let mut parts: Vec<Parte> = Vec::new();
        let mut buf: Vec<char> = Vec::new();
        loop {
            if self.i >= self.n || self.peek(0) == Some('\n') {
                return Err(self.erro(
                    "G002",
                    format!("O texto iniciado na linha {}, coluna {} não foi fechado.", line, col),
                    Some(line),
                    Some(col),
                    ((self.i - start) as i64).max(1),
                    Some(format!(
                        "Feche o texto com aspas ({}) na mesma linha. Para quebrar linhas dentro do texto, use \\n ou um texto de várias linhas entre {}.",
                        quote, delim
                    )),
                    false,
                ));
            }
            let c = self.src[self.i];
            if c == quote {
                self.adv();
                break;
            }
            if c == '\\' {
                if interpolate {
                    self.escape(&mut buf)?;
                } else {
                    self.raw_backslash(&mut buf, quote);
                }
                continue;
            }
            if c == '{' && interpolate {
                self.interpolation(&mut parts, &mut buf)?;
                continue;
            }
            let ch = self.adv();
            buf.push(ch);
        }
        if !buf.is_empty() || parts.is_empty() {
            parts.push(Parte::Texto(buf.iter().collect()));
        }
        let mut t = Token::novo(TEXTO, TokVal::Partes(parts), line, col, (self.i - start) as i64);
        t.text = self.texto(start, self.i);
        Ok(t)
    }

    fn word(&mut self) -> Token {
        let (start, line, col) = (self.i, self.line, self.col);
        while self.i < self.n && is_ident_char(self.src[self.i]) {
            self.adv();
        }
        let text = self.texto(start, self.i);
        let key = crate::nomes::canonico(&text);
        let n = text.chars().count() as i64;
        let kind = keyword_by_key(&key).unwrap_or(NOME);
        let mut t = Token::novo(kind, TokVal::Palavra(text.clone()), line, col, n);
        t.key = key;
        t.text = text;
        t
    }

    fn operator(&mut self) -> R<Token> {
        let (line, col) = (self.line, self.col);
        let two: String = self.src[self.i..(self.i + 2).min(self.n)].iter().collect();
        if let Some(op) = OPERATORS_2.iter().find(|o| **o == two) {
            self.adv();
            self.adv();
            let mut t = Token::novo(op, TokVal::Simbolo(two.clone()), line, col, 2);
            t.text = two;
            return Ok(t);
        }
        if two == "&&" {
            return Err(self.erro("G007", "O operador '&&' não existe em GALO.", Some(line), Some(col), 2,
                                 Some("Use a palavra 'e': se a > 0 e b > 0 então".into()), false));
        }
        if two == "||" {
            return Err(self.erro("G007", "O operador '||' não existe em GALO.", Some(line), Some(col), 2,
                                 Some("Use a palavra 'ou': se a > 0 ou b > 0 então".into()), false));
        }
        let c = self.src[self.i];
        if OPERATORS_1.contains(c) {
            self.adv();
            let s = c.to_string();
            let mut t = Token::novo(kind_estatico(&s), TokVal::Simbolo(s.clone()), line, col, 1);
            t.text = s;
            return Ok(t);
        }
        if c == '!' {
            return Err(self.erro("G007", "O símbolo '!' não existe sozinho em GALO.", Some(line), Some(col), 1,
                                 Some("Use 'não' para negar (não pronto) e '!=' para 'diferente de'.".into()), false));
        }
        if c == '&' || c == '|' {
            return Err(self.erro("G007", format!("O símbolo '{}' não existe em GALO.", c), Some(line), Some(col), 1,
                                 Some("Use as palavras 'e' e 'ou' para combinar condições.".into()), false));
        }
        if "“”„«»".contains(c) {
            return Err(self.erro("G001", format!("Aspas tipográficas '{}' não são reconhecidas.", c), Some(line), Some(col), 1,
                                 Some("Use aspas retas (\"), como as do teclado. Editores de texto às vezes trocam as aspas automaticamente.".into()), false));
        }
        let nome = unicode_names2::name(c).map(|n| n.to_string()).unwrap_or_else(|| "sem nome".into());
        Err(self.erro(
            "G001",
            format!("Caractere inválido '{}' (U+{:04X}, {}).", c, c as u32, nome),
            Some(line),
            Some(col),
            1,
            Some("Remova este caractere ou coloque-o dentro de um texto entre aspas.".into()),
            false,
        ))
    }
}

pub fn tokenize(source: &str, filename: Option<&str>) -> Result<Vec<Token>, GaloErro> {
    Lexer::novo(source, filename).tokenize()
}
