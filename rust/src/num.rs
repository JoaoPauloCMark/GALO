//! Aritmética exata com a semântica do Python: inteiros de precisão arbitrária, conversões
//! corretamente arredondadas entre inteiros e decimais, divisão inteira e resto com piso, e a
//! forma de exibição dos decimais (`repr` do Python).

use num_bigint::{BigInt, Sign};
use num_integer::Integer;
use num_traits::{One, Signed, ToPrimitive, Zero};
use std::cmp::Ordering;

/// Multiplica por 2^k sem passar por valores intermediários fora da faixa.
pub fn ldexp(mut x: f64, mut k: i64) -> f64 {
    while k > 1023 {
        x *= f64::from_bits(((1023 + 1023) as u64) << 52);
        k -= 1023;
    }
    while k < -1022 {
        x *= f64::from_bits(1u64 << 52); // 2^-1022
        k += 1022;
    }
    x * f64::from_bits(((k + 1023) as u64) << 52)
}

/// a / b (b != 0) arredondado corretamente (metade para o par), como a divisão de inteiros do
/// Python. `None` se o resultado for grande demais para um decimal.
pub fn dividir_inteiros(a: &BigInt, b: &BigInt) -> Option<f64> {
    let negativo = (a.sign() == Sign::Minus) != (b.sign() == Sign::Minus);
    let a = a.magnitude();
    let b = b.magnitude();
    if a.is_zero() {
        return Some(if negativo { -0.0 } else { 0.0 });
    }
    let na = a.bits() as i64;
    let nb = b.bits() as i64;
    let e = na - nb;
    let s = 55 - e; // quociente com 55 ou 56 bits
    let (num, den) = if s >= 0 { (a << (s as u64), b.clone()) } else { (a.clone(), b << ((-s) as u64)) };
    let (quot, resto) = num.div_rem(&den);
    let sticky = !resto.is_zero();
    let qbits = quot.bits() as i64;
    let expoente = qbits - 1 - s; // 2^E <= valor < 2^(E+1)
    if expoente > 1023 {
        return None;
    }
    let manter = if expoente >= -1022 { 53 } else { 53 - (-1022 - expoente) };
    let soltar = qbits - manter;
    let (mut mant, fator) = if soltar <= 0 {
        (quot.to_u64().unwrap(), -s)
    } else if manter <= 0 {
        // Menor que metade do menor subnormal (ou exatamente perto dele).
        // valor < 2^-1075 * 2 ... decide entre 0 e o menor subnormal.
        let limite_exp = -1075i64; // metade do menor subnormal = 2^-1075
        // valor = quot * 2^-s; compara com 2^-1075
        let cmp = if expoente < limite_exp {
            Ordering::Less
        } else if expoente > limite_exp {
            Ordering::Greater
        } else {
            // expoente == -1075: valor em [2^-1075, 2^-1074)
            let potencia = num_bigint::BigUint::one() << ((qbits - 1) as u64);
            if quot > potencia || sticky {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        };
        let m = match cmp {
            Ordering::Greater => 1u64,
            _ => 0u64, // empate em 2^-1075 arredonda para o par (zero)
        };
        let v = ldexp(m as f64, -1074);
        return Some(if negativo { -v } else { v });
    } else {
        let sol = soltar as u64;
        let mant = (&quot >> sol).to_u64().unwrap();
        let mascara = (num_bigint::BigUint::one() << sol) - 1u32;
        let resto_bits = &quot & &mascara;
        let metade = num_bigint::BigUint::one() << (sol - 1);
        let subir = match resto_bits.cmp(&metade) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => sticky || (mant & 1 == 1),
        };
        (mant + subir as u64, soltar - s)
    };
    if mant == 0 {
        return Some(if negativo { -0.0 } else { 0.0 });
    }
    // Arredondar pode ter levado a 2^manter: confere o estouro.
    let bits = 64 - mant.leading_zeros() as i64;
    if bits - 1 + fator > 1023 {
        return None;
    }
    if mant >= 1u64 << 53 {
        // normaliza para caber exatamente em 53 bits (só pode ser 2^53)
        mant >>= 1;
        let v = ldexp(mant as f64, fator + 1);
        return Some(if negativo { -v } else { v });
    }
    let v = ldexp(mant as f64, fator);
    Some(if negativo { -v } else { v })
}

/// Conversão inteiro -> decimal do Python (metade para o par); `None` se estourar.
pub fn inteiro_para_decimal(n: &BigInt) -> Option<f64> {
    if let Some(i) = n.to_i64() {
        if i.unsigned_abs() <= (1u64 << 53) {
            return Some(i as f64);
        }
    }
    dividir_inteiros(n, &BigInt::one())
}

pub fn i64_para_decimal(i: i64) -> f64 {
    if i.unsigned_abs() <= (1u64 << 53) {
        i as f64
    } else {
        dividir_inteiros(&BigInt::from(i), &BigInt::one()).unwrap()
    }
}

