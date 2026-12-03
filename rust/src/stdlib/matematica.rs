//! Funções matemáticas.

use super::*;
use crate::exata;
use crate::ops;
use num_bigint::BigInt;
use num_traits::Signed;

pub fn registrar(r: &mut Registro) {
    r.constantes.push(Constante { nome: "pi", valor: Valor::Dec(std::f64::consts::PI), doc: "A constante π (3.141592653589793)." });
    r.f("absoluto", "x", Some("número"), None, "Valor absoluto (distância até zero).", absoluto);
    r.f("raiz", "x", Some("decimal"), None, "Raiz quadrada.", raiz);
    r.f("potência", "base, expoente", Some("número"), None, "base elevada ao expoente (o mesmo que base ^ expoente).", potencia);
    r.f("arredondar", "x, [casas]", Some("número"), Some("arredondar(número, [casas])"), "Arredonda para o inteiro mais próximo (ou para a quantidade de casas decimais).\nMetades são arredondadas para longe do zero: arredondar(2.5) é 3.", arredondar);
    r.f("piso", "x", Some("inteiro"), None, "Maior inteiro menor ou igual ao número.", piso);
    r.f("teto", "x", Some("inteiro"), None, "Menor inteiro maior ou igual ao número.", teto);
    r.f("mínimo", "valores...", None, Some("mínimo(valores...)"), "Menor valor entre os argumentos (ou entre os elementos de uma lista).", minimo);
    r.f("máximo", "valores...", None, Some("máximo(valores...)"), "Maior valor entre os argumentos (ou entre os elementos de uma lista).", maximo);
    r.f("soma", "lista", Some("número"), None, "Soma dos números de uma lista.", soma);
    r.f("média", "lista", Some("decimal"), None, "Média aritmética dos números de uma lista.", media);
    r.f("aleatório", "", Some("decimal"), None, "Número decimal aleatório entre 0 (inclusive) e 1 (exclusive).", aleatorio);
    r.f("aleatório_entre", "minimo_, maximo_", Some("inteiro"), None, "Inteiro aleatório entre os dois valores (ambos inclusive).", aleatorio_entre);
    r.f("semente_aleatória", "semente", Some("nulo"), None, "Fixa a semente dos números aleatórios, tornando a sequência reproduzível — a mesma no\nservidor e no navegador. Para senhas e sessões, use token_aleatório().", semente_aleatoria);
    r.f("seno", "x", Some("decimal"), None, "Seno de um ângulo em radianos (resultado corretamente arredondado, igual em qualquer plataforma).", seno);
    r.f("cosseno", "x", Some("decimal"), None, "Cosseno de um ângulo em radianos (resultado corretamente arredondado, igual em qualquer plataforma).", cosseno);
    r.f("tangente", "x", Some("decimal"), None, "Tangente de um ângulo em radianos (resultado corretamente arredondado, igual em qualquer plataforma).", tangente);
    r.f("logaritmo", "x, [base]", Some("decimal"), Some("logaritmo(x, [base])"), "Logaritmo de x. Sem base, usa o logaritmo natural (base e). O resultado é corretamente\narredondado e igual em qualquer plataforma: logaritmo(1000, 10) é exatamente 3.0.", logaritmo);
}

fn absoluto(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_numero("absoluto", 1, &a[0])?;
    Ok(match &a[0] {
        Valor::Int(i) => match i.checked_abs() {
            Some(v) => Valor::Int(v),
            None => Valor::de_bigint(BigInt::from(*i).abs()),
        },
        Valor::Grande(g) => Valor::de_bigint(g.abs()),
        Valor::Dec(x) => Valor::Dec(x.abs()),
        _ => unreachable!(),
    })
}

fn raiz(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let x = &a[0];
    exige_numero("raiz", 1, x)?;
    let negativo = match x {
        Valor::Int(i) => *i < 0,
        Valor::Grande(g) => g.is_negative(),
        Valor::Dec(d) => *d < 0.0,
        _ => false,
    };
    if negativo {
        return Err(erro("G322", format!("Não existe raiz quadrada real de um número negativo ({}).", repr_value(x)?)));
    }
    if let Some(b) = x.como_bigint() {
        let r = b.sqrt();
        if &r * &r == b {
            return Ok(Valor::Dec(ops::para_decimal(&Valor::de_bigint(r))?));
        }
    }
    Ok(Valor::Dec(ops::para_decimal(x)?.sqrt()))
}

fn potencia(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_numero("potência", 1, &a[0])?;
    exige_numero("potência", 2, &a[1])?;
    ops::op_pow(&a[0], &a[1])
}

fn arredondar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let x = &a[0];
    let casas = a.get(1).cloned().unwrap_or(Valor::Int(0));
    exige_numero("arredondar", 1, x)?;
    exige_inteiro("arredondar", 2, &casas)?;
    let xf = match x {
        Valor::Dec(f) => *f,
        _ => return Ok(x.clone()),
    };
    if xf.is_nan() || xf.is_infinite() {
        return Err(erro("G322", "Não é possível arredondar um valor infinito ou indefinido."));
    }
    let c = inteiro_i64(&casas);
    if c <= 0 {
        let s = arredondar_comercial(x, 0)?;
        let n: BigInt = s.parse().unwrap();
        return Ok(Valor::de_bigint(n));
    }
    let s = arredondar_comercial(x, c.min(100_000) as usize)?;
    Ok(Valor::Dec(s.parse::<f64>().unwrap()))
}

fn piso(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_numero("piso", 1, &a[0])?;
    match &a[0] {
        Valor::Dec(x) => {
            if x.is_nan() || x.is_infinite() {
                return Err(erro("G322", "Não é possível calcular o piso de um valor infinito ou indefinido."));
            }
            Ok(Valor::de_bigint(crate::num::truncar(x.floor())))
        }
        v => Ok(v.clone()),
    }
}

