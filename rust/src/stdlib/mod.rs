//! Biblioteca padrão da GALO: funções internas e constantes.
//!
//! Cada função interna recebe a máquina virtual (entrada/saída, chamar funções GALO) e os
//! argumentos. O nome registrado é canônico (sem acentos): `maiúsculas` e `maiusculas` são a
//! mesma função. A assinatura mostrada nas mensagens é a mesma da implementação de referência.

pub mod arquivos;
pub mod banco;
pub mod colecoes;
pub mod conversao;
pub mod es;
pub mod json;
pub mod matematica;
pub mod modelos;
pub mod navegador;
pub mod programas;
pub mod seguranca;
pub mod tempo;
pub mod texto;
pub mod web;

use crate::erros::{falha, falha_s, Falha, Res};
use crate::nomes::canonico;
use crate::valores::*;
use crate::vm::Vm;
use std::rc::Rc;

pub type FnSimples = fn(&mut Vm, &[Valor]) -> Res<Valor>;

/// Descrição de uma função interna.
pub struct Def {
    pub nome: &'static str,
    /// Parâmetros como na implementação de referência: "lista, valor", "x, [base]", "valores...".
    pub params: &'static str,
    pub retorna: Option<&'static str>,
    pub assinatura: Option<&'static str>,
    pub doc: &'static str,
    pub f: FnSimples,
}

pub struct Constante {
    pub nome: &'static str,
    pub valor: Valor,
    pub doc: &'static str,
}

pub struct Registro {
    pub funcoes: Vec<Def>,
    pub constantes: Vec<Constante>,
}

impl Registro {
    pub fn f(&mut self, nome: &'static str, params: &'static str, retorna: Option<&'static str>, assinatura: Option<&'static str>, doc: &'static str, f: FnSimples) {
        self.funcoes.push(Def { nome, params, retorna, assinatura, doc, f });
    }
}

const EXPANSAO_NUMERO: &[&str] = &["inteiro", "decimal"];

/// "inteiro ou nulo" -> ["inteiro", "nulo"]; "número" -> ["inteiro", "decimal"]; "qualquer" -> None.
pub fn parse_returns(spec: &str) -> Option<Vec<String>> {
    let mut nomes = Vec::new();
    for parte in spec.split(" ou ") {
        let parte = parte.trim();
        match parte {
            "número" => nomes.extend(EXPANSAO_NUMERO.iter().map(|s| s.to_string())),
            "qualquer" => return None,
            p => nomes.push(p.to_string()),
        }
    }
    Some(nomes)
}

/// (mínimo, máximo) de argumentos a partir da lista de parâmetros.
pub fn aridade(params: &str) -> (usize, Option<usize>) {
    if params.trim().is_empty() {
        return (0, Some(0));
    }
    let mut min = 0;
    let mut max = Some(0usize);
    for p in params.split(',') {
        let p = p.trim();
        if p.ends_with("...") {
            max = None;
        } else if p.starts_with('[') {
            max = max.map(|m| m + 1);
        } else {
            min += 1;
            max = max.map(|m| m + 1);
        }
    }
    (min, max)
}

pub fn todas() -> Registro {
    let mut r = Registro { funcoes: Vec::new(), constantes: Vec::new() };
    arquivos::registrar(&mut r);
    banco::registrar(&mut r);
    colecoes::registrar(&mut r);
    conversao::registrar(&mut r);
    json::registrar(&mut r);
    es::registrar(&mut r);
    matematica::registrar(&mut r);
    modelos::registrar(&mut r);
    navegador::registrar(&mut r);
    programas::registrar(&mut r);
    seguranca::registrar(&mut r);
    es::registrar_sistema(&mut r);
    tempo::registrar(&mut r);
    texto::registrar(&mut r);
    web::registrar(&mut r);
    r
}

