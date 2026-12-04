//! Semântica das operações da GALO (aritmética, comparação, acesso por posição, iteração).

use crate::erros::{falha, falha_estouro, falha_s, Falha, Res};
use crate::num;
use crate::valores::*;
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{Signed, ToPrimitive, Zero, One, Pow};
use std::cmp::Ordering;
use std::rc::Rc;

pub const MAX_POW_BITS: u64 = 1 << 26;

fn verbo(op: &str) -> String {
    match op {
        "+" => "somar".into(),
        "-" => "subtrair".into(),
        "*" => "multiplicar".into(),
        "/" => "dividir".into(),
        "//" => "fazer a divisão inteira entre".into(),
        "%" => "calcular o resto entre".into(),
        "^" => "calcular a potência entre".into(),
        _ => format!("aplicar '{}' a", op),
    }
}

pub fn binop_message(op: &str, ta: &str, tb: &str) -> (String, Option<String>) {
    let msg = format!("Não é possível {} {} e {} (operador '{}').", verbo(op), article(ta), article(tb), op);
    let nums = |t: &str| t == "inteiro" || t == "decimal";
    let sugestao = if op == "+" && ((ta == "texto" && nums(tb)) || (tb == "texto" && nums(ta))) {
        Some("Para juntar texto e número, use interpolação: \"Total: {valor}\" ou converta com texto(valor).".to_string())
    } else if (ta == "texto" || tb == "texto") && (nums(ta) || nums(tb)) {
        Some("Se o texto contém um número, converta-o antes: número(texto).".to_string())
    } else if ta == "nulo" || tb == "nulo" {
        Some("Um dos valores é nulo. Verifique se a variável recebeu um valor antes desta operação.".to_string())
    } else if ta == "booleano" || tb == "booleano" {
        Some("Booleanos (verdadeiro/falso) não são números em GALO.".to_string())
    } else {
        None
    };
    (msg, sugestao)
}

pub fn binop_error(op: &str, a: &Valor, b: &Valor) -> Falha {
    let (msg, s) = binop_message(op, &type_name(a), &type_name(b));
    let mut e = crate::erros::GaloErro::execucao("G302", msg);
    e.suggestion = s;
    Falha::Erro(Box::new(e))
}

pub fn division_by_zero() -> Falha {
    falha_s("G303", "Divisão por zero.", "Verifique se o divisor é diferente de zero antes de dividir.")
}

/// Resultado infinito a partir de operandos finitos é estouro (G317).
fn sem_estouro(r: f64, a: f64, b: f64) -> Res<Valor> {
    if r.is_infinite() && !a.is_infinite() && !b.is_infinite() {
        return Err(falha_estouro());
    }
    Ok(Valor::Dec(r))
}

/// Converte um número em decimal como `float(x)` do Python (OverflowError -> G317).
pub fn para_decimal(v: &Valor) -> Res<f64> {
    match v {
        Valor::Dec(x) => Ok(*x),
        Valor::Int(i) => Ok(num::i64_para_decimal(*i)),
        Valor::Grande(g) => num::inteiro_para_decimal(g).ok_or_else(falha_estouro),
        _ => Err(crate::erros::Falha::Interna("para_decimal de não número".into())),
    }
}

fn big(v: &Valor) -> BigInt {
    v.como_bigint().unwrap()
}

pub fn op_add(a: &Valor, b: &Valor) -> Res<Valor> {
    match (a, b) {
        (Valor::Int(x), Valor::Int(y)) => Ok(match x.checked_add(*y) {
            Some(r) => Valor::Int(r),
            None => Valor::de_bigint(BigInt::from(*x) + BigInt::from(*y)),
        }),
        (Valor::Dec(x), Valor::Dec(y)) => sem_estouro(x + y, *x, *y),
        _ if a.eh_numero() && b.eh_numero() => {
            if a.eh_inteiro() && b.eh_inteiro() {
                return Ok(Valor::de_bigint(big(a) + big(b)));
            }
            let (x, y) = (para_decimal(a)?, para_decimal(b)?);
            sem_estouro(x + y, x, y)
        }
        (Valor::Texto(x), Valor::Texto(y)) => {
            Ok(Valor::Texto(Rc::new(Texto { s: Cadeia::juntar(&x.s, &y.s), n: x.n + y.n, hash: std::cell::Cell::new(0) })))
        }
        (Valor::Lista(x), Valor::Lista(y)) => {
            let mut v: crate::valores::Vetor = (**x.itens.borrow()).clone();
            v.extend_from(&y.itens.borrow());
            Ok(Valor::lista_de(v))
        }
        _ => Err(binop_error("+", a, b)),
    }
}

