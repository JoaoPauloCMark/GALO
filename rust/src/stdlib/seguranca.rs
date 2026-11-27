//! Segurança e codificação: senhas, tokens, hashes, HTML, URLs e Base64.

use super::*;
use sha2::{Digest, Sha256};

const ITERACOES: u32 = 120_000;

pub fn registrar(r: &mut Registro) {
    r.f("hash_senha", "senha", Some("texto"), None, "Gera um hash seguro da senha (PBKDF2-SHA256 com sal aleatório), próprio para guardar no banco.\nNunca guarde senhas em texto puro.", hash_senha);
    r.f("verificar_senha", "senha, guardado", Some("booleano"), Some("verificar_senha(senha, hash)"), "Verdadeiro se a senha corresponde ao hash gerado por hash_senha().", verificar_senha);
    r.f("token_aleatório", "[tamanho]", Some("texto"), Some("token_aleatório([bytes])"), "Texto aleatório e imprevisível (seguro para criptografia), bom para sessões e chaves de API.", token_aleatorio);
    r.f("uuid", "", Some("texto"), None, "Identificador único universal aleatório (UUID versão 4), como \"1b4e28ba-2fa1-11d2-883f-0016d3cca427\".", uuid);
    r.f("sha256", "texto", Some("texto"), None, "Resumo SHA-256 do texto, em hexadecimal. Não use para senhas: use hash_senha().", sha256);
    r.f("escapar_html", "texto", Some("texto"), None, "Troca < > & \" ' por entidades HTML, para mostrar texto do usuário em páginas com segurança.", escapar_html);
    r.f("codificar_url", "texto", Some("texto"), None, "Codifica o texto para uso seguro dentro de uma URL (espaço vira %20, etc.).", codificar_url);
    r.f("decodificar_url", "texto", Some("texto"), None, "Desfaz a codificação de URL (%20 vira espaço, etc.).", decodificar_url);
    r.f("codificar_base64", "texto", Some("texto"), None, "Codifica o texto (UTF-8) em Base64.", codificar_base64);
    r.f("decodificar_base64", "texto", Some("texto"), None, "Decodifica um texto em Base64 de volta para texto UTF-8.", decodificar_base64);
}

pub fn bytes_aleatorios(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    let _ = getrandom::fill(&mut b);
    b
}

// ---------------------------------------------------------------- base64