/// Funções internas que não chamam código GALO nem usam a pilha da VM: a VM as chama direto, com
/// os argumentos na própria pilha (ver Nativa::pura). Na dúvida, uma função fica fora desta lista.
const PURAS: &[&str] = &[
    "tamanho", "obter", "adicionar", "inserir", "remover", "remover_chave", "fatia", "texto", "inteiro",
    "decimal", "número", "booleano", "tipo", "raiz", "absoluto", "piso", "teto", "arredondar", "potência",
    "logaritmo", "seno", "cosseno", "tangente", "mínimo", "máximo", "soma", "média", "dividir", "juntar",
    "contém", "chaves", "valores", "pares", "caracteres", "código", "caractere", "maiúsculas", "minúsculas",
    "aparar", "substituir", "formatar", "começa_com", "termina_com", "posição", "posição_final", "contar",
    "repetir", "vazio", "primeiro", "último", "nova_lista", "é_número", "intervalo", "ordenar", "inverter",
    "copiar",
];

pub fn nativa_de(d: &Def) -> Rc<Nativa> {
    let (min, max) = aridade(d.params);
    let assinatura = match d.assinatura {
        Some(a) => a.to_string(),
        None => format!("{}({})", d.nome, d.params),
    };
    let f = d.f;
    Rc::new(Nativa {
        name: d.nome.to_string(),
        key: canonico(d.nome),
        fun: Rc::new(move |vm: &mut Vm, args: &[Valor]| f(vm, args)),
        pura: if PURAS.contains(&d.nome) { Some(d.f) } else { None },
        min_args: min,
        max_args: max,
        returns: d.retorna.and_then(parse_returns),
        doc: d.doc.to_string(),
        signature: assinatura,
    })
}

thread_local! {
    static BUILTINS: Rc<Mapa_<String, Valor>> = {
        let r = todas();
        let mut m = novo_hashmap();
        for d in &r.funcoes {
            let n = nativa_de(d);
            m.insert(n.key.clone(), Valor::Nativa(n));
        }
        for c in r.constantes {
            m.insert(canonico(c.nome), c.valor);
        }
        Rc::new(m)
    };
}

/// Espaço de nomes interno: funções internas e constantes (chave canônica).
pub fn builtins() -> Rc<Mapa_<String, Valor>> {
    BUILTINS.with(|b| b.clone())
}

// ---------------------------------------------------------------- validação de argumentos

pub fn erro(code: &str, msg: impl Into<String>) -> Falha {
    falha(code, msg)
}

pub fn erro_s(code: &str, msg: impl Into<String>, sugestao: impl Into<String>) -> Falha {
    falha_s(code, msg, sugestao)
}

/// Argumento opcional: None se não foi passado.
pub fn opt(args: &[Valor], i: usize) -> Option<&Valor> {
    args.get(i)
}

/// Argumento opcional que, quando nulo, conta como ausente (como `x=None` no Python).
pub fn opt_nulo(args: &[Valor], i: usize) -> Option<&Valor> {
    match args.get(i) {
        None | Some(Valor::Nulo) => None,
        Some(v) => Some(v),
    }
}

pub fn exige(fname: &str, pos: usize, v: &Valor, tipos: &[&str]) -> Res<Valor> {
    let tn = type_name(v);
    if tipos.iter().any(|t| *t == tn) {
        return Ok(v.clone());
    }
    if tn == "inteiro" && tipos.contains(&"decimal") {
        return Ok(Valor::Dec(crate::ops::para_decimal(v)?));
    }
    Err(falha(
        "G322",
        format!("A função {}() espera {} no argumento {}, mas recebeu {}.", fname, describe_types(tipos), pos, article(&tn)),
    ))
}

#[inline]
pub fn exige_inteiro(fname: &str, pos: usize, v: &Valor) -> Res<()> {
    if matches!(v, Valor::Int(_) | Valor::Grande(_)) {
        return Ok(());
    }
    exige(fname, pos, v, &["inteiro"]).map(|_| ())
}

/// Inteiro que precisa caber em i64 (valores maiores viram o limite mais próximo).
pub fn inteiro_i64(v: &Valor) -> i64 {
    match v {
        Valor::Int(i) => *i,
        Valor::Grande(g) => {
            use num_traits::Signed;
            if g.is_negative() {
                i64::MIN
            } else {
                i64::MAX
            }
        }
        _ => 0,
    }
}

pub fn exige_numero(fname: &str, pos: usize, v: &Valor) -> Res<()> {
    if v.eh_numero() {
        return Ok(());
    }
    Err(falha(
        "G322",
        format!("A função {}() espera um número no argumento {}, mas recebeu {}.", fname, pos, artigo_de(v)),
    ))
}

