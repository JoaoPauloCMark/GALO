//! Definição dos tokens da GALO.

use num_bigint::BigInt;

/// Palavras reservadas: não podem ser usadas como nomes.
pub const KEYWORDS: &[&str] = &[
    "programa", "defina", "constante", "como", "mostre", "se", "então", "senão", "fim", "enquanto", "faça", "repita",
    "para", "em", "função", "retorna", "retorne", "pare", "continue", "tente", "capture", "lance", "e", "ou", "não",
    "verdadeiro", "falso", "nulo", "importe", "registro", "eu",
];

/// Palavras que iniciam instruções (usadas para sugerir correções de digitação).
pub const STATEMENT_KEYWORDS: &[&str] = &[
    "defina", "constante", "mostre", "se", "enquanto", "repita", "para", "função", "retorne", "pare", "continue", "tente",
    "lance", "programa", "importe", "registro",
];

/// Palavras que encerram blocos.
pub const BLOCK_ENDERS: &[&str] = &["fim", "senão", "capture"];

pub const NOME: &str = "NOME";
pub const INTEIRO: &str = "INTEIRO";
pub const DECIMAL: &str = "DECIMAL";
pub const TEXTO: &str = "TEXTO";
pub const NL: &str = "NL";
pub const EOF: &str = "EOF";

pub const OPERATORS_2: &[&str] = &["//", "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "??"];
pub const OPERATORS_1: &str = "+-*/%^<>=()[]{},:.;";

/// A palavra-chave (forma oficial) cuja forma canônica é `key`.
pub fn keyword_by_key(key: &str) -> Option<&'static str> {
    KEYWORDS.iter().copied().find(|k| crate::nomes::canonical(k) == key)
}

pub fn eh_keyword(kind: &str) -> bool {
    KEYWORDS.contains(&kind)
}

/// Converte um texto de tipo de token na constante estática correspondente.
pub fn kind_estatico(s: &str) -> &'static str {
    for k in KEYWORDS.iter().chain(OPERATORS_2.iter()) {
        if *k == s {
            return k;
        }
    }
    for op in [
        "+", "-", "*", "/", "%", "^", "<", ">", "=", "(", ")", "[", "]", "{", "}", ",", ":", ".", ";",
    ] {
        if op == s {
            return op;
        }
    }
    match s {
        "NOME" => NOME,
        "INTEIRO" => INTEIRO,
        "DECIMAL" => DECIMAL,
        "TEXTO" => TEXTO,
        "NL" => NL,
        _ => EOF,
    }
}

#[derive(Clone, Debug)]
pub enum Parte {
    Texto(String),
    Interp { tokens: Vec<Token>, line: i64, col: i64 },
}

#[derive(Clone, Debug)]
pub enum TokVal {
    Nada,
    Palavra(String),
    Inteiro(BigInt),
    Decimal(f64),
    Partes(Vec<Parte>),
    Simbolo(String),
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: &'static str,
    pub value: TokVal,
    pub line: i64,
    pub col: i64,
    pub length: i64,
    pub key: String,
    pub text: String,
    /// Primeiro token da linha.
    pub bol: bool,
}

impl Token {
    pub fn novo(kind: &'static str, value: TokVal, line: i64, col: i64, length: i64) -> Token {
        Token { kind, value, line, col, length, key: String::new(), text: String::new(), bol: false }
    }

    /// Descrição legível, usada nas mensagens de erro.
    pub fn describe(&self) -> String {
        let k = self.kind;
        if k == NOME {
            return format!("o nome \"{}\"", self.text);
        }
        if k == INTEIRO || k == DECIMAL {
            return format!("o número {}", self.text);
        }
        if k == TEXTO {
            return "um texto entre aspas".into();
        }
        if k == NL {
            return "o fim da linha".into();
        }
        if k == EOF {
            return "o fim do arquivo".into();
        }
        if eh_keyword(k) {
            return format!("a palavra \"{}\"", if self.text.is_empty() { k } else { &self.text });
        }
        format!("o símbolo \"{}\"", k)
    }

    /// Valor mostrado por `galo tokens`.
    pub fn valor_texto(&self) -> String {
        if !self.text.is_empty() {
            return self.text.clone();
        }
        match &self.value {
            TokVal::Nada => "None".into(),
            TokVal::Palavra(s) | TokVal::Simbolo(s) => s.clone(),
            TokVal::Inteiro(i) => i.to_string(),
            TokVal::Decimal(x) => crate::num::repr_decimal(*x),
            TokVal::Partes(p) => format!("{:?}", p.len()),
        }
    }

    pub fn partes(&self) -> &[Parte] {
        match &self.value {
            TokVal::Partes(p) => p,
            _ => &[],
        }
    }
}
