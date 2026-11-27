//! Funções matemáticas com arredondamento correto e resultado idêntico em qualquer plataforma.
//!
//! seno, cosseno, tangente, logaritmo e potência com expoente não inteiro são calculados com
//! inteiros de precisão arbitrária (ponto fixo binário). Cada cálculo produz um intervalo que
//! contém o valor exato; se as duas pontas arredondam para o mesmo decimal, esse é o resultado.
//! Se não, o cálculo é refeito com o dobro da precisão (estratégia de Ziv). Os passos são os
//! mesmos da implementação de referência em Python e da VM do navegador.

use crate::erros::{falha_estouro, Res};
use crate::num;
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{One, Pow, Signed, ToPrimitive, Zero};
use std::cell::RefCell;
use std::collections::HashMap;

const PRECISOES: [u64; 7] = [96, 192, 384, 768, 1536, 3072, 6144];

thread_local! {
    static CACHE_PI: RefCell<HashMap<u64, BigInt>> = RefCell::new(HashMap::new());
    static CACHE_LN2: RefCell<HashMap<u64, BigInt>> = RefCell::new(HashMap::new());
}

fn b(i: i64) -> BigInt {
    BigInt::from(i)
}

fn um_shl(p: u64) -> BigInt {
    BigInt::one() << p
}

fn bit_length(x: &BigInt) -> i64 {
    x.magnitude().bits() as i64
}

/// atan(1/n) · 2^p.
fn atan_inverso(n: i64, p: u64) -> BigInt {
    let mut x = um_shl(p).div_floor(&b(n));
    let n2 = b(n * n);
    let mut total = BigInt::zero();
    let mut k = 1i64;
    let mut positivo = true;
    while !x.is_zero() {
        let t = x.div_floor(&b(k));
        if positivo {
            total += t;
        } else {
            total -= t;
        }
        x = x.div_floor(&n2);
        k += 2;
        positivo = !positivo;
    }
    total
}

/// atanh(1/n) · 2^p.
fn atanh_inverso(n: i64, p: u64) -> BigInt {
    let mut x = um_shl(p).div_floor(&b(n));
    let n2 = b(n * n);
    let mut total = BigInt::zero();
    let mut k = 1i64;
    while !x.is_zero() {
        total += x.div_floor(&b(k));
        x = x.div_floor(&n2);
        k += 2;
    }
    total
}

/// π · 2^p.
pub fn pi_fixo(p: u64) -> BigInt {
    if let Some(v) = CACHE_PI.with(|c| c.borrow().get(&p).cloned()) {
        return v;
    }
    let g = p + 24;
    let v: BigInt = (b(16) * atan_inverso(5, g) - b(4) * atan_inverso(239, g)) >> 24u32;
    CACHE_PI.with(|c| c.borrow_mut().insert(p, v.clone()));
    v
}

/// ln 2 · 2^p.
pub fn ln2_fixo(p: u64) -> BigInt {
    if let Some(v) = CACHE_LN2.with(|c| c.borrow().get(&p).cloned()) {
        return v;
    }
    let g = p + 24;
    let v: BigInt = (b(2) * atanh_inverso(3, g)) >> 24u32;
    CACHE_LN2.with(|c| c.borrow_mut().insert(p, v.clone()));
    v
}

/// num / den (den > 0) arredondado corretamente; ±infinito se for grande demais.
fn racional(numr: &BigInt, den: &BigInt) -> f64 {
    if numr.is_zero() {
        return 0.0;
    }
    if numr.is_negative() {
        match num::dividir_inteiros(&(-numr), den) {
            Some(v) => -v,
            None => f64::NEG_INFINITY,
        }
    } else {
        match num::dividir_inteiros(numr, den) {
            Some(v) => v,
            None => f64::INFINITY,
        }
    }
}

/// Se todos os extremos do intervalo arredondam para o mesmo decimal, devolve-o.
fn unico(candidatos: &[(BigInt, BigInt)]) -> Option<f64> {
    let mut primeiro: Option<f64> = None;
    for (n, d) in candidatos {
        let v = racional(n, d);
        match primeiro {
            None => primeiro = Some(v),
            Some(p) => {
                if p != v {
                    return None;
                }
            }
        }
    }
    primeiro
}