pub fn exige_texto<'a>(fname: &str, pos: usize, v: &'a Valor) -> Res<&'a Rc<Texto>> {
    match v {
        Valor::Texto(t) => Ok(t),
        _ => Err(falha(
            "G322",
            format!("A função {}() espera um texto no argumento {}, mas recebeu {}.", fname, pos, artigo_de(v)),
        )),
    }
}

pub fn exige_lista<'a>(fname: &str, pos: usize, v: &'a Valor) -> Res<&'a Rc<Lista>> {
    match v {
        Valor::Lista(l) => Ok(l),
        _ => Err(falha(
            "G322",
            format!("A função {}() espera uma lista no argumento {}, mas recebeu {}.", fname, pos, artigo_de(v)),
        )),
    }
}

pub fn exige_mapa<'a>(fname: &str, pos: usize, v: &'a Valor) -> Res<&'a Rc<Mapa>> {
    match v {
        Valor::Mapa(m) => Ok(m),
        _ => Err(falha(
            "G322",
            format!("A função {}() espera um mapa no argumento {}, mas recebeu {}.", fname, pos, artigo_de(v)),
        )),
    }
}

pub fn exige_funcao(fname: &str, pos: usize, v: &Valor) -> Res<()> {
    exige(fname, pos, v, &["função"]).map(|_| ())
}

fn eh_digitos_com_sublinhado(s: &str) -> bool {
    // [0-9]+(?:_[0-9]+)*
    if s.is_empty() || s.starts_with('_') || s.ends_with('_') || s.contains("__") {
        return false;
    }
    s.chars().all(|c| c.is_ascii_digit() || c == '_')
}

fn eh_decimal_python(s: &str) -> bool {
    // [+-]?(?:[0-9]+\.[0-9]*|\.[0-9]+|[0-9]+)(?:[eE][+-]?[0-9]+)?
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let ini = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let inteiros = i - ini;
    let mut fracao = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let f0 = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        fracao = i - f0;
        if inteiros == 0 && fracao == 0 {
            return false;
        }
    } else if inteiros == 0 {
        return false;
    }
    let _ = fracao;
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let e0 = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == e0 {
            return false;
        }
    }
    i == b.len()
}

/// Converte texto em inteiro ou decimal; None se não for número.
/// Aceita vírgula como separador decimal quando o texto não contém ponto ("3,5" -> 3.5).
pub fn parse_number(s: &str) -> Option<Valor> {
    let s = crate::nomes::py_strip(s);
    if s.is_empty() {
        return None;
    }
    let (sinal, corpo) = match s.as_bytes()[0] {
        b'+' | b'-' => (&s[..1], &s[1..]),
        _ => ("", s),
    };
    // caminho rápido (o caso comum, ex. campos de CSV): só dígitos ASCII, até 18, cabe em i64
    if !corpo.is_empty() && corpo.len() <= 18 && corpo.bytes().all(|b| b.is_ascii_digit()) {
        let n = corpo.bytes().fold(0i64, |n, b| n * 10 + (b - b'0') as i64);
        return Some(Valor::Int(if sinal == "-" { -n } else { n }));
    }
    if eh_digitos_com_sublinhado(corpo) {
        let limpo: String = corpo.chars().filter(|c| *c != '_').collect();
        let n: num_bigint::BigInt = limpo.parse().ok()?;
        return Some(Valor::de_bigint(if sinal == "-" { -n } else { n }));
    }
    let mut t = s.to_string();
    if t.contains(',') && !t.contains('.') && t.matches(',').count() == 1 {
        t = t.replace(',', ".");
    }
    if eh_decimal_python(&t) {
        return t.parse::<f64>().ok().map(Valor::Dec);
    }
    None
}