pub fn op_sub(a: &Valor, b: &Valor) -> Res<Valor> {
    match (a, b) {
        (Valor::Int(x), Valor::Int(y)) => Ok(match x.checked_sub(*y) {
            Some(r) => Valor::Int(r),
            None => Valor::de_bigint(BigInt::from(*x) - BigInt::from(*y)),
        }),
        (Valor::Dec(x), Valor::Dec(y)) => sem_estouro(x - y, *x, *y),
        _ if a.eh_numero() && b.eh_numero() => {
            if a.eh_inteiro() && b.eh_inteiro() {
                return Ok(Valor::de_bigint(big(a) - big(b)));
            }
            let (x, y) = (para_decimal(a)?, para_decimal(b)?);
            sem_estouro(x - y, x, y)
        }
        _ => Err(binop_error("-", a, b)),
    }
}

fn repetir_texto(t: &Texto, n: &Valor) -> Res<Valor> {
    let k = match n {
        Valor::Int(i) => (*i).max(0) as u64,
        // max(0, n) do Python com n maior que o maior índice: OverflowError
        Valor::Grande(g) if g.is_negative() => 0,
        Valor::Grande(_) => return Err(falha_estouro()),
        _ => 0,
    };
    if k == 0 || t.s.is_empty() {
        return Ok(Valor::texto(String::new()));
    }
    let total = (t.s.len() as u128) * (k as u128);
    if total > (1u128 << 34) {
        return Err(falha("G320", "Memória insuficiente para continuar a execução."));
    }
    Ok(Valor::Texto(Rc::new(Texto { s: t.s.repeat(k as usize).into(), n: t.n * k as usize, hash: std::cell::Cell::new(0) })))
}

pub fn op_mul(a: &Valor, b: &Valor) -> Res<Valor> {
    match (a, b) {
        (Valor::Int(x), Valor::Int(y)) => Ok(match x.checked_mul(*y) {
            Some(r) => Valor::Int(r),
            None => Valor::de_bigint(BigInt::from(*x) * BigInt::from(*y)),
        }),
        (Valor::Dec(x), Valor::Dec(y)) => sem_estouro(x * y, *x, *y),
        _ if a.eh_numero() && b.eh_numero() => {
            if a.eh_inteiro() && b.eh_inteiro() {
                return Ok(Valor::de_bigint(big(a) * big(b)));
            }
            let (x, y) = (para_decimal(a)?, para_decimal(b)?);
            sem_estouro(x * y, x, y)
        }
        (Valor::Texto(t), n) if n.eh_inteiro() => repetir_texto(t, n),
        (n, Valor::Texto(t)) if n.eh_inteiro() => repetir_texto(t, n),
        _ => Err(binop_error("*", a, b)),
    }
}

fn eh_zero(v: &Valor) -> bool {
    match v {
        Valor::Int(i) => *i == 0,
        Valor::Dec(x) => *x == 0.0,
        _ => false,
    }
}

pub fn op_div(a: &Valor, b: &Valor) -> Res<Valor> {
    if !(a.eh_numero() && b.eh_numero()) {
        return Err(binop_error("/", a, b));
    }
    if eh_zero(b) {
        return Err(division_by_zero());
    }
    if a.eh_inteiro() && b.eh_inteiro() {
        if let (Valor::Int(x), Valor::Int(y)) = (a, b) {
            if x.unsigned_abs() <= 1 << 53 && y.unsigned_abs() <= 1 << 53 {
                return Ok(Valor::Dec(*x as f64 / *y as f64));
            }
        }
        return match num::dividir_inteiros(&big(a), &big(b)) {
            Some(r) => Ok(Valor::Dec(r)),
            None => Err(falha_estouro()),
        };
    }
    let (x, y) = (para_decimal(a)?, para_decimal(b)?);
    sem_estouro(x / y, x, y)
}