/// Valores distintos (com a igualdade dos decimais), em ordem crescente.
fn distintos_ordenados(candidatos: &[(BigInt, BigInt)]) -> Vec<f64> {
    let mut vs: Vec<f64> = Vec::new();
    for (n, d) in candidatos {
        let v = racional(n, d);
        if !vs.iter().any(|x| *x == v) {
            vs.push(v);
        }
    }
    vs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    vs
}

/// |x| = m / 2^d.
fn decompor(x: f64) -> (BigInt, u64) {
    let (m, d) = num::decompor(x.abs());
    (m, d)
}

fn seno_cosseno_reduzidos(r: &BigInt, p: u64) -> (BigInt, BigInt, i64) {
    let r2: BigInt = (r * r) >> p;
    let mut termos = 0i64;
    let mut s = BigInt::zero();
    let mut termo = r.clone();
    let mut n = 1i64;
    let mut positivo = true;
    while !termo.is_zero() {
        if positivo {
            s += &termo;
        } else {
            s -= &termo;
        }
        termo = ((&termo * &r2) >> p).div_floor(&b((n + 1) * (n + 2)));
        n += 2;
        positivo = !positivo;
        termos += 1;
    }
    let mut c = BigInt::zero();
    let mut termo = um_shl(p);
    let mut n = 0i64;
    let mut positivo = true;
    while !termo.is_zero() {
        if positivo {
            c += &termo;
        } else {
            c -= &termo;
        }
        termo = ((&termo * &r2) >> p).div_floor(&b((n + 1) * (n + 2)));
        n += 2;
        positivo = !positivo;
        termos += 1;
    }
    (s, c, termos)
}

/// (sen|x|·2^p, cos|x|·2^p, erro) para x finito e diferente de zero.
fn trigonometricas(x: f64, p: u64) -> (BigInt, BigInt, BigInt) {
    let (m, d) = decompor(x);
    let q = p as i64 + (bit_length(&m) - d as i64).max(0) + 16;
    let q = q as u64;
    let xq: BigInt = if q >= d { (&m << q) >> d } else { &m >> (d - q) };
    let meio_pi: BigInt = pi_fixo(q) >> 1u32;
    let k = (b(2) * &xq + &meio_pi).div_floor(&(b(2) * &meio_pi));
    let resto = &xq - &k * &meio_pi;
    let negativo = resto.is_negative();
    let r: BigInt = resto.abs() >> (q - p);
    let erro_r: BigInt = ((b(3) * &k + b(4)) >> (q - p)) + b(2);
    let (mut s, c, termos) = seno_cosseno_reduzidos(&r, p);
    if negativo {
        s = -s;
    }
    let quadrante = k.mod_floor(&b(4)).to_i64().unwrap();
    let (seno, cosseno) = match quadrante {
        0 => (s.clone(), c.clone()),
        1 => (c.clone(), -s.clone()),
        2 => (-s.clone(), -c.clone()),
        _ => (-c.clone(), s.clone()),
    };
    (seno, cosseno, erro_r + b(3 * termos + 8))
}

pub fn seno(x: f64) -> f64 {
    if x == 0.0 {
        return x;
    }
    let mut ultimo = (BigInt::zero(), 0u64);
    for &p in PRECISOES.iter() {
        let (mut s, _, e) = trigonometricas(x, p);
        if x < 0.0 {
            s = -s;
        }
        let den = um_shl(p);
        if let Some(v) = unico(&[(&s - &e, den.clone()), (&s + &e, den.clone())]) {
            return v;
        }
        ultimo = (s, p);
    }
    racional(&ultimo.0, &um_shl(ultimo.1))
}

pub fn cosseno(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let mut ultimo = (BigInt::zero(), 0u64);
    for &p in PRECISOES.iter() {
        let (_, c, e) = trigonometricas(x, p);
        let den = um_shl(p);
        if let Some(v) = unico(&[(&c - &e, den.clone()), (&c + &e, den.clone())]) {
            return v;
        }
        ultimo = (c, p);
    }
    racional(&ultimo.0, &um_shl(ultimo.1))
}

