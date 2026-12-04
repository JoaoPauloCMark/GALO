//! Manipulação de textos (e algumas funções que também valem para listas).

use super::*;
use crate::nomes::{py_isspace, py_strip};
use crate::ops;
use num_bigint::BigInt;

pub fn registrar(r: &mut Registro) {
    r.f("tamanho", "valor", Some("inteiro"), None, "Quantidade de elementos de uma lista, de caracteres de um texto ou de pares de um mapa.", tamanho);
    r.f("maiúsculas", "texto", Some("texto"), None, "Converte o texto para letras maiúsculas.", maiusculas);
    r.f("minúsculas", "texto", Some("texto"), None, "Converte o texto para letras minúsculas.", minusculas);
    r.f("aparar", "texto", Some("texto"), None, "Remove espaços e quebras de linha do início e do fim do texto.", aparar);
    r.f("dividir", "texto, [separador]", Some("lista"), Some("dividir(texto, [separador])"), "Divide o texto em uma lista de partes. Sem separador, divide nos espaços.", dividir);
    r.f("juntar", "lista, [separador]", Some("texto"), Some("juntar(lista, [separador])"), "Junta os elementos da lista em um único texto, colocando o separador entre eles.", juntar);
    r.f("substituir", "texto, antigo, novo", Some("texto"), None, "Troca todas as ocorrências de `antigo` por `novo` no texto.", substituir);
    r.f("contém", "colecao, valor", Some("booleano"), Some("contém(coleção, valor)"), "Verdadeiro se o valor estiver na lista, no texto ou entre as chaves do mapa (o mesmo que `valor em coleção`).", contem);
    r.f("começa_com", "texto, prefixo", Some("booleano"), None, "Verdadeiro se o texto começar com o prefixo.", comeca_com);
    r.f("termina_com", "texto, sufixo", Some("booleano"), None, "Verdadeiro se o texto terminar com o sufixo.", termina_com);
    r.f("posição", "colecao, valor", Some("inteiro ou nulo"), Some("posição(coleção, valor)"), "Posição (a partir de 1) da primeira ocorrência do valor no texto ou na lista; nulo se não existir.", posicao);
    r.f("posição_final", "colecao, valor", Some("inteiro ou nulo"), Some("posição_final(coleção, valor)"), "Posição (a partir de 1) da última ocorrência do valor no texto ou na lista; nulo se não existir.", posicao_final);
    r.f("fatia", "colecao, inicio, [fim]", Some("texto ou lista"), Some("fatia(coleção, início, [fim])"), "Parte de um texto ou lista, da posição início até a posição fim (inclusive).\nPosições negativas contam a partir do fim. Sem `fim`, vai até o último elemento.", fatia);
    r.f("caracteres", "texto", Some("lista"), None, "Lista com cada caractere do texto.", caracteres);
    r.f("código", "caractere", Some("inteiro"), Some("código(caractere)"), "Código Unicode de um caractere (por exemplo, código(\"A\") é 65).", codigo);
    r.f("caractere", "codigo_", Some("texto"), Some("caractere(código)"), "Caractere correspondente a um código Unicode (por exemplo, caractere(65) é \"A\").", caractere);
    r.f("repetir", "texto, vezes", Some("texto"), None, "Repete o texto o número de vezes indicado.", repetir);
    r.f("inverter", "valor", Some("texto ou lista"), None, "Novo texto ou nova lista com os elementos em ordem inversa.", inverter);
    r.f("formatar", "numero, casas", Some("texto"), Some("formatar(número, casas)"), "Texto com o número escrito com a quantidade fixa de casas decimais (arredondamento comercial).", formatar);
    r.f("é_número", "texto", Some("booleano"), Some("é_número(texto)"), "Verdadeiro se o texto representa um número (útil para validar o que foi digitado).", e_numero);
    r.f("corresponde", "texto, padrao", Some("booleano"), Some("corresponde(texto, padrão)"), "Verdadeiro se o texto contém um trecho que segue a expressão regular.\nUse ^ e $ para exigir o texto inteiro: corresponde(email, \"^[^@]+@[^@]+$\").", corresponde);
    r.f("procurar_todos", "texto, padrao", Some("lista"), Some("procurar_todos(texto, padrão)"), "Lista com todos os trechos do texto que seguem a expressão regular.", procurar_todos);
    r.f("substituir_padrão", "texto, padrao, novo", Some("texto"), Some("substituir_padrão(texto, padrão, novo)"), "Troca todos os trechos que seguem a expressão regular por `novo` (\\1, \\2... repetem grupos).", substituir_padrao);
}