pub fn op_idiv(a: &Valor, b: &Valor) -> Res<Valor> {
    if !(a.eh_numero() && b.eh_numero()) {
        return Err(binop_error("//", a, b));
    }
    if eh_zero(b) {
        return Err(division_by_zero());
    }
    match (a, b) {
        (Valor::Int(x), Valor::Int(y)) => Ok(match num::piso_div_i64(*x, *y) {
            Some(r) => Valor::Int(r),
            None => Valor::de_bigint(BigInt::from(*x).div_floor(&BigInt::from(*y))),
        }),
        _ if a.eh_inteiro() && b.eh_inteiro() => Ok(Valor::de_bigint(big(a).div_floor(&big(b)))),
        _ => {
            let (x, y) = (para_decimal(a)?, para_decimal(b)?);
            sem_estouro(num::piso_divisao_decimal(x, y), x, y)
        }
    }
}

pub fn op_mod(a: &Valor, b: &Valor) -> Res<Valor> {
    if !(a.eh_numero() && b.eh_numero()) {
        return Err(binop_error("%", a, b));
    }
    if eh_zero(b) {
        return Err(division_by_zero());
    }
    match (a, b) {
        (Valor::Int(x), Valor::Int(y)) => Ok(Valor::Int(num::resto_i64(*x, *y))),
        _ if a.eh_inteiro() && b.eh_inteiro() => Ok(Valor::de_bigint(big(a).mod_floor(&big(b)))),
        _ => {
            let (x, y) = (para_decimal(a)?, para_decimal(b)?);
            Ok(Valor::Dec(num::resto_decimal(x, y)))
        }
    }
}

/// a ^ n (n inteiro; a decimal, ou inteiro com n negativo) calculado de forma exata e
/// arredondado uma única vez.
fn potencia_inteira_exata(a: &Valor, n: &BigInt) -> Res<Valor> {
    if n.is_zero() {
        return Ok(Valor::Dec(1.0));
    }
    let e: i64;
    match a {
        Valor::Dec(x) => {
            let x = *x;
            if x.is_nan() || x.is_infinite() || x == 0.0 {
                let nf = n.to_f64().unwrap_or(f64::INFINITY);
                return Ok(Valor::Dec(x.powf(nf)));
            }
            if n.is_one() {
                return Ok(Valor::Dec(x));
            }
            if *n == BigInt::from(2) {
                return sem_estouro(x * x, x, x);
            }
            e = frexp_exp(x);
        }
        _ => {
            e = num::bits_magnitude(&big(a)) as i64;
        }
    }
    if *n == BigInt::from(-1) {
        return match a {
            Valor::Dec(x) => Ok(Valor::Dec(1.0 / x)),
            _ => match num::dividir_inteiros(&BigInt::one(), &big(a)) {
                Some(r) => Ok(Valor::Dec(r)),
                None => Err(falha_estouro()),
            },
        };
    }
    let nn = n.to_i64().unwrap_or(if n.is_negative() { i64::MIN / 4 } else { i64::MAX / 4 });
    let p1 = (e as i128 - 1) * nn as i128;
    let p2 = e as i128 * nn as i128;
    let (menor, maior) = if p1 <= p2 { (p1, p2) } else { (p2, p1) };
    if menor > 1025 {
        return Err(falha_estouro());
    }
    if maior < -1076 {
        let neg = match a {
            Valor::Dec(x) => *x < 0.0,
            _ => big(a).is_negative(),
        };
        return Ok(Valor::Dec(if neg && n.is_odd() { -0.0 } else { 0.0 }));
    }
    // Fração exata a = m / 2^d
    let (m, d) = match a {
        Valor::Dec(x) => num::decompor(*x),
        _ => (big(a), 0u64),
    };
    let k = nn.unsigned_abs();
    let mk = Pow::pow(&m, k);
    let dk = BigInt::one() << (d * k);
    let r = if nn > 0 { num::dividir_inteiros(&mk, &dk) } else { num::dividir_inteiros(&dk, &mk) };
    match r {
        Some(v) => Ok(Valor::Dec(v)),
        None => Err(falha_estouro()),
    }
}