pub fn tangente(x: f64) -> f64 {
    if x == 0.0 {
        return x;
    }
    let mut ultimo = (BigInt::zero(), BigInt::one());
    for &p in PRECISOES.iter() {
        let (mut s, c, e) = trigonometricas(x, p);
        if x < 0.0 {
            s = -s;
        }
        ultimo = (s.clone(), c.clone());
        if c.abs() <= e {
            continue;
        }
        let mut cand = Vec::new();
        for sn in [&s - &e, &s + &e] {
            for cd in [&c - &e, &c + &e] {
                if cd.is_negative() {
                    cand.push((-sn.clone(), -cd));
                } else {
                    cand.push((sn.clone(), cd));
                }
            }
        }
        if let Some(v) = unico(&cand) {
            return v;
        }
    }
    let (s, c) = ultimo;
    if c.is_positive() {
        racional(&s, &c)
    } else {
        racional(&-s, &-c)
    }
}

/// (ln x · 2^p, erro) para x > 0 finito.
fn ln_fixo(x: f64, p: u64) -> (BigInt, BigInt) {
    let (m, d) = decompor(x);
    let mut k = bit_length(&m) - 1 - d as i64;
    let mut numr = m.clone();
    let mut den = um_shl(d);
    if k >= 0 {
        den <<= k as u64;
    } else {
        numr <<= (-k) as u64;
    }
    if &numr * &numr >= b(2) * &den * &den {
        k += 1;
        den <<= 1u32;
    }
    let negativo = numr < den;
    let t = ((&numr - &den).abs() << p).div_floor(&(&numr + &den));
    let t2: BigInt = (&t * &t) >> p;
    let mut soma = BigInt::zero();
    let mut termo = t.clone();
    let mut j = 1i64;
    let mut termos = 0i64;
    while !termo.is_zero() {
        soma += termo.div_floor(&b(j));
        termo = (&termo * &t2) >> p;
        j += 2;
        termos += 1;
    }
    let ln_f = if negativo { b(-2) * &soma } else { b(2) * &soma };
    let ln2 = ln2_fixo(p);
    let valor = if k >= 0 { b(k) * &ln2 + &ln_f } else { &ln_f - b(-k) * &ln2 };
    (valor, b(2 * termos + 2 * k.abs() + 8))
}

pub fn logaritmo(x: f64) -> f64 {
    if x == 1.0 {
        return 0.0;
    }
    let mut ultimo = (BigInt::zero(), 0u64);
    for &p in PRECISOES.iter() {
        let (v, e) = ln_fixo(x, p);
        let den = um_shl(p);
        if let Some(r) = unico(&[(&v - &e, den.clone()), (&v + &e, den.clone())]) {
            return r;
        }
        ultimo = (v, p);
    }
    racional(&ultimo.0, &um_shl(ultimo.1))
}

/// Fração exata (numerador, denominador > 0) de um decimal finito.
fn fracao(x: f64) -> (BigInt, BigInt) {
    let (m, d) = num::decompor(x);
    // reduz: decompor já devolve m ímpar quando d > 0
    (m, um_shl(d))
}

/// (n/d) ^ e exato; None se 0 ^ negativo.
fn potencia_fracao(n: &BigInt, d: &BigInt, e: i64) -> Option<(BigInt, BigInt)> {
    let k = e.unsigned_abs();
    if e >= 0 {
        Some((Pow::pow(n, k), Pow::pow(d, k)))
    } else {
        if n.is_zero() {
            return None;
        }
        let (mut a, mut c) = (Pow::pow(d, k), Pow::pow(n, k));
        if c.is_negative() {
            a = -a;
            c = -c;
        }
        Some((a, c))
    }
}

fn fracoes_iguais(a: &(BigInt, BigInt), b: &(BigInt, BigInt)) -> bool {
    &a.0 * &b.1 == &b.0 * &a.1
}

