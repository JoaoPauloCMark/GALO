//! Conversão entre tipos.

use super::*;
use crate::num;

pub fn registrar(r: &mut Registro) {
    r.f("texto", "valor", Some("texto"), None, "Converte qualquer valor em texto (a mesma forma usada por `mostre`).", texto);
    r.f("inteiro", "valor", Some("inteiro"), None, "Converte em inteiro. Decimais são truncados (a parte fracionária é descartada);\ntextos precisam conter um número inteiro, como \"42\".", inteiro);
    r.f("decimal", "valor", Some("decimal"), None, "Converte em número decimal. Aceita textos como \"3.5\" ou \"3,5\".", decimal);
    r.f("número", "valor", Some("número"), None, "Converte um texto em inteiro ou decimal, conforme o conteúdo (\"42\" -> 42, \"3,5\" -> 3.5).", numero);
    r.f("booleano", "valor", Some("booleano"), None, "Converte os textos \"verdadeiro\" e \"falso\" em booleano.", booleano);
    r.f("tipo", "valor", Some("texto"), None, "Nome do tipo do valor: \"inteiro\", \"decimal\", \"texto\", \"booleano\", \"lista\", \"mapa\", \"nulo\" ou \"função\".", tipo);
}

fn texto(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    match &a[0] {
        Valor::Texto(_) => Ok(a[0].clone()),
        Valor::Int(i) => Ok(Valor::Texto(Texto::de_inteiro(*i))),
        v => Ok(Valor::texto(display(v)?)),
    }
}

fn inteiro(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let v = &a[0];
    match v {
        Valor::Int(_) | Valor::Grande(_) => Ok(v.clone()),
        Valor::Dec(x) => {
            if x.is_nan() || x.is_infinite() {
                return Err(erro("G312", "Não é possível converter um valor infinito ou indefinido em inteiro."));
            }
            Ok(Valor::de_bigint(num::truncar(*x)))
        }
        Valor::Bool(b) => Ok(Valor::Int(if *b { 1 } else { 0 })),
        Valor::Texto(t) => match parse_number(&t.s) {
            Some(n @ (Valor::Int(_) | Valor::Grande(_))) => Ok(n),
            Some(_) => Err(erro_s(
                "G312",
                format!("O texto {} representa um número decimal, não um inteiro.", repr_value(v)?),
                "Use decimal(...) para obter o número decimal, ou arredondar(número(...)).",
            )),
            None => Err(erro_s(
                "G312",
                format!("Não foi possível converter o texto {} em inteiro.", repr_value(v)?),
                "Verifique se o texto contém apenas dígitos, como \"42\". Use é_número(texto) para validar antes.",
            )),
        },
        _ => Err(erro("G312", format!("Não é possível converter {} em inteiro.", artigo_de(v)))),
    }
}

fn decimal(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let v = &a[0];
    match v {
        Valor::Dec(_) => Ok(v.clone()),
        Valor::Int(_) | Valor::Grande(_) => match crate::ops::para_decimal(v) {
            Ok(x) => Ok(Valor::Dec(x)),
            Err(_) => Err(erro("G317", "O inteiro é grande demais para ser representado como decimal.")),
        },
        Valor::Texto(t) => match parse_number(&t.s) {
            None => Err(erro_s(
                "G312",
                format!("Não foi possível converter o texto {} em decimal.", repr_value(v)?),
                "Use um texto como \"3.5\" ou \"3,5\". Use é_número(texto) para validar antes.",
            )),
            Some(n) => Ok(Valor::Dec(crate::ops::para_decimal(&n)?)),
        },
        _ => Err(erro("G312", format!("Não é possível converter {} em decimal.", artigo_de(v)))),
    }
}

fn numero(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let v = &a[0];
    match v {
        Valor::Int(_) | Valor::Grande(_) | Valor::Dec(_) => Ok(v.clone()),
        Valor::Texto(t) => match parse_number(&t.s) {
            None => Err(erro_s(
                "G312",
                format!("Não foi possível converter o texto {} em número.", repr_value(v)?),
                "Use é_número(texto) para verificar antes de converter.",
            )),
            Some(n) => Ok(n),
        },
        _ => Err(erro("G312", format!("Não é possível converter {} em número.", artigo_de(v)))),
    }
}

fn booleano(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let v = &a[0];
    match v {
        Valor::Bool(_) => Ok(v.clone()),
        Valor::Texto(t) => {
            let s = crate::nomes::py_strip(&t.s).to_lowercase();
            if s == "verdadeiro" {
                Ok(Valor::Bool(true))
            } else if s == "falso" {
                Ok(Valor::Bool(false))
            } else {
                Err(erro_s(
                    "G312",
                    format!("Não foi possível converter o texto {} em booleano.", repr_value(v)?),
                    "Apenas os textos \"verdadeiro\" e \"falso\" podem ser convertidos.",
                ))
            }
        }
        _ => Err(erro_s(
            "G312",
            format!("Não é possível converter {} em booleano.", artigo_de(v)),
            "Para testar um número, use uma comparação, como x != 0.",
        )),
    }
}

fn tipo(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(Valor::texto(type_name(&a[0]).into_owned()))
}