fn tamanho(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    match &a[0] {
        Valor::Lista(l) => Ok(Valor::Int(l.itens.borrow().len() as i64)),
        Valor::Texto(t) => Ok(Valor::Int(t.n as i64)),
        Valor::Mapa(m) => Ok(Valor::Int(m.len() as i64)),
        v => Err(erro("G322", format!("A função tamanho() espera uma lista, um texto ou um mapa, mas recebeu {}.", artigo_de(v)))),
    }
}

fn maiusculas(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(exige_texto("maiúsculas", 1, &a[0])?.s.to_uppercase()))
}

fn minusculas(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(exige_texto("minúsculas", 1, &a[0])?.s.to_lowercase()))
}

fn aparar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(py_strip(&exige_texto("aparar", 1, &a[0])?.s).to_string()))
}

/// `str.split()` do Python sem separador.
pub fn dividir_espacos(s: &str) -> Vec<String> {
    s.split(py_isspace).filter(|p| !p.is_empty()).map(|p| p.to_string()).collect()
}

fn dividir(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("dividir", 1, &a[0])?;
    // os pedaços vão direto para valores; se o texto é ASCII, os pedaços também são
    let ascii = t.ascii();
    let pedaco = |p: &str| Valor::Texto(if ascii { Texto::de_ascii(p) } else { Texto::de(p) });
    let partes: Vec<Valor> = match opt_nulo(a, 1) {
        None => t.s.split(py_isspace).filter(|p| !p.is_empty()).map(pedaco).collect(),
        Some(sep) => {
            let sep = exige_texto("dividir", 2, sep)?;
            match sep.s.as_bytes() {
                [] => t.s.chars().map(Valor::caractere).collect(),
                // texto ASCII e separador de um byte (vírgula, ponto e vírgula, tabulação...):
                // corta direto nos bytes
                [b] if ascii => {
                    let mut partes = Vec::new();
                    let mut inicio = 0;
                    for (i, c) in t.s.bytes().enumerate() {
                        if c == *b {
                            partes.push(Valor::Texto(Texto::de_ascii(&t.s[inicio..i])));
                            inicio = i + 1;
                        }
                    }
                    partes.push(Valor::Texto(Texto::de_ascii(&t.s[inicio..])));
                    partes
                }
                [b] => t.s.split(*b as char).map(pedaco).collect(),
                _ => t.s.split(sep.s.as_str()).map(pedaco).collect(),
            }
        }
    };
    Ok(Valor::lista(partes))
}

fn juntar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige("juntar", 1, &a[0], &["lista"])?;
    let sep: &str = match a.get(1) {
        Some(v) => exige_texto("juntar", 2, v)?.s.as_str(),
        None => "",
    };
    let itens = match &a[0] {
        Valor::Lista(l) => l.itens.borrow(),
        _ => unreachable!(),
    };
    let itens = itens.valores();
    // um texto só, do tamanho certo (os itens que não são texto entram pela forma de `mostre`)
    let mut tam = sep.len() * itens.len().saturating_sub(1);
    for x in itens.iter() {
        if let Valor::Texto(t) = x {
            tam += t.s.len();
        }
    }
    let mut out = String::with_capacity(tam);
    for (i, x) in itens.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        match x {
            Valor::Texto(t) => out.push_str(&t.s),
            _ => out.push_str(&display(x)?),
        }
    }
    Ok(Valor::texto(out))
}

