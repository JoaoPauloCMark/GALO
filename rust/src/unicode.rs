//! Pequenas funções Unicode com o comportamento do Python (str.lower, str.upper, str.title...).

/// Forma "título" de um caractere (como a primeira letra de `str.capitalize()` no Python).
pub fn titulo(c: char) -> String {
    match c {
        '\u{01C4}' | '\u{01C5}' | '\u{01C6}' => "\u{01C5}".into(),
        '\u{01C7}' | '\u{01C8}' | '\u{01C9}' => "\u{01C8}".into(),
        '\u{01CA}' | '\u{01CB}' | '\u{01CC}' => "\u{01CB}".into(),
        '\u{01F1}' | '\u{01F2}' | '\u{01F3}' => "\u{01F2}".into(),
        'ß' => "Ss".into(),
        'ﬀ' => "Ff".into(),
        'ﬁ' => "Fi".into(),
        'ﬂ' => "Fl".into(),
        'ﬃ' => "Ffi".into(),
        'ﬄ' => "Ffl".into(),
        'ﬅ' | 'ﬆ' => "St".into(),
        _ => c.to_uppercase().collect(),
    }
}

pub fn minusculas_char(c: char) -> String {
    c.to_lowercase().collect()
}

/// `str.isalpha()` do Python para um caractere (categorias L*).
pub fn eh_letra(c: char) -> bool {
    c.is_alphabetic() && !eh_marca_ou_numero_nao_letra(c)
}

fn eh_marca_ou_numero_nao_letra(c: char) -> bool {
    // `char::is_alphabetic` (propriedade Alphabetic) inclui algumas marcas e números (Nl) que o
    // Python não considera letras. Os casos comuns são as marcas combinantes.
    unicode_normalization::char::is_combining_mark(c) || matches!(c, '\u{2160}'..='\u{2188}' | '\u{3007}' | '\u{3021}'..='\u{3029}' | '\u{3038}'..='\u{303A}')
}

/// `str.isdigit()` do Python (dígitos decimais e sobrescritos mais comuns).
pub fn eh_digito(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '²' | '³' | '¹') || (c.is_numeric() && c.to_digit(10).is_some()) || eh_digito_decimal_unicode(c)
}

/// `str.isdecimal()`: categoria Nd.
pub fn eh_digito_decimal_unicode(c: char) -> bool {
    if c.is_ascii_digit() {
        return true;
    }
    // Faixas Nd mais usadas (árabe, devanágari, larguras completas...).
    matches!(c,
        '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}' | '\u{07C0}'..='\u{07C9}' | '\u{0966}'..='\u{096F}'
        | '\u{09E6}'..='\u{09EF}' | '\u{0A66}'..='\u{0A6F}' | '\u{0AE6}'..='\u{0AEF}' | '\u{0B66}'..='\u{0B6F}'
        | '\u{0BE6}'..='\u{0BEF}' | '\u{0C66}'..='\u{0C6F}' | '\u{0CE6}'..='\u{0CEF}' | '\u{0D66}'..='\u{0D6F}'
        | '\u{0E50}'..='\u{0E59}' | '\u{0ED0}'..='\u{0ED9}' | '\u{0F20}'..='\u{0F29}' | '\u{1040}'..='\u{1049}'
        | '\u{FF10}'..='\u{FF19}')
}

/// `str.isalnum()` do Python para um caractere.
pub fn eh_alfanumerico(c: char) -> bool {
    eh_letra(c) || c.is_numeric()
}