/// v = p / 2^q com q pequeno? Devolve (p, q).
fn diadico(v: f64, limite_q: i64) -> Option<(BigInt, i64)> {
    let (n, d) = num::decompor(v);
    let q = d as i64;
    if q <= limite_q && n.abs() < b(4096) {
        Some((n, q))
    } else {
        None
    }
}

/// ln(x) / ln(b) arredondado corretamente (log de 1000 na base 10 é exatamente 3.0).
pub fn logaritmo_base(x: f64, base: f64) -> f64 {
    if x == 1.0 {
        return 0.0;
    }
    let mut ultimo = (BigInt::zero(), BigInt::one());
    for &p in PRECISOES.iter() {
        let (vx, ex) = ln_fixo(x, p);
        let (vb, eb) = ln_fixo(base, p);
        ultimo = (vx.clone(), vb.clone());
        if vb.abs() <= eb {
            continue;
        }
        let mut cand = Vec::new();
        for a in [&vx - &ex, &vx + &ex] {
            for c in [&vb - &eb, &vb + &eb] {
                if c.is_negative() {
                    cand.push((-a.clone(), -c));
                } else {
                    cand.push((a.clone(), c));
                }
            }
        }
        if let Some(r) = unico(&cand) {
            return r;
        }
        if p >= 192 {
            let fx = fracao(x);
            let fb = fracao(base);
            for v in distintos_ordenados(&cand) {
                let Some((pp, qq)) = diadico(v, 8) else { continue };
                // b^pp == x^(2^qq)
                let Some(pp) = pp.to_i64() else { continue };
                let lado_b = potencia_fracao(&fb.0, &fb.1, pp);
                let lado_x = potencia_fracao(&fx.0, &fx.1, 1i64 << qq);
                if let (Some(lb), Some(lx)) = (lado_b, lado_x) {
                    if fracoes_iguais(&lb, &lx) {
                        return v;
                    }
                }
            }
        }
    }
    let (vx, vb) = ultimo;
    if vb.is_positive() {
        racional(&vx, &vb)
    } else {
        racional(&-vx, &-vb)
    }
}

/// exp(z / 2^p) como intervalo: (s, es, n), valor = s · 2^n / 2^p ± es · 2^n / 2^p.
fn exp_fixo(z: &BigInt, ez: &BigInt, p: u64) -> (BigInt, BigInt, i64) {
    let ln2 = ln2_fixo(p);
    let n: BigInt = if !z.is_negative() {
        (b(2) * z + &ln2).div_floor(&(b(2) * &ln2))
    } else {
        -((b(2) * (-z) + &ln2).div_floor(&(b(2) * &ln2)))
    };
    let r = if !n.is_negative() { z - &n * &ln2 } else { z + (-&n) * &ln2 };
    let er = ez + b(2) * n.abs() + b(2);
    let negativo = r.is_negative();
    let ra = r.abs();
    let mut s = BigInt::zero();
    let mut termo = um_shl(p);
    let mut i = 0i64;
    let mut termos = 0i64;
    let mut positivo = true;
    while !termo.is_zero() {
        if positivo || !negativo {
            s += &termo;
        } else {
            s -= &termo;
        }
        i += 1;
        termo = ((&termo * &ra) >> p).div_floor(&b(i));
        if negativo {
            positivo = !positivo;
        }
        termos += 1;
    }
    (s, b(2) * er + b(2 * termos + 4), n.to_i64().unwrap())
}