/// Expoente de math.frexp: |x| = m * 2^e, com 0.5 <= m < 1.
pub fn frexp_exp(x: f64) -> i64 {
    if x == 0.0 || !x.is_finite() {
        return 0;
    }
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i64;
    if exp == 0 {
        // subnormal
        let m = bits & ((1u64 << 52) - 1);
        let lz = m.leading_zeros() as i64 - 11;
        return -1022 - lz;
    }
    exp - 1022
}

pub fn op_pow(a: &Valor, b: &Valor) -> Res<Valor> {
    if !(a.eh_numero() && b.eh_numero()) {
        return Err(binop_error("^", a, b));
    }
    if a.eh_inteiro() && b.eh_inteiro() {
        let bb = big(b);
        if !bb.is_negative() {
            let ab = big(a);
            let bits = num::bits_magnitude(&ab);
            if ab.abs() > BigInt::one() && bb.clone() * BigInt::from(bits) > BigInt::from(MAX_POW_BITS) {
                return Err(falha("G317", format!("O resultado de {} ^ {} seria grande demais para ser calculado.", ab, bb)));
            }
            if let (Valor::Int(x), Valor::Int(y)) = (a, b) {
                if *y <= u32::MAX as i64 {
                    if let Some(r) = x.checked_pow(*y as u32) {
                        return Ok(Valor::Int(r));
                    }
                }
            }
            match bb.to_u64() {
                Some(e) => return Ok(Valor::de_bigint(Pow::pow(&ab, e))),
                None => {
                    // expoente gigante: só chega aqui com base 0, 1 ou -1
                    let r = if ab.is_zero() {
                        BigInt::zero()
                    } else if ab.is_one() || bb.is_even() {
                        BigInt::one()
                    } else {
                        -BigInt::one()
                    };
                    return Ok(Valor::de_bigint(r));
                }
            }
        }
        if eh_zero(a) {
            return Err(falha("G303", "Zero elevado a um expoente negativo equivale a uma divisão por zero."));
        }
        return potencia_inteira_exata(a, &bb);
    }
    // a == 0 and b < 0
    let a_zero = match a {
        Valor::Int(i) => *i == 0,
        Valor::Dec(x) => *x == 0.0,
        _ => false,
    };
    let b_neg = match b {
        Valor::Int(i) => *i < 0,
        Valor::Grande(g) => g.is_negative(),
        Valor::Dec(x) => *x < 0.0,
        _ => false,
    };
    if a_zero && b_neg {
        return Err(falha("G303", "Zero elevado a um expoente negativo equivale a uma divisão por zero."));
    }
    let a_neg = match a {
        Valor::Int(i) => *i < 0,
        Valor::Grande(g) => g.is_negative(),
        Valor::Dec(x) => *x < 0.0,
        _ => false,
    };
    let bf = para_decimal(b)?;
    let b_inteiro = num::eh_inteiro_decimal(bf);
    if a_neg && !b_inteiro {
        let af = para_decimal(a)?;
        return Err(falha_s(
            "G302",
            format!("{} ^ {} não é um número real.", num::fmt_decimal(af), num::fmt_decimal(bf)),
            "A potência de um número negativo só existe para expoentes inteiros.",
        ));
    }
    if b_inteiro && bf.abs() <= 1024.0 {
        let af = para_decimal(a)?;
        let n = match b {
            Valor::Dec(x) => BigInt::from(*x as i64),
            _ => big(b),
        };
        return potencia_inteira_exata(&Valor::Dec(af), &n);
    }
    let (x, y) = (para_decimal(a)?, bf);
    if x.is_nan() || y.is_nan() || x.is_infinite() || y.is_infinite() || x == 0.0 {
        return Ok(Valor::Dec(x.powf(y)));
    }
    let magnitude = crate::exata::potencia(x.abs(), y)?;
    if magnitude == f64::INFINITY {
        return Err(falha_estouro());
    }
    if x < 0.0 {
        // y é inteiro aqui (base negativa com expoente fracionário já foi recusada)
        let yi = num::truncar(y);
        if yi.mod_floor(&BigInt::from(2)) == BigInt::one() {
            return Ok(Valor::Dec(-magnitude));
        }
    }
    Ok(Valor::Dec(magnitude))
}