fn substituir(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("substituir", 1, &a[0])?;
    let antigo = exige_texto("substituir", 2, &a[1])?;
    let novo = exige_texto("substituir", 3, &a[2])?;
    if antigo.s.is_empty() {
        return Err(erro("G322", "A função substituir() não aceita um texto vazio como valor a ser trocado."));
    }
    Ok(Valor::texto(t.s.replace(antigo.s.as_str(), &novo.s)))
}

fn contem(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::Bool(ops::op_in(&a[1], &a[0])?))
}

fn comeca_com(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("começa_com", 1, &a[0])?;
    let p = exige_texto("começa_com", 2, &a[1])?;
    Ok(Valor::Bool(t.s.starts_with(p.s.as_str())))
}

fn termina_com(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("termina_com", 1, &a[0])?;
    let p = exige_texto("termina_com", 2, &a[1])?;
    Ok(Valor::Bool(t.s.ends_with(p.s.as_str())))
}

fn posicao(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    match &a[0] {
        Valor::Texto(t) => {
            let v = exige_texto("posição", 2, &a[1])?;
            match t.s.find(v.s.as_str()) {
                None => Ok(Valor::Nulo),
                Some(b) => Ok(Valor::Int(t.s[..b].chars().count() as i64 + 1)),
            }
        }
        Valor::Lista(l) => {
            let itens = l.itens.borrow().to_vec();
            for (i, x) in itens.iter().enumerate() {
                if equals(x, &a[1])? {
                    return Ok(Valor::Int(i as i64 + 1));
                }
            }
            Ok(Valor::Nulo)
        }
        v => Err(erro("G322", format!("A função posição() espera um texto ou uma lista, mas recebeu {}.", artigo_de(v)))),
    }
}

fn posicao_final(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    match &a[0] {
        Valor::Texto(t) => {
            let v = exige_texto("posição_final", 2, &a[1])?;
            match t.s.rfind(v.s.as_str()) {
                None => Ok(Valor::Nulo),
                Some(b) => Ok(Valor::Int(t.s[..b].chars().count() as i64 + 1)),
            }
        }
        Valor::Lista(l) => {
            let itens = l.itens.borrow().to_vec();
            for (i, x) in itens.iter().enumerate().rev() {
                if equals(x, &a[1])? {
                    return Ok(Valor::Int(i as i64 + 1));
                }
            }
            Ok(Valor::Nulo)
        }
        v => Err(erro("G322", format!("A função posição_final() espera um texto ou uma lista, mas recebeu {}.", artigo_de(v)))),
    }
}

/// Limites (0-based, [a, b)) de fatia(coleção, início, fim).
/// Posições [a, b) de uma fatia (início e fim a partir de 1, negativos contam do fim, fim inclusive).
/// Valores além do tamanho são limitados a ele, então inteiros grandes viram os extremos de i128.
pub fn limites_fatia(n: usize, inicio: &Valor, fim: Option<&Valor>) -> (usize, usize) {
    use num_traits::{Signed, ToPrimitive};
    let como_i128 = |v: &Valor| -> i128 {
        match v {
            Valor::Int(i) => *i as i128,
            Valor::Grande(g) => g.to_i128().unwrap_or(if g.is_negative() { i128::MIN / 4 } else { i128::MAX / 4 }),
            _ => 0,
        }
    };
    let n_i = n as i128;
    let norm = |p: i128| -> i128 {
        let p = if p < 0 { n_i + p + 1 } else { p };
        p.clamp(1, n_i + 1)
    };
    let ini = como_i128(inicio);
    let a = if ini != 0 { norm(ini) } else { 1 };
    let b = match fim {
        None => n_i,
        Some(f) => {
            let f = como_i128(f);
            if f != 0 {
                norm(f)
            } else {
                0
            }
        }
    }
    .min(n_i);
    ((a - 1).max(0) as usize, b.max(0) as usize)
}