/// Arredonda (metade para longe do zero) a forma decimal exata do número e devolve o texto
/// com exatamente `casas` casas decimais (como Decimal.quantize(..., ROUND_HALF_UP) do Python,
/// aplicado sobre repr(número)). Zero nunca sai com sinal.
pub fn arredondar_comercial(numero: &Valor, casas: usize) -> Res<String> {
    let texto = match numero {
        Valor::Dec(x) => crate::num::repr_decimal(*x),
        v => v.como_bigint().map(|b| b.to_string()).unwrap_or_default(),
    };
    let (negativo, resto) = match texto.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, texto.clone()),
    };
    // separa mantissa e expoente
    let (mant, exp) = match resto.find(|c| c == 'e' || c == 'E') {
        Some(i) => (resto[..i].to_string(), resto[i + 1..].parse::<i64>().unwrap_or(0)),
        None => (resto.clone(), 0),
    };
    let (int_part, frac_part) = match mant.find('.') {
        Some(i) => (mant[..i].to_string(), mant[i + 1..].to_string()),
        None => (mant.clone(), String::new()),
    };
    // dígitos e posição da vírgula
    let mut digitos: Vec<u8> = int_part.bytes().chain(frac_part.bytes()).map(|b| b - b'0').collect();
    let mut ponto = int_part.len() as i64 + exp; // quantidade de dígitos antes da vírgula
    if ponto < 0 {
        let mut zeros = vec![0u8; (-ponto) as usize];
        zeros.extend(digitos);
        digitos = zeros;
        ponto = 0;
    }
    while (digitos.len() as i64) < ponto {
        digitos.push(0);
    }
    let manter = ponto as usize + casas;
    let subir = digitos.get(manter).map_or(false, |d| *d >= 5);
    digitos.truncate(manter);
    while digitos.len() < manter {
        digitos.push(0);
    }
    if subir {
        let mut i = digitos.len();
        let mut carry = true;
        while carry && i > 0 {
            i -= 1;
            if digitos[i] == 9 {
                digitos[i] = 0;
            } else {
                digitos[i] += 1;
                carry = false;
            }
        }
        if carry {
            digitos.insert(0, 1);
            ponto += 1;
        }
    }
    let p = ponto as usize;
    let mut inteiro: String = digitos[..p].iter().map(|d| (b'0' + d) as char).collect();
    let inteiro_limpo = inteiro.trim_start_matches('0');
    inteiro = if inteiro_limpo.is_empty() { "0".to_string() } else { inteiro_limpo.to_string() };
    let fracao: String = digitos[p..].iter().map(|d| (b'0' + d) as char).collect();
    let zero = digitos.iter().all(|d| *d == 0);
    let mut out = String::new();
    if negativo && !zero {
        out.push('-');
    }
    out.push_str(&inteiro);
    if casas > 0 {
        out.push('.');
        out.push_str(&fracao);
    }
    Ok(out)
}

/// Elementos de uma lista ou as chaves de um mapa.
pub fn as_items(v: &Valor) -> Option<Vec<Valor>> {
    match v {
        Valor::Lista(l) => Some(l.itens.borrow().to_vec()),
        Valor::Mapa(m) => Some(m.m.borrow().chaves()),
        _ => None,
    }
}

/// `repr()` de um texto no Python (aspas simples, ou duplas se houver aspas simples).
pub fn py_repr_str(s: &str) -> String {
    let aspas = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(aspas);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == aspas => {
                out.push('\\');
                out.push(c);
            }
            c if !imprimivel(c) => {
                let n = c as u32;
                if n < 0x100 {
                    out.push_str(&format!("\\x{:02x}", n));
                } else if n < 0x10000 {
                    out.push_str(&format!("\\u{:04x}", n));
                } else {
                    out.push_str(&format!("\\U{:08x}", n));
                }
            }
            c => out.push(c),
        }
    }
    out.push(aspas);
    out
}

/// Aproximação de `str.isprintable()` para um caractere.
/// `str.isprintable()` do Python, por caractere: imprimível é tudo, menos as categorias
/// "Outros" (Cc, Cf, Cs, Co, Cn) e os separadores (Zl, Zp, Zs), exceto o espaço ASCII.
pub fn imprimivel(c: char) -> bool {
    use unicode_general_category::{get_general_category, GeneralCategory as GC};
    if c == ' ' {
        return true;
    }
    !matches!(
        get_general_category(c),
        GC::Control
            | GC::Format
            | GC::Surrogate
            | GC::PrivateUse
            | GC::Unassigned
            | GC::LineSeparator
            | GC::ParagraphSeparator
            | GC::SpaceSeparator
    )
}