pub fn op_neg(a: &Valor) -> Res<Valor> {
    match a {
        Valor::Int(i) => Ok(match i.checked_neg() {
            Some(r) => Valor::Int(r),
            None => Valor::de_bigint(-BigInt::from(*i)),
        }),
        Valor::Grande(g) => Ok(Valor::de_bigint(-(**g).clone())),
        Valor::Dec(x) => Ok(Valor::Dec(-x)),
        _ => Err(falha("G302", format!("Não é possível aplicar '-' a {}.", artigo_de(a)))),
    }
}

pub fn op_pos(a: &Valor) -> Res<Valor> {
    if a.eh_numero() {
        Ok(a.clone())
    } else {
        Err(falha("G302", format!("Não é possível aplicar '+' a {}.", artigo_de(a))))
    }
}

pub fn op_not(a: &Valor) -> Res<Valor> {
    match a {
        Valor::Bool(b) => Ok(Valor::Bool(!b)),
        _ => Err(falha_s(
            "G310",
            format!("O operador 'não' exige um booleano, mas recebeu {}.", artigo_de(a)),
            "Use uma comparação, por exemplo: não (x == 0)",
        )),
    }
}

fn cmp_error(op: &str, a: &Valor, b: &Valor) -> Falha {
    let (ta, tb) = (type_name(a), type_name(b));
    let tem_texto = ta == "texto" || tb == "texto";
    let tem_num = ta == "inteiro" || ta == "decimal" || tb == "inteiro" || tb == "decimal";
    let mut e = crate::erros::GaloErro::execucao(
        "G302",
        format!("Não é possível comparar {} com {} usando '{}'.", article(&ta), article(&tb), op),
    );
    if tem_texto && tem_num {
        e.suggestion = Some("Converta o texto para número antes de comparar: número(texto).".into());
    }
    Falha::Erro(Box::new(e))
}

/// Comparação numérica exata (None se algum for NaN).
pub fn comparar_numeros(a: &Valor, b: &Valor) -> Option<Ordering> {
    match (a, b) {
        (Valor::Int(x), Valor::Int(y)) => Some(x.cmp(y)),
        (Valor::Dec(x), Valor::Dec(y)) => x.partial_cmp(y),
        (Valor::Int(i), Valor::Dec(x)) => num::comparar_i64_decimal(*i, *x),
        (Valor::Dec(x), Valor::Int(i)) => num::comparar_i64_decimal(*i, *x).map(|o| o.reverse()),
        (Valor::Grande(g), Valor::Dec(x)) => num::comparar_inteiro_decimal(g, *x),
        (Valor::Dec(x), Valor::Grande(g)) => num::comparar_inteiro_decimal(g, *x).map(|o| o.reverse()),
        _ => Some(big(a).cmp(&big(b))),
    }
}

/// Compara dois valores comparáveis (números entre si, textos entre si).
/// Ok(None) quando algum é NaN.
pub fn comparar(op: &str, a: &Valor, b: &Valor) -> Res<Option<Ordering>> {
    if a.eh_numero() && b.eh_numero() {
        return Ok(comparar_numeros(a, b));
    }
    if let (Valor::Texto(x), Valor::Texto(y)) = (a, b) {
        return Ok(Some(x.s.cmp(&y.s)));
    }
    Err(cmp_error(op, a, b))
}

pub fn op_lt(a: &Valor, b: &Valor) -> Res<bool> {
    Ok(comparar("<", a, b)? == Some(Ordering::Less))
}
pub fn op_le(a: &Valor, b: &Valor) -> Res<bool> {
    Ok(matches!(comparar("<=", a, b)?, Some(Ordering::Less | Ordering::Equal)))
}
pub fn op_gt(a: &Valor, b: &Valor) -> Res<bool> {
    Ok(comparar(">", a, b)? == Some(Ordering::Greater))
}
pub fn op_ge(a: &Valor, b: &Valor) -> Res<bool> {
    Ok(matches!(comparar(">=", a, b)?, Some(Ordering::Greater | Ordering::Equal)))
}