fn fatia(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    // caminho rápido: texto ASCII, 1 <= início <= fim <= tamanho
    if let (Valor::Texto(t), Valor::Int(i), Some(Valor::Int(f))) = (&a[0], &a[1], a.get(2)) {
        let (i, f) = (*i, *f);
        if t.ascii() && i >= 1 && f >= i && f as u64 <= t.n as u64 {
            return Ok(Valor::Texto(Texto::de_ascii(&t.s[(i - 1) as usize..f as usize])));
        }
    }
    let col = &a[0];
    if !matches!(col, Valor::Texto(_) | Valor::Lista(_)) {
        return Err(erro("G322", format!("A função fatia() espera um texto ou uma lista, mas recebeu {}.", artigo_de(col))));
    }
    exige_inteiro("fatia", 2, &a[1])?;
    let fim = opt_nulo(a, 2);
    if let Some(f) = fim {
        exige_inteiro("fatia", 3, f)?;
    }
    match col {
        Valor::Texto(t) => {
            let (x, y) = limites_fatia(t.n, &a[1], fim);
            if x >= y {
                return Ok(Valor::texto(""));
            }
            // direto da fatia de bytes, com a quantidade de caracteres já conhecida (y - x)
            let (ia, ib) = (t.byte_de(x), t.byte_de(y));
            Ok(Valor::Texto(Rc::new(Texto { s: Cadeia::de(&t.s[ia..ib]), n: y - x, hash: std::cell::Cell::new(0) })))
        }
        Valor::Lista(l) => {
            let itens = l.itens.borrow();
            let (x, y) = limites_fatia(itens.len(), &a[1], fim);
            let v = if x < y { itens.fatia(x, y) } else { crate::valores::Vetor::default() };
            drop(itens);
            Ok(Valor::lista_de(v))
        }
        _ => unreachable!(),
    }
}

fn caracteres(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("caracteres", 1, &a[0])?;
    Ok(Valor::lista(t.s.chars().map(Valor::caractere).collect()))
}

fn codigo(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("código", 1, &a[0])?;
    if t.n != 1 {
        return Err(erro("G322", format!("A função código() espera um texto com exatamente 1 caractere, mas recebeu {}.", t.n)));
    }
    Ok(Valor::Int(t.s.chars().next().unwrap() as i64))
}

fn caractere(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_inteiro("caractere", 1, &a[0])?;
    let n = a[0].como_bigint().unwrap();
    use num_traits::ToPrimitive;
    let ok = n >= BigInt::from(0) && n <= BigInt::from(0x10FFFF);
    if !ok {
        return Err(erro("G322", format!("O código {} não corresponde a nenhum caractere Unicode.", n)));
    }
    let c = char::from_u32(n.to_u32().unwrap()).unwrap_or('\u{FFFD}');
    Ok(Valor::texto(c.to_string()))
}

fn repetir(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_texto("repetir", 1, &a[0])?;
    exige_inteiro("repetir", 2, &a[1])?;
    ops::op_mul(&a[0], &a[1])
}

fn inverter(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    match &a[0] {
        Valor::Texto(t) => Ok(Valor::texto(t.s.chars().rev().collect::<String>())),
        Valor::Lista(l) => {
            let mut v = l.itens.borrow().to_vec();
            v.reverse();
            Ok(Valor::lista(v))
        }
        v => Err(erro("G322", format!("A função inverter() espera um texto ou uma lista, mas recebeu {}.", artigo_de(v)))),
    }
}

fn formatar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_numero("formatar", 1, &a[0])?;
    exige_inteiro("formatar", 2, &a[1])?;
    let casas = inteiro_i64(&a[1]);
    if !(0..=100).contains(&casas) {
        return Err(erro("G322", "A quantidade de casas decimais deve estar entre 0 e 100."));
    }
    if let Valor::Dec(x) = &a[0] {
        if x.is_nan() || x.is_infinite() {
            return Err(erro("G322", "Não é possível formatar um valor infinito ou indefinido."));
        }
    }
    Ok(Valor::texto(arredondar_comercial(&a[0], casas as usize)?))
}

