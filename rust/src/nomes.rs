//! Forma canônica de nomes, compartilhada pelo compilador e pela máquina virtual.
//!
//! Em GALO, `função`/`funcao` e `pontuação`/`pontuacao` são o mesmo nome: a forma canônica
//! remove acentos e cedilha (decomposição NFD, retirada das marcas combinantes, recomposição
//! NFC). Maiúsculas e minúsculas continuam diferentes.

use std::borrow::Cow;
use unicode_normalization::char::canonical_combining_class;
use unicode_normalization::UnicodeNormalization;

pub fn canonical(texto: &str) -> Cow<'_, str> {
    if texto.is_ascii() {
        return Cow::Borrowed(texto);
    }
    let sem_marcas: String = texto.nfd().filter(|c| canonical_combining_class(*c) == 0).collect();
    Cow::Owned(sem_marcas.nfc().collect())
}

pub fn canonico(texto: &str) -> String {
    canonical(texto).into_owned()
}

/// `str.isspace()` do Python (espaços Unicode e os separadores 0x1C–0x1F).
pub fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.strip()` do Python.
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

/// `str.splitlines()` do Python (sem manter os terminadores).
pub fn py_splitlines(s: &str) -> Vec<&str> {
    let mut linhas = Vec::new();
    let mut inicio = 0;
    let bytes = s.as_bytes();
    let mut iter = s.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        let fim_de_linha = matches!(
            c,
            '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if fim_de_linha {
            linhas.push(&s[inicio..i]);
            let mut prox = i + c.len_utf8();
            if c == '\r' && prox < bytes.len() && bytes[prox] == b'\n' {
                iter.next();
                prox += 1;
            }
            inicio = prox;
        }
    }
    if inicio < s.len() {
        linhas.push(&s[inicio..]);
    }
    linhas
}

/// Primeira letra maiúscula (`str.capitalize()` do Python aplicado só ao primeiro caractere,
/// como nas mensagens: o restante já está em minúsculas).
pub fn primeira_maiuscula(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(p) => p.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// `str.capitalize()` do Python: primeira letra maiúscula (forma "title") e o resto minúsculo.
pub fn py_capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(p) => {
            let mut r: String = crate::unicode::titulo(p);
            for ch in c {
                r.push_str(&crate::unicode::minusculas_char(ch));
            }
            r
        }
        None => String::new(),
    }
}