pub fn op_in(a: &Valor, b: &Valor) -> Res<bool> {
    match b {
        Valor::Lista(l) => {
            let itens = l.itens.borrow().to_vec();
            for x in &itens {
                if equals(a, x)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Valor::Texto(t) => match a {
            Valor::Texto(x) => Ok(t.s.contains(x.s.as_str())),
            _ => Err(falha(
                "G302",
                format!(
                    "Para procurar dentro de um texto com 'em', o valor procurado deve ser um texto, mas é {}.",
                    artigo_de(a)
                ),
            )),
        },
        Valor::Mapa(m) => Ok(m.m.borrow().contem(a)),
        _ => Err(falha(
            "G302",
            format!("O operador 'em' precisa de uma lista, um texto ou um mapa à direita, mas recebeu {}.", artigo_de(b)),
        )),
    }
}

pub fn require_bool(v: &Valor, contexto: &str) -> Res<bool> {
    match v {
        Valor::Bool(b) => Ok(*b),
        _ => Err(falha_s(
            "G310",
            format!("{} precisa ser um booleano (verdadeiro ou falso), mas é {}.", contexto, artigo_de(v)),
            "Use uma comparação, por exemplo: se x > 0 então   ou   se tamanho(lista) > 0 então",
        )),
    }
}

// ---------------------------------------------------------------- acesso por posição

/// Converte a posição GALO (1..n ou -n..-1) em índice 0-based, com as mensagens de erro.
pub fn position(n: usize, idx: &Valor, kind: &str, writing: bool) -> Res<usize> {
    let (onde, sujeito, nome) = if kind == "lista" {
        ("em uma lista", "a lista", "elemento")
    } else {
        ("em um texto", "o texto", "caractere")
    };
    let i: BigInt = match idx {
        Valor::Int(i) => {
            let i = *i;
            if i > 0 && (i as u64) <= n as u64 {
                return Ok((i - 1) as usize);
            }
            if i < 0 && i.unsigned_abs() <= n as u64 {
                return Ok((n as i64 + i) as usize);
            }
            BigInt::from(i)
        }
        Valor::Grande(g) => (**g).clone(),
        _ => {
            return Err(falha("G302", format!("A posição {} deve ser um inteiro, mas é {}.", onde, artigo_de(idx))));
        }
    };
    if i.is_zero() {
        return Err(falha_s(
            "G304",
            "A posição 0 não existe: em GALO, a primeira posição é 1.",
            "Use [1] para o primeiro elemento e [-1] para o último.",
        ));
    }
    let tamanho = format!("{} {}{}", n, nome, if n != 1 { "s" } else { "" });
    let sugestao = if n == 0 {
        let mut s = format!("{} está vazi{}.", crate::nomes::primeira_maiuscula(sujeito), &sujeito[..1]);
        if writing {
            s.push_str(" Para incluir elementos use adicionar(lista, valor).");
        }
        s
    } else {
        let mut s = format!("As posições válidas vão de 1 a {} (ou de -1 a -{}, contando do fim).", n, n);
        if writing && i == BigInt::from(n) + 1 {
            s.push_str(" Para incluir um novo elemento no final, use adicionar(lista, valor).");
        }
        s
    };
    Err(falha_s("G304", format!("A posição {} está fora dos limites ({} tem {}).", i, sujeito, tamanho), sugestao))
}

pub fn index_get(obj: &Valor, idx: &Valor) -> Res<Valor> {
    match obj {
        Valor::Lista(l) => {
            let itens = l.itens.borrow();
            let i = position(itens.len(), idx, "lista", false)?;
            Ok(itens.get(i).unwrap_or(Valor::Nulo))
        }
        Valor::Texto(t) => {
            let i = position(t.n, idx, "texto", false)?;
            Ok(Valor::caractere(t.char_em(i)))
        }
        Valor::Mapa(m) => {
            validar_chave(idx)?;
            match m.m.borrow().obter_ref(idx) {
                Some(v) => Ok(v.clone()),
                None => Err(falha_s(
                    "G305",
                    format!("A chave {} não existe no mapa.", repr_value(idx)?),
                    "Verifique antes com 'se chave em mapa então' ou use obter(mapa, chave, valor_padrão).",
                )),
            }
        }
        _ => Err(falha_s(
            "G302",
            format!("Não é possível acessar posições de {}.", artigo_de(obj)),
            "O acesso com [ ] funciona em listas, textos e mapas.",
        )),
    }
}

pub fn index_set(obj: &Valor, idx: &Valor, valor: Valor) -> Res<()> {
    match obj {
        Valor::Lista(l) => {
            let n = l.itens.borrow().len();
            let i = position(n, idx, "lista", true)?;
            l.recebe(&valor);
            let antigo = l.itens.borrow_mut().trocar(i, valor);
            drop(antigo);
            Ok(())
        }
        Valor::Mapa(m) => m.por(idx.clone(), valor),
        Valor::Texto(_) => Err(falha_s(
            "G302",
            "Textos não podem ser alterados por posição.",
            "Crie um novo texto, por exemplo com substituir(...) ou fatia(...).",
        )),
        _ => Err(falha("G302", format!("Não é possível alterar posições de {}.", artigo_de(obj)))),
    }
}

// ---------------------------------------------------------------- iteração

pub fn make_iter(v: &Valor, dois: bool) -> Res<Valor> {
    let it = match v {
        Valor::Lista(l) => {
            let itens = match l.itens.try_borrow_mut() {
                Ok(mut i) => i.instantaneo(),
                // emprestada em outro lugar (não deveria acontecer): copia, como antes
                Err(_) => Rc::new((**l.itens.borrow()).clone()),
            };
            if dois {
                Iterador::ListaPares { itens, pos: 0 }
            } else {
                Iterador::Lista { itens, pos: 0 }
            }
        }
        Valor::Texto(t) => {
            let chars: Vec<Valor> = t.s.chars().map(Valor::caractere).collect();
            if dois {
                Iterador::Pares {
                    itens: chars.into_iter().enumerate().map(|(i, x)| (Valor::Int(i as i64 + 1), x)).collect(),
                    pos: 0,
                }
            } else {
                Iterador::Itens { itens: chars, pos: 0 }
            }
        }
        Valor::Mapa(m) => {
            if dois {
                Iterador::Pares { itens: m.m.borrow().itens(), pos: 0 }
            } else {
                Iterador::Itens { itens: m.m.borrow().chaves(), pos: 0 }
            }
        }
        _ => {
            let sugestao = if v.eh_inteiro() {
                "Para repetir um número de vezes, use 'repita n vezes' ou 'para i de 1 até n faça'."
            } else {
                "O 'para cada' percorre listas, textos e mapas."
            };
            return Err(falha_s("G314", format!("Não é possível percorrer {} com 'para cada'.", artigo_de(v)), sugestao));
        }
    };
    Ok(Valor::Iter(Box::new(it)))
}

pub fn make_range(a: &Valor, b: &Valor, step: Option<&Valor>) -> Res<Valor> {
    if !a.eh_numero() {
        return Err(falha("G302", format!("O valor inicial do 'para' deve ser um número, mas é {}.", artigo_de(a))));
    }
    if !b.eh_numero() {
        return Err(falha("G302", format!("O valor final do 'para' deve ser um número, mas é {}.", artigo_de(b))));
    }
    let passo = match step {
        None => {
            if op_le(a, b)? {
                Valor::Int(1)
            } else {
                Valor::Int(-1)
            }
        }
        Some(s) => {
            if !s.eh_numero() {
                return Err(falha("G302", format!("O passo do 'para' deve ser um número, mas é {}.", artigo_de(s))));
            }
            if eh_zero(s) || matches!(s, Valor::Dec(x) if *x == 0.0) {
                return Err(falha("G316", "O passo do 'para' não pode ser zero: o laço nunca terminaria."));
            }
            s.clone()
        }
    };
    let it = if a.eh_inteiro() && b.eh_inteiro() && passo.eh_inteiro() {
        match (a, b, &passo) {
            (Valor::Int(x), Valor::Int(y), Valor::Int(p)) => Iterador::Faixa { atual: *x, fim: *y, passo: *p, acabou: false },
            _ => Iterador::FaixaGrande { atual: big(a), fim: big(b), passo: big(&passo) },
        }
    } else {
        // _float_range do Python: x = a + k * passo (com a aritmética da GALO)
        let tolerancia = para_decimal(&passo)?.abs() * 1e-9;
        return Ok(Valor::Iter(Box::new(Iterador::Geral { a: a.clone(), b: b.clone(), passo, k: 0, tolerancia })));
    };
    Ok(Valor::Iter(Box::new(it)))
}

pub fn make_repeat(n: &Valor) -> Res<Valor> {
    let fim = match n {
        Valor::Int(i) => (*i).max(0),
        Valor::Grande(g) => {
            if g.is_negative() {
                0
            } else {
                i64::MAX
            }
        }
        _ => {
            return Err(falha("G302", format!("A quantidade do 'repita' deve ser um inteiro, mas é {}.", artigo_de(n))));
        }
    };
    Ok(Valor::Iter(Box::new(Iterador::Faixa { atual: 0, fim: fim - 1, passo: 1, acabou: fim == 0 })))
}

pub enum Proximo {
    Um(Valor),
    Dois(Valor, Valor),
    Fim,
}

pub fn proximo(it: &mut Iterador) -> Res<Proximo> {
    Ok(match it {
        Iterador::Faixa { atual, fim, passo, acabou } => {
            if *acabou {
                return Ok(Proximo::Fim);
            }
            let ok = if *passo > 0 { *atual <= *fim } else { *atual >= *fim };
            if !ok {
                *acabou = true;
                return Ok(Proximo::Fim);
            }
            let v = *atual;
            match atual.checked_add(*passo) {
                Some(n) => *atual = n,
                None => *acabou = true,
            }
            Proximo::Um(Valor::Int(v))
        }
        Iterador::FaixaGrande { atual, fim, passo } => {
            let ok = if passo.is_positive() { *atual <= *fim } else { *atual >= *fim };
            if !ok {
                return Ok(Proximo::Fim);
            }
            let v = atual.clone();
            *atual += &*passo;
            Proximo::Um(Valor::de_bigint(v))
        }
        Iterador::Geral { a, b, passo, k, tolerancia } => {
            let x = op_add(a, &op_mul(&Valor::Int(*k), passo)?)?;
            let pos = matches!(comparar_numeros(passo, &Valor::Int(0)), Some(Ordering::Greater));
            let limite = if pos {
                op_add(b, &Valor::Dec(*tolerancia))?
            } else {
                op_sub(b, &Valor::Dec(*tolerancia))?
            };
            let fora = if pos {
                comparar_numeros(&x, &limite) == Some(Ordering::Greater)
            } else {
                comparar_numeros(&x, &limite) == Some(Ordering::Less)
            };
            if fora {
                return Ok(Proximo::Fim);
            }
            *k += 1;
            Proximo::Um(x)
        }
        Iterador::Itens { itens, pos } => {
            if *pos >= itens.len() {
                return Ok(Proximo::Fim);
            }
            let v = std::mem::replace(&mut itens[*pos], Valor::Nulo);
            *pos += 1;
            Proximo::Um(v)
        }
        Iterador::Lista { itens, pos } => match itens.get(*pos) {
            Some(v) => {
                *pos += 1;
                Proximo::Um(v.clone())
            }
            None => Proximo::Fim,
        },
        Iterador::ListaPares { itens, pos } => match itens.get(*pos) {
            Some(v) => {
                *pos += 1;
                Proximo::Dois(Valor::Int(*pos as i64), v.clone())
            }
            None => Proximo::Fim,
        },
        Iterador::Pares { itens, pos } => {
            if *pos >= itens.len() {
                return Ok(Proximo::Fim);
            }
            let (a, b) = std::mem::replace(&mut itens[*pos], (Valor::Nulo, Valor::Nulo));
            *pos += 1;
            Proximo::Dois(a, b)
        }
    })
}