fn teto(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_numero("teto", 1, &a[0])?;
    match &a[0] {
        Valor::Dec(x) => {
            if x.is_nan() || x.is_infinite() {
                return Err(erro("G322", "Não é possível calcular o teto de um valor infinito ou indefinido."));
            }
            Ok(Valor::de_bigint(crate::num::truncar(x.ceil())))
        }
        v => Ok(v.clone()),
    }
}

fn valores_de(fname: &str, a: &[Valor]) -> Res<Vec<Valor>> {
    let vals: Vec<Valor> = if a.len() == 1 {
        match &a[0] {
            Valor::Lista(l) => l.itens.borrow().to_vec(),
            _ => a.to_vec(),
        }
    } else {
        a.to_vec()
    };
    if vals.is_empty() {
        return Err(erro("G322", format!("A função {}() precisa de pelo menos um valor.", fname)));
    }
    Ok(vals)
}

fn minimo(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let vals = valores_de("mínimo", a)?;
    let mut best = vals[0].clone();
    for v in &vals[1..] {
        if ops::op_lt(v, &best)? {
            best = v.clone();
        }
    }
    Ok(best)
}

fn maximo(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let vals = valores_de("máximo", a)?;
    let mut best = vals[0].clone();
    for v in &vals[1..] {
        if ops::op_lt(&best, v)? {
            best = v.clone();
        }
    }
    Ok(best)
}

pub fn somar_lista(fname: &str, lista: &[Valor]) -> Res<Valor> {
    let _ = fname;
    let mut total = Valor::Int(0);
    for (i, v) in lista.iter().enumerate() {
        if !v.eh_numero() {
            return Err(erro("G322", format!("A função soma() só soma números, mas o elemento {} é {}.", i + 1, artigo_de(v))));
        }
        total = soma_python(&total, v)?;
    }
    Ok(total)
}

/// `total += v` do Python (sem a verificação de estouro dos operadores da GALO).
fn soma_python(a: &Valor, b: &Valor) -> Res<Valor> {
    match (a, b) {
        (Valor::Dec(x), Valor::Dec(y)) => Ok(Valor::Dec(x + y)),
        _ if a.eh_inteiro() && b.eh_inteiro() => ops::op_add(a, b),
        _ => {
            let (x, y) = (ops::para_decimal(a)?, ops::para_decimal(b)?);
            Ok(Valor::Dec(x + y))
        }
    }
}

fn soma(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("soma", 1, &a[0])?;
    let itens = l.itens.borrow().to_vec();
    somar_lista("soma", &itens)
}

fn media(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("média", 1, &a[0])?;
    let itens = l.itens.borrow().to_vec();
    if itens.is_empty() {
        return Err(erro("G322", "Não é possível calcular a média de uma lista vazia."));
    }
    let total = somar_lista("média", &itens)?;
    // total / len (divisão do Python: inteiro/inteiro arredondado corretamente)
    let n = Valor::Int(itens.len() as i64);
    match &total {
        Valor::Dec(x) => Ok(Valor::Dec(x / itens.len() as f64)),
        _ => ops::op_div(&total, &n),
    }
}

fn aleatorio(vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    Ok(Valor::Dec(vm.random.decimal()))
}

fn aleatorio_entre(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_inteiro("aleatório_entre", 1, &a[0])?;
    exige_inteiro("aleatório_entre", 2, &a[1])?;
    let (x, y) = (a[0].como_bigint().unwrap(), a[1].como_bigint().unwrap());
    if x > y {
        return Err(erro(
            "G322",
            format!("Em aleatório_entre({}, {}), o primeiro valor não pode ser maior que o segundo.", x, y),
        ));
    }
    Ok(Valor::de_bigint(vm.random.inteiro_entre(&x, &y)))
}

fn semente_aleatoria(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_inteiro("semente_aleatória", 1, &a[0])?;
    vm.random.semear(&a[0].como_bigint().unwrap());
    Ok(Valor::Nulo)
}

fn decimal_finito(fname: &str, pos: usize, x: &Valor) -> Res<f64> {
    exige_numero(fname, pos, x)?;
    let v = match ops::para_decimal(x) {
        Ok(v) => v,
        Err(_) => {
            return Err(erro("G317", format!("O número passado para {}() é grande demais para ser um decimal.", fname)));
        }
    };
    if v.is_nan() || v.is_infinite() {
        return Err(erro("G322", format!("A função {}() não aceita valores infinitos ou indefinidos.", fname)));
    }
    Ok(v)
}

fn seno(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::Dec(exata::seno(decimal_finito("seno", 1, &a[0])?)))
}

fn cosseno(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::Dec(exata::cosseno(decimal_finito("cosseno", 1, &a[0])?)))
}

fn tangente(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::Dec(exata::tangente(decimal_finito("tangente", 1, &a[0])?)))
}

fn logaritmo(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let x = decimal_finito("logaritmo", 1, &a[0])?;
    if x <= 0.0 {
        return Err(erro("G322", "O logaritmo só existe para números maiores que zero."));
    }
    match opt_nulo(a, 1) {
        None => Ok(Valor::Dec(exata::logaritmo(x))),
        Some(b) => {
            let base = decimal_finito("logaritmo", 2, b)?;
            if base <= 0.0 || base == 1.0 {
                return Err(erro("G322", "A base do logaritmo deve ser maior que zero e diferente de 1."));
            }
            Ok(Valor::Dec(exata::logaritmo_base(x, base)))
        }
    }
}