fn e_numero(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::Bool(match &a[0] {
        Valor::Int(_) | Valor::Grande(_) | Valor::Dec(_) => true,
        Valor::Texto(t) => parse_number(&t.s).is_some(),
        _ => false,
    }))
}

// ---------------------------------------------------------------- expressões regulares

/// Adapta a sintaxe do `re` do Python ao motor de expressões regulares.
fn traduzir_padrao(p: &str) -> String {
    let mut out = String::with_capacity(p.len() + 8);
    let mut chars = p.chars().peekable();
    let mut em_classe = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let prox = chars.next();
                match prox {
                    Some('Z') if !em_classe => out.push_str("\\z"),
                    Some(n) => {
                        out.push('\\');
                        out.push(n);
                    }
                    None => out.push('\\'),
                }
            }
            '[' if !em_classe => {
                em_classe = true;
                out.push(c);
                if chars.peek() == Some(&'^') {
                    out.push(chars.next().unwrap());
                }
                if chars.peek() == Some(&']') {
                    out.push_str("\\]");
                    chars.next();
                }
            }
            ']' if em_classe => {
                em_classe = false;
                out.push(c);
            }
            '$' if !em_classe => out.push_str("(?=\\n?\\z)"),
            _ => out.push(c),
        }
    }
    out
}

/// Compila o padrão, guardando as expressões já compiladas (como o módulo `re` do Python):
/// validar entradas com o mesmo padrão a cada pedido não recompila nada.
pub fn compilar_regex(fname: &str, padrao: &Valor) -> Res<std::rc::Rc<fancy_regex::Regex>> {
    const MAXIMO_EM_CACHE: usize = 256;
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<fancy_regex::Regex>>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let p = exige_texto(fname, 2, padrao)?;
    if let Some(re) = CACHE.with(|c| c.borrow().get(p.s.as_str()).cloned()) {
        return Ok(re);
    }
    let re = std::rc::Rc::new(
        fancy_regex::Regex::new(&traduzir_padrao(&p.s))
            .map_err(|e| erro("G322", format!("Expressão regular inválida em {}(): {}.", fname, e)))?,
    );
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= MAXIMO_EM_CACHE {
            c.clear();
        }
        c.insert(p.s.to_string(), re.clone());
    });
    Ok(re)
}

fn erro_regex(fname: &str, e: fancy_regex::Error) -> Falha {
    erro("G322", format!("Expressão regular inválida em {}(): {}.", fname, e))
}

/// Todas as correspondências, com a regra do Python para correspondências vazias.
fn todas_correspondencias<'t>(fname: &str, re: &fancy_regex::Regex, texto: &'t str) -> Res<Vec<fancy_regex::Captures<'t, str>>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut ultima_vazia_em: Option<usize> = None;
    while pos <= texto.len() {
        let caps = re.captures_from_pos(texto, pos).map_err(|e| erro_regex(fname, e))?;
        let Some(c) = caps else { break };
        let m = c.get(0).unwrap();
        if m.start() == m.end() && Some(m.start()) == ultima_vazia_em {
            // não pode repetir a correspondência vazia na mesma posição: avança um caractere
            match texto[m.start()..].chars().next() {
                Some(ch) => {
                    pos = m.start() + ch.len_utf8();
                    continue;
                }
                None => break,
            }
        }
        let (ini, fim) = (m.start(), m.end());
        out.push(c);
        // Depois de uma correspondência vazia em p, a próxima não pode ser vazia em p; depois de
        // uma não vazia terminando em p, uma vazia em p é permitida (Python 3.7+).
        ultima_vazia_em = if ini == fim { Some(fim) } else { None };
        pos = fim;
        if out.len() > 10_000_000 {
            break;
        }
    }
    Ok(out)
}