/// Valor exato de um decimal finito como fração m / 2^d (m com sinal, d >= 0).
pub fn decompor(x: f64) -> (BigInt, u64) {
    let bits = x.to_bits();
    let negativo = bits >> 63 == 1;
    let exp = ((bits >> 52) & 0x7ff) as i64;
    let frac = bits & ((1u64 << 52) - 1);
    let (mut m, mut e) = if exp == 0 { (frac, -1074i64) } else { (frac | (1u64 << 52), exp - 1075) };
    if m == 0 {
        return (BigInt::zero(), 0);
    }
    while m & 1 == 0 && e < 0 {
        m >>= 1;
        e += 1;
    }
    let mut num = BigInt::from(m);
    if negativo {
        num = -num;
    }
    if e >= 0 {
        (num << (e as u64), 0)
    } else {
        (num, (-e) as u64)
    }
}

/// Parte inteira (truncada) de um decimal finito, exata.
pub fn truncar(x: f64) -> BigInt {
    let t = x.trunc();
    if t.abs() < 9.0e15 {
        return BigInt::from(t as i64);
    }
    let (m, d) = decompor(t);
    if d == 0 {
        m
    } else {
        // t é inteiro, então d deveria ser 0; por segurança divide com truncamento.
        m / (BigInt::one() << d)
    }
}

/// Compara um inteiro com um decimal exatamente (como o Python). `None` se x for NaN.
pub fn comparar_inteiro_decimal(a: &BigInt, x: f64) -> Option<Ordering> {
    if x.is_nan() {
        return None;
    }
    if x.is_infinite() {
        return Some(if x > 0.0 { Ordering::Less } else { Ordering::Greater });
    }
    let piso = x.floor();
    let fi = truncar(piso);
    match a.cmp(&fi) {
        Ordering::Equal => {
            if x - piso > 0.0 {
                Some(Ordering::Less)
            } else {
                Some(Ordering::Equal)
            }
        }
        o => Some(o),
    }
}

pub fn comparar_i64_decimal(a: i64, x: f64) -> Option<Ordering> {
    if a.unsigned_abs() <= (1u64 << 53) {
        return (a as f64).partial_cmp(&x);
    }
    comparar_inteiro_decimal(&BigInt::from(a), x)
}

/// `repr` de um decimal no Python (sem os casos NaN/infinito).
pub fn repr_decimal(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let e = format!("{:e}", x);
    let (negativo, resto) = if let Some(r) = e.strip_prefix('-') { (true, r) } else { (false, e.as_str()) };
    let (mant, exp) = resto.split_once('e').unwrap();
    let exp: i64 = exp.parse().unwrap();
    let digitos: String = mant.chars().filter(|c| *c != '.').collect();
    let n = digitos.len() as i64;
    let decpt = exp + 1;
    let mut out = String::new();
    if negativo {
        out.push('-');
    }
    if decpt <= -4 || decpt > 16 {
        out.push_str(&digitos[..1]);
        if n > 1 {
            out.push('.');
            out.push_str(&digitos[1..]);
        }
        let ex = decpt - 1;
        out.push('e');
        out.push(if ex < 0 { '-' } else { '+' });
        let a = ex.abs();
        if a < 10 {
            out.push('0');
        }
        out.push_str(&a.to_string());
    } else if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digitos);
    } else if decpt >= n {
        out.push_str(&digitos);
        for _ in 0..(decpt - n) {
            out.push('0');
        }
        out.push_str(".0");
    } else {
        out.push_str(&digitos[..decpt as usize]);
        out.push('.');
        out.push_str(&digitos[decpt as usize..]);
    }
    out
}

/// Forma de exibição dos decimais na GALO.
pub fn fmt_decimal(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == f64::INFINITY {
        return "infinito".into();
    }
    if x == f64::NEG_INFINITY {
        return "-infinito".into();
    }
    repr_decimal(x)
}

/// `a // b` para decimais, exatamente como o Python (b != 0).
pub fn piso_divisao_decimal(vx: f64, wx: f64) -> f64 {
    let mut m = vx % wx;
    let mut div = (vx - m) / wx;
    if m != 0.0 {
        if (wx < 0.0) != (m < 0.0) {
            m += wx;
            div -= 1.0;
        }
    }
    let _ = m;
    if div != 0.0 {
        let mut piso = div.floor();
        if div - piso > 0.5 {
            piso += 1.0;
        }
        piso
    } else {
        (0.0f64).copysign(vx / wx)
    }
}

/// `a % b` para decimais, exatamente como o Python (b != 0).
pub fn resto_decimal(vx: f64, wx: f64) -> f64 {
    let mut m = vx % wx;
    if m != 0.0 {
        if (wx < 0.0) != (m < 0.0) {
            m += wx;
        }
    } else {
        m = (0.0f64).copysign(wx);
    }
    m
}

/// Divisão inteira com piso (b != 0).
pub fn piso_div_i64(a: i64, b: i64) -> Option<i64> {
    if a == i64::MIN && b == -1 {
        return None;
    }
    Some(num_integer::Integer::div_floor(&a, &b))
}

pub fn resto_i64(a: i64, b: i64) -> i64 {
    if b == -1 {
        return 0;
    }
    a.mod_floor(&b)
}

pub fn bits_magnitude(n: &BigInt) -> u64 {
    n.magnitude().bits()
}

pub fn eh_inteiro_decimal(x: f64) -> bool {
    x.is_finite() && x == x.trunc()
}

pub fn abs_big(n: &BigInt) -> BigInt {
    n.abs()
}