const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_codificar(dados: &[u8]) -> String {
    let mut out = String::with_capacity(dados.len().div_ceil(3) * 4);
    for bloco in dados.chunks(3) {
        let b = [bloco[0], *bloco.get(1).unwrap_or(&0), *bloco.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALFABETO[(n >> 18) as usize & 63] as char);
        out.push(ALFABETO[(n >> 12) as usize & 63] as char);
        out.push(if bloco.len() > 1 { ALFABETO[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if bloco.len() > 2 { ALFABETO[n as usize & 63] as char } else { '=' });
    }
    out
}

fn valor_b64(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// binascii.a2b_base64 (modo não estrito): ignora caracteres fora do alfabeto.
pub fn b64_decodificar(s: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut quad, mut resto, mut pads) = (0u8, 0u32, 0u8);
    for &c in s {
        if c == b'=' {
            if quad >= 2 {
                pads += 1;
                if quad + pads >= 4 {
                    return Some(out);
                }
            }
            continue;
        }
        let Some(v) = valor_b64(c) else { continue };
        pads = 0;
        match quad {
            0 => {
                quad = 1;
                resto = v as u32;
            }
            1 => {
                quad = 2;
                out.push(((resto << 2) | (v as u32 >> 4)) as u8);
                resto = v as u32 & 0x0f;
            }
            2 => {
                quad = 3;
                out.push(((resto << 4) | (v as u32 >> 2)) as u8);
                resto = v as u32 & 0x03;
            }
            _ => {
                quad = 0;
                out.push(((resto << 6) | v as u32) as u8);
                resto = 0;
            }
        }
    }
    if quad != 0 {
        return None;
    }
    Some(out)
}

/// base64.b64decode(s, validate=True).
pub fn b64_decodificar_estrito(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let corpo = b.iter().take_while(|c| **c != b'=').count();
    if !b[..corpo].iter().all(|c| valor_b64(*c).is_some()) {
        return None;
    }
    let pads = &b[corpo..];
    if pads.len() > 2 || !pads.iter().all(|c| *c == b'=') {
        return None;
    }
    b64_decodificar(b)
}

pub fn b64_url_sem_padding(dados: &[u8]) -> String {
    b64_codificar(dados).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string()
}

// ---------------------------------------------------------------- senhas

fn pbkdf2(senha: &[u8], sal: &[u8], iteracoes: u32) -> Vec<u8> {
    let mut chave = vec![0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(senha, sal, iteracoes, &mut chave);
    chave
}

fn hash_senha(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let senha = exige_texto("hash_senha", 1, &a[0])?;
    let sal = bytes_aleatorios(16);
    let chave = pbkdf2(senha.s.as_bytes(), &sal, ITERACOES);
    Ok(Valor::texto(format!("pbkdf2_sha256${}${}${}", ITERACOES, b64_codificar(&sal), b64_codificar(&chave))))
}

/// int(texto) do Python para textos simples (espaços, sinal, sublinhados entre dígitos).
fn int_python(s: &str) -> Option<num_bigint::BigInt> {
    match parse_number(s) {
        Some(v @ (Valor::Int(_) | Valor::Grande(_))) if !s.contains(',') => v.como_bigint(),
        _ => None,
    }
}

fn verificar_senha(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let senha = exige_texto("verificar_senha", 1, &a[0])?;
    let guardado = exige_texto("verificar_senha", 2, &a[1])?;
    let partes: Vec<&str> = guardado.s.split('$').collect();
    if partes.len() != 4 || partes[0] != "pbkdf2_sha256" {
        return Ok(Valor::Bool(false));
    }
    let Some(sal) = b64_decodificar(partes[2].as_bytes()) else { return Ok(Valor::Bool(false)) };
    let Some(iter) = int_python(partes[1]) else { return Ok(Valor::Bool(false)) };
    use num_traits::ToPrimitive;
    if iter < num_bigint::BigInt::from(1) {
        return Ok(Valor::Bool(false));
    }
    let Some(iter) = iter.to_u32() else { return Err(crate::erros::falha_estouro()) };
    let calculado = pbkdf2(senha.s.as_bytes(), &sal, iter);
    let Some(chave) = b64_decodificar(partes[3].as_bytes()) else { return Ok(Valor::Bool(false)) };
    // comparação em tempo constante
    let igual = calculado.len() == chave.len() && calculado.iter().zip(chave.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0;
    Ok(Valor::Bool(igual))
}

fn token_aleatorio(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = a.first().cloned().unwrap_or(Valor::Int(32));
    exige_inteiro("token_aleatório", 1, &t)?;
    let n = inteiro_i64(&t);
    if !(8..=1024).contains(&n) {
        return Err(erro("G322", "O tamanho do token deve estar entre 8 e 1024 bytes."));
    }
    Ok(Valor::texto(b64_url_sem_padding(&bytes_aleatorios(n as usize))))
}

pub fn uuid4() -> String {
    let mut b = bytes_aleatorios(16);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{:02x}", x)).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn uuid(_vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(uuid4()))
}

pub fn sha256_hex(dados: &[u8]) -> String {
    let d = Sha256::digest(dados);
    d.iter().map(|x| format!("{:02x}", x)).collect()
}

fn sha256(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("sha256", 1, &a[0])?;
    Ok(Valor::texto(sha256_hex(t.s.as_bytes())))
}

// ---------------------------------------------------------------- HTML e URL

/// html.escape(texto, quote=True).
pub fn escapar_html_texto(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            c => out.push(c),
        }
    }
    out
}

fn escapar_html(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(escapar_html_texto(&display(&a[0])?)))
}

/// urllib.parse.quote(texto, safe=seguros).
pub fn codificar_url_texto(s: &str, seguros: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric() || "_.-~".contains(c) || (b < 128 && seguros.contains(c)) {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn codificar_url(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("codificar_url", 1, &a[0])?;
    Ok(Valor::texto(codificar_url_texto(&t.s, "")))
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decodifica os %XX de um trecho ASCII (bytes) — _unquote_impl do Python.
fn unquote_bytes(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%' && i + 2 < s.len() + 1 && i + 2 <= s.len() - 1 {
            if let (Some(a), Some(b)) = (hex_val(s[i + 1]), hex_val(s[i + 2])) {
                out.push(a * 16 + b);
                i += 3;
                continue;
            }
        }
        out.push(s[i]);
        i += 1;
    }
    out
}

/// urllib.parse.unquote(texto): decodifica cada trecho ASCII separadamente (UTF-8 com troca).
pub fn decodificar_url_texto(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut ascii = Vec::new();
    for c in s.chars() {
        if c.is_ascii() {
            ascii.push(c as u8);
        } else {
            if !ascii.is_empty() {
                out.push_str(&String::from_utf8_lossy(&unquote_bytes(&ascii)));
                ascii.clear();
            }
            out.push(c);
        }
    }
    if !ascii.is_empty() {
        out.push_str(&String::from_utf8_lossy(&unquote_bytes(&ascii)));
    }
    out
}

fn decodificar_url(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("decodificar_url", 1, &a[0])?;
    Ok(Valor::texto(decodificar_url_texto(&t.s)))
}

fn codificar_base64(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("codificar_base64", 1, &a[0])?;
    Ok(Valor::texto(b64_codificar(t.s.as_bytes())))
}

fn decodificar_base64(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("decodificar_base64", 1, &a[0])?;
    match b64_decodificar_estrito(&t.s).and_then(|b| String::from_utf8(b).ok()) {
        Some(s) => Ok(Valor::texto(s)),
        None => Err(erro("G312", "O texto não é um Base64 válido.")),
    }
}