fn corresponde(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let re = compilar_regex("corresponde", &a[1])?;
    let t = exige_texto("corresponde", 1, &a[0])?;
    Ok(Valor::Bool(re.is_match(t.s.as_str()).map_err(|e| erro_regex("corresponde", e))?))
}

fn procurar_todos(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let re = compilar_regex("procurar_todos", &a[1])?;
    let t = exige_texto("procurar_todos", 1, &a[0])?;
    let todas = todas_correspondencias("procurar_todos", &re, &t.s)?;
    Ok(Valor::lista(todas.iter().map(|c| Valor::texto(c.get(0).unwrap().as_str())).collect()))
}

/// Expande o texto de substituição do Python (\1, \g<1>, \g<nome>, \n...).
fn expandir(novo: &str, caps: &fancy_regex::Captures<'_, str>, re: &fancy_regex::Regex) -> Res<String> {
    let mut out = String::new();
    let cs: Vec<char> = novo.chars().collect();
    let mut i = 0;
    let grupo = |g: usize| -> Res<String> {
        if g >= re.captures_len() {
            return Err(erro("G322", format!("Expressão regular inválida em substituir_padrão(): invalid group reference {}.", g)));
        }
        Ok(caps.get(g).map(|m| m.as_str().to_string()).unwrap_or_default())
    };
    while i < cs.len() {
        let c = cs[i];
        if c != '\\' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if i >= cs.len() {
            return Err(erro("G322", "Expressão regular inválida em substituir_padrão(): bad escape (end of pattern)."));
        }
        let e = cs[i];
        i += 1;
        match e {
            'g' => {
                if i < cs.len() && cs[i] == '<' {
                    let fim = cs[i..].iter().position(|c| *c == '>').map(|p| p + i);
                    let Some(fim) = fim else {
                        return Err(erro("G322", "Expressão regular inválida em substituir_padrão(): missing >, unterminated name."));
                    };
                    let nome: String = cs[i + 1..fim].iter().collect();
                    i = fim + 1;
                    if let Ok(n) = nome.parse::<usize>() {
                        out.push_str(&grupo(n)?);
                    } else {
                        match caps.name(&nome) {
                            Some(m) => out.push_str(m.as_str()),
                            None => {
                                if re.capture_names().any(|n| n == Some(nome.as_str())) {
                                } else {
                                    return Err(erro("G322", format!("Expressão regular inválida em substituir_padrão(): unknown group name '{}'.", nome)));
                                }
                            }
                        }
                    }
                } else {
                    return Err(erro("G322", "Expressão regular inválida em substituir_padrão(): missing <."));
                }
            }
            '0'..='9' => {
                let mut num = e.to_digit(10).unwrap() as usize;
                if i < cs.len() && cs[i].is_ascii_digit() {
                    num = num * 10 + cs[i].to_digit(10).unwrap() as usize;
                    i += 1;
                }
                out.push_str(&grupo(num)?);
            }
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'f' => out.push('\x0c'),
            'v' => out.push('\x0b'),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            '\\' => out.push('\\'),
            c if c.is_ascii_alphabetic() => {
                return Err(erro("G322", format!("Expressão regular inválida em substituir_padrão(): bad escape \\{}.", c)));
            }
            c => {
                out.push('\\');
                out.push(c);
            }
        }
    }
    Ok(out)
}

fn substituir_padrao(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let novo = exige_texto("substituir_padrão", 3, &a[2])?.clone();
    let re = compilar_regex("substituir_padrão", &a[1])?;
    let t = exige_texto("substituir_padrão", 1, &a[0])?;
    let todas = todas_correspondencias("substituir_padrão", &re, &t.s)?;
    let mut out = String::new();
    let mut ultimo = 0;
    for c in &todas {
        let m = c.get(0).unwrap();
        out.push_str(&t.s[ultimo..m.start()]);
        out.push_str(&expandir(&novo.s, c, &re)?);
        ultimo = m.end();
    }
    out.push_str(&t.s[ultimo..]);
    Ok(Valor::texto(out))
}