/// x ^ y para x > 0 finito e y finito, arredondado corretamente.
pub fn potencia(x: f64, y: f64) -> Res<f64> {
    if x == 1.0 || y == 0.0 {
        return Ok(1.0);
    }
    let (fy_n, fy_d) = fracao(y);
    let py = fy_n.abs();
    let qy = fy_d;
    let mut ultimo: Vec<(BigInt, BigInt)> = Vec::new();
    for &p in PRECISOES.iter() {
        let (lx, ex) = ln_fixo(x, p);
        let produto = lx.abs() * &py;
        let mut z = produto.div_floor(&qy);
        if lx.is_negative() != (y < 0.0) {
            z = -z;
        }
        let ez = (&ex * &py).div_floor(&qy) + b(2);
        if z > (b(1100) << p) {
            return Err(falha_estouro());
        }
        if z < (b(-1200) << p) {
            return Ok(0.0);
        }
        let (s, es, n) = exp_fixo(&z, &ez, p);
        let cand = if n >= 0 {
            vec![((&s - &es) << n as u64, um_shl(p)), ((&s + &es) << n as u64, um_shl(p))]
        } else {
            vec![(&s - &es, um_shl(p + (-n) as u64)), (&s + &es, um_shl(p + (-n) as u64))]
        };
        if let Some(r) = unico(&cand) {
            return Ok(r);
        }
        if p >= 192 {
            if let Some((yp, yq)) = diadico(y, 8) {
                let fx = fracao(x);
                if let Some(yp) = yp.to_i64() {
                    for v in distintos_ordenados(&cand) {
                        if v > 0.0 && v.is_finite() {
                            let fv = fracao(v);
                            let a = potencia_fracao(&fv.0, &fv.1, 1i64 << yq);
                            let c = potencia_fracao(&fx.0, &fx.1, yp);
                            if let (Some(a), Some(c)) = (a, c) {
                                if fracoes_iguais(&a, &c) {
                                    return Ok(v);
                                }
                            }
                        }
                    }
                }
            }
        }
        ultimo = cand;
    }
    Ok(racional(&ultimo[0].0, &ultimo[0].1))
}

// ---------------------------------------------------------------- números aleatórios

fn rotl(x: u32, k: u32) -> u32 {
    x.rotate_left(k)
}

fn splitmix32(z: u32) -> (u32, u32) {
    let z = z.wrapping_add(0x9E3779B9);
    let mut r = z;
    r = (r ^ (r >> 16)).wrapping_mul(0x85EBCA6B);
    r = (r ^ (r >> 13)).wrapping_mul(0xC2B2AE35);
    (z, r ^ (r >> 16))
}

/// Gerador xoshiro128** com semente via splitmix32 (o mesmo da VM do navegador).
pub struct Aleatorio {
    s: [u32; 4],
}

impl Aleatorio {
    pub fn novo() -> Aleatorio {
        let mut buf = [0u8; 8];
        let _ = getrandom::fill(&mut buf);
        let mut a = Aleatorio { s: [0; 4] };
        a.semear(&BigInt::from(u64::from_le_bytes(buf)));
        a
    }

    pub fn semear(&mut self, semente: &BigInt) {
        let m = BigInt::one() << 64u32;
        let v = semente.mod_floor(&m).to_u64().unwrap();
        let baixo = (v & 0xFFFF_FFFF) as u32;
        let alto = (v >> 32) as u32;
        let mut z = baixo;
        let mut estado = [0u32; 4];
        for (i, e) in estado.iter_mut().enumerate() {
            let (nz, r) = splitmix32(z);
            z = nz;
            *e = if i % 2 == 1 { r ^ alto } else { r };
        }
        if estado.iter().all(|x| *x == 0) {
            estado[0] = 1;
        }
        self.s = estado;
    }

    pub fn proximo(&mut self) -> u32 {
        let s = &mut self.s;
        let resultado = rotl(s[1].wrapping_mul(5), 7).wrapping_mul(9);
        let t = s[1] << 9;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = rotl(s[3], 11);
        resultado
    }

    pub fn decimal(&mut self) -> f64 {
        let a = (self.proximo() >> 5) as u64;
        let b = (self.proximo() >> 6) as u64;
        (a * 67108864 + b) as f64 / 9007199254740992.0
    }

    /// Inteiro entre a e b (inclusive), a <= b.
    pub fn inteiro_entre(&mut self, a: &BigInt, b: &BigInt) -> BigInt {
        let n = b - a + BigInt::one();
        let bits = (&n - BigInt::one()).magnitude().bits();
        if bits == 0 {
            return a.clone();
        }
        let palavras = bits.div_ceil(32);
        loop {
            let mut r = BigInt::zero();
            for _ in 0..palavras {
                r = (r << 32u32) | BigInt::from(self.proximo());
            }
            r >>= 32 * palavras - bits;
            if r < n {
                return a + r;
            }
        }
    }
}
