//! Sistema de tipos estático (conservador) da GALO.
//!
//! Um tipo estático é um conjunto de nomes de tipos básicos (ou de registros), ou None quando
//! o tipo é desconhecido ("qualquer"). O analisador só acusa erro quando tem certeza.

use std::collections::BTreeSet;

pub type TipoSet = BTreeSet<String>;

pub const BASE: [&str; 8] = ["inteiro", "decimal", "texto", "booleano", "lista", "mapa", "nulo", "função"];

pub fn set(nomes: &[&str]) -> TipoSet {
    nomes.iter().map(|s| s.to_string()).collect()
}

pub fn all() -> TipoSet {
    set(&BASE)
}
pub fn t_int() -> TipoSet {
    set(&["inteiro"])
}
pub fn t_dec() -> TipoSet {
    set(&["decimal"])
}
pub fn t_num() -> TipoSet {
    set(&["inteiro", "decimal"])
}
pub fn t_texto() -> TipoSet {
    set(&["texto"])
}
pub fn t_bool() -> TipoSet {
    set(&["booleano"])
}
pub fn t_lista() -> TipoSet {
    set(&["lista"])
}
pub fn t_mapa() -> TipoSet {
    set(&["mapa"])
}
pub fn t_nulo() -> TipoSet {
    set(&["nulo"])
}
pub fn t_func() -> TipoSet {
    set(&["função"])
}
pub fn t_indexable() -> TipoSet {
    set(&["lista", "texto", "mapa"])
}
pub fn t_tipo() -> TipoSet {
    set(&["tipo"])
}
pub fn t_modulo() -> TipoSet {
    set(&["módulo"])
}
/// Tipos que certamente não têm campos acessíveis com '.'.
pub fn no_fields() -> TipoSet {
    set(&["inteiro", "decimal", "texto", "booleano", "lista", "nulo", "função", "tipo"])
}

/// Nomes de tipos da linguagem (chave canônica -> tipo; None = qualquer), na ordem do Python.
pub const TYPE_NAMES: [&str; 10] = ["inteiro", "decimal", "numero", "texto", "booleano", "lista", "mapa", "nulo", "funcao", "qualquer"];

pub fn type_name_spec(key: &str) -> Option<Option<TipoSet>> {
    Some(match key {
        "inteiro" => Some(t_int()),
        "decimal" => Some(t_dec()),
        "numero" => Some(t_num()),
        "texto" => Some(t_texto()),
        "booleano" => Some(t_bool()),
        "lista" => Some(t_lista()),
        "mapa" => Some(t_mapa()),
        "nulo" => Some(t_nulo()),
        "funcao" => Some(t_func()),
        "qualquer" => None,
        _ => return None,
    })
}

pub fn eh_nome_de_tipo(key: &str) -> bool {
    TYPE_NAMES.contains(&key)
}

pub const DISPLAY_TYPE_NAMES: [&str; 10] = ["inteiro", "decimal", "número", "texto", "booleano", "lista", "mapa", "função", "nulo", "qualquer"];

/// Forma ordenada de um tipo: tipos básicos na ordem de BASE, depois registros (ordem alfabética).
pub fn spec_tuple(spec: &Option<TipoSet>) -> Option<Vec<String>> {
    let s = spec.as_ref()?;
    let mut out: Vec<String> = BASE.iter().filter(|n| s.contains(**n)).map(|n| n.to_string()).collect();
    out.extend(s.iter().filter(|n| !BASE.contains(&n.as_str())).cloned());
    Some(out)
}

/// spec_tuple de um tipo conhecido.
pub fn tupla(s: &TipoSet) -> Vec<String> {
    spec_tuple(&Some(s.clone())).unwrap()
}

/// Algum dos tipos possíveis do valor é aceito pela anotação?
pub fn compatible(value: &Option<TipoSet>, spec: &Option<TipoSet>) -> bool {
    let (Some(v), Some(s)) = (value, spec) else { return true };
    v.iter().any(|t| s.contains(t) || (t == "inteiro" && s.contains("decimal")))
}

pub fn subset(a: &TipoSet, b: &TipoSet) -> bool {
    a.is_subset(b)
}

pub fn intersecta(a: &TipoSet, b: &TipoSet) -> bool {
    a.iter().any(|x| b.contains(x))
}

/// Resultado de um operador binário para um par de tipos básicos.
pub fn binop_rule(op: &str, a: &str, b: &str) -> Option<TipoSet> {
    let num = |x: &str| x == "inteiro" || x == "decimal";
    match op {
        "+" | "-" | "*" | "//" | "%" => {
            if num(a) && num(b) {
                return Some(if a == "inteiro" && b == "inteiro" { t_int() } else { t_dec() });
            }
            match (op, a, b) {
                ("+", "texto", "texto") => Some(t_texto()),
                ("+", "lista", "lista") => Some(t_lista()),
                ("*", "texto", "inteiro") | ("*", "inteiro", "texto") => Some(t_texto()),
                _ => None,
            }
        }
        "/" => {
            if num(a) && num(b) {
                Some(t_dec())
            } else {
                None
            }
        }
        "^" => match (a, b) {
            ("inteiro", "inteiro") => Some(t_num()),
            ("inteiro", "decimal") | ("decimal", "inteiro") | ("decimal", "decimal") => Some(t_dec()),
            _ => None,
        },
        _ => None,
    }
}

pub fn order_pair(a: &str, b: &str) -> bool {
    let num = |x: &str| x == "inteiro" || x == "decimal";
    (num(a) && num(b)) || (a == "texto" && b == "texto")
}
